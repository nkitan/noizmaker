//! Hard-real-time DSP engine. Host drives commands between blocks via
//! `handle_command`; `process_block` does zero allocation / locks / logging.
//! Sampler pads are stored as `Arc<Vec<f32>>` so host accessors are cheap clones.
//! Sampler routing rule: `TriggerPad`, sequencer `SamplerPad(k)` channels, and
//! NoteOn on channel 9 or 10 (GM drums; pad = note-36 mod 16 for note>=36 else
//! note mod 16, pitched by note-60 semitones). All other NoteOn drives synth.
mod fx;
mod looper;
mod sampler;
mod sequencer;
mod synth;

use protocol::{
    AudioCommand, ChannelSource, LooperAction, ParamArray, ParamId, PlayMode, Project, StepData,
    TelemetryFrame, PARAM_COUNT, PARAM_SPECS,
};
use std::sync::{Arc, OnceLock};

const fn pidx(id: ParamId) -> usize {
    id as usize
}

/// Shared empty pad name so RT clear/retrigger paths never allocate.
fn empty_pad_name() -> Arc<str> {
    static EMPTY: OnceLock<Arc<str>> = OnceLock::new();
    Arc::clone(EMPTY.get_or_init(|| Arc::from("")))
}

fn empty_pad_buffer() -> Arc<Vec<f32>> {
    static EMPTY: OnceLock<Arc<Vec<f32>>> = OnceLock::new();
    Arc::clone(EMPTY.get_or_init(|| Arc::new(Vec::new())))
}

/// Apply one sampler-voice parameter to a concrete pad. Values are clamped here
/// so project files cannot poison DSP state.
fn apply_pad_param(pad: &mut sampler::Pad, param: ParamId, v: f32) {
    if !v.is_finite() {
        return;
    }
    let spec = param.spec();
    let v = v.clamp(spec.min, spec.max);
    match param {
        ParamId::SampleStart => pad.start = v,
        ParamId::SampleEnd => pad.end = v,
        ParamId::SamplePitch => pad.pitch = v,
        ParamId::SampleAttack => pad.attack = v,
        ParamId::SampleDecay => pad.decay = v,
        ParamId::SampleSustain => pad.sustain = v,
        ParamId::SampleRelease => pad.release = v,
        ParamId::SamplePan => pad.pan = (v + 1.0) * 0.5,
        ParamId::SampleGain => pad.gain = v,
        ParamId::SampleMode => pad.mode = v.round() as u32,
        ParamId::SampleFilterCutoff => pad.filter_cutoff = v,
        ParamId::SampleFilterReso => pad.filter_reso = v,
        ParamId::SampleLoopStart => pad.loop_start = v,
        ParamId::SampleLoopEnd => pad.loop_end = v,
        ParamId::SampleCrossfade => pad.crossfade = v,
        ParamId::SampleFineCents => pad.fine_cents = v,
        ParamId::SampleVelSens => pad.vel_sens = v,
        ParamId::SampleChokeGroup => pad.choke_group = v.round() as u8,
        _ => {}
    }
}
/// Fixed pending-event capacity. 16 channels can enqueue 32 note/gate events
/// per step; 512 slots cover micro-shifted gates across many steps without RT allocation.
const PENDING_CAP: usize = 512;

#[derive(Clone, Copy)]
enum PendingKind {
    SynthOn {
        note: u8,
        vel: u8,
    },
    SynthOff {
        note: u8,
    },
    PadOn {
        pad: usize,
        vel: u8,
        note_ratio: f32,
    },
    PadOff {
        pad: usize,
    },
}
#[derive(Clone, Copy)]
struct Pending {
    at: f64,
    kind: PendingKind,
}

struct Resample {
    active: bool,
    started: bool,
    pad: usize,
    target_frames: usize,
    frames_done: usize,
    unlimited: bool,
    capture: Arc<Vec<f32>>, // unique during capture; swapped into pad on completion
}
impl Resample {
    fn new(max_frames: usize) -> Self {
        Self {
            active: false,
            started: false,
            pad: 0,
            target_frames: 0,
            frames_done: 0,
            unlimited: false,
            capture: Arc::new(Vec::with_capacity(max_frames * 2)),
        }
    }
}

pub struct MasterEngine {
    sr: f32,
    playing: bool,
    samples_elapsed: u64,
    clock_pos: f64,
    cpu_load: f32,
    target: ParamArray,
    cur: ParamArray,
    synth: synth::Synth,
    sampler: sampler::Sampler,
    looper: looper::Looper,
    seq: sequencer::Sequencer,
    fx: fx::Fx,
    seq_step_abs: u32,
    current_step: i32,
    seq_countdown: f32,
    next_bar_at: f64,
    pending: [Option<Pending>; PENDING_CAP],
    rng: sequencer::Rng,
    selected_pad: usize,
    recording: bool,
    resample: Resample,
    last_rms_l: f32,
    last_rms_r: f32,
    last_peak_l: f32,
    last_peak_r: f32,
    dc_x1_l: f32,
    dc_x1_r: f32,
    dc_y1_l: f32,
    dc_y1_r: f32,
    max_loop_frames: usize,
}

/// Must mirror `PARAM_DEFS` defaults in `src/store/useStudioStore.ts`: the UI
/// pushes every param on mount, but the engine is audible before that happens
/// (and in headless/slow-webview starts), so the two must agree.
const fn default_params() -> ParamArray {
    let mut p = [0.0f32; PARAM_COUNT];
    let mut i = 0;
    while i < PARAM_COUNT {
        p[i] = PARAM_SPECS[i].default;
        i += 1;
    }
    p
}

impl MasterEngine {
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() && sample_rate > 0.0 {
            sample_rate
        } else {
            44100.0
        };
        // 4 bars at 60 bpm == 8 bars at 120 bpm (max loop / resample capacity).
        let max_loop_frames = (16.0 * sr) as usize;
        let _ = empty_pad_name();
        let _ = empty_pad_buffer();
        let target = default_params();
        Self {
            sr,
            playing: false,
            samples_elapsed: 0,
            clock_pos: 0.0,
            cpu_load: 0.0,
            cur: target,
            target,
            synth: synth::Synth::new(),
            sampler: sampler::Sampler::new(),
            looper: looper::Looper::new(sr, max_loop_frames),
            seq: sequencer::Sequencer::new(),
            fx: fx::Fx::new(sr),
            seq_step_abs: 0,
            current_step: -1,
            seq_countdown: 0.0,
            next_bar_at: f64::INFINITY,
            pending: [None; PENDING_CAP],
            rng: sequencer::Rng(0x1234567),
            selected_pad: 0,
            recording: false,
            resample: Resample::new(max_loop_frames),
            last_rms_l: 0.0,
            last_rms_r: 0.0,
            last_peak_l: 0.0,
            last_peak_r: 0.0,
            dc_x1_l: 0.0,
            dc_x1_r: 0.0,
            dc_y1_l: 0.0,
            dc_y1_r: 0.0,
            max_loop_frames,
        }
    }

    pub fn sample_rate(&self) -> f32 {
        self.sr
    }
    pub fn set_cpu_load(&mut self, v: f32) {
        self.cpu_load = v;
    }

    fn bpm(&self) -> f32 {
        self.target[pidx(ParamId::Tempo)].clamp(20.0, 300.0)
    }
    fn sp16(&self) -> f32 {
        self.sr * 60.0 / self.bpm() / 4.0
    }
    fn spb(&self) -> f64 {
        (self.sp16() * 16.0) as f64
    }

    fn push_pending(&mut self, at: f64, kind: PendingKind) {
        for slot in self.pending.iter_mut() {
            if slot.is_none() {
                *slot = Some(Pending { at, kind });
                return;
            }
        }
    }

    fn dispatch(&mut self, kind: PendingKind) {
        match kind {
            PendingKind::SynthOn { note, vel } => {
                let p = self.cur;
                self.synth.note_on(note, vel, &p, self.sr);
            }
            PendingKind::SynthOff { note } => self.synth.note_off(note),
            PendingKind::PadOn {
                pad,
                vel,
                note_ratio,
            } => self.sampler.trigger(pad, vel, note_ratio),
            PendingKind::PadOff { pad } => self.sampler.release(pad),
        }
    }

    fn dispatch_due(&mut self) {
        for i in 0..PENDING_CAP {
            if let Some(p) = self.pending[i] {
                if p.at <= self.clock_pos + 1e-6 {
                    self.pending[i] = None;
                    self.dispatch(p.kind);
                }
            }
        }
    }

    fn fire_step(&mut self) {
        let len = self.seq.length.clamp(1, 64);
        let step_idx = (self.seq_step_abs as usize) % len;
        self.current_step = step_idx as i32;
        let pat = self.seq.active_pattern.min(7);
        let sp16 = self.sp16() as f64;
        let swing = self.target[pidx(ParamId::Swing)].clamp(0.0, 0.75) as f64;
        for ch in 0..16 {
            if !self.seq.channel_audible(ch) {
                continue;
            }
            let step = self.seq.patterns[pat][ch][step_idx];
            if !step.active {
                continue;
            }
            let prob = step.probability.clamp(0.0, 1.0);
            if prob < 1.0 && self.rng.next_f32() >= prob {
                continue;
            }
            let base_at = self.clock_pos + step.micro_shift as f64 * (sp16 / 24.0);
            let ratchet = step.ratchet.clamp(1, 4) as usize;
            let gate_mult = step.gate.clamp(0.1, 2.0) as f64;
            let interval = sp16 / ratchet as f64;
            let gate_len = (0.45 * gate_mult * sp16 / ratchet as f64).max(sp16 * 0.03);
            let vel = if step.accent {
                step.velocity.saturating_add(24).min(127)
            } else {
                step.velocity
            };
            let source = self.seq.sources[ch];
            for r in 0..ratchet {
                let at = base_at + r as f64 * interval;
                let gate_off = at + gate_len;
                match source {
                    ChannelSource::Synth => {
                        let on = PendingKind::SynthOn {
                            note: step.note,
                            vel,
                        };
                        if at <= self.clock_pos + 0.5 {
                            self.dispatch(on);
                        } else {
                            self.push_pending(at, on);
                        }
                        self.push_pending(gate_off, PendingKind::SynthOff { note: step.note });
                    }
                    ChannelSource::SamplerPad(k) => {
                        let pad = (k as usize).min(15);
                        let ratio = (2.0f32).powf((step.note as f32 - 60.0) / 12.0);
                        let on = PendingKind::PadOn {
                            pad,
                            vel,
                            note_ratio: ratio,
                        };
                        if at <= self.clock_pos + 0.5 {
                            self.dispatch(on);
                        } else {
                            self.push_pending(at, on);
                        }
                        self.push_pending(gate_off, PendingKind::PadOff { pad });
                    }
                }
            }
        }
        self.seq_step_abs = self.seq_step_abs.wrapping_add(1);
        // interval to next step: odd steps delayed by swing*sp16
        let next_is_odd = (self.seq_step_abs % 2) == 1;
        let interval = if next_is_odd {
            sp16 * (1.0 + swing)
        } else {
            (sp16 * (1.0 - swing)).max(sp16 * 0.15)
        };
        self.seq_countdown = interval as f32;
    }

    /// Quantized step index for live recording into the active pattern.
    fn record_step(&self) -> usize {
        let sp16 = self.sp16().max(1.0) as f64;
        let len = self.seq.length.clamp(1, 64) as i64;
        let idx = (self.clock_pos / sp16).round() as i64;
        idx.rem_euclid(len) as usize
    }

    fn record_synth_note(&mut self, note: u8, velocity: u8) {
        if !self.recording || !self.playing {
            return;
        }
        let ch = self.seq.selected_channel.min(15);
        let step = self.record_step();
        let pat = self.seq.active_pattern.min(7);
        self.seq.sources[ch] = ChannelSource::Synth;
        self.seq.patterns[pat][ch][step] = StepData {
            active: true,
            velocity,
            note,
            ..StepData::default()
        };
    }

    fn record_pad_hit(&mut self, pad: usize, velocity: u8) {
        if !self.recording || !self.playing || pad >= 16 {
            return;
        }
        let pat = self.seq.active_pattern.min(7);
        // Prefer an existing channel already mapped to this pad.
        let mut target: Option<usize> =
            (0..8).find(|&c| self.seq.sources[c] == ChannelSource::SamplerPad(pad as u8));
        if target.is_none() {
            let c = self.seq.selected_channel.min(7);
            self.seq.sources[c] = ChannelSource::SamplerPad(pad as u8);
            target = Some(c);
        }
        let ch = target.unwrap_or(0);
        let step = self.record_step();
        self.seq.patterns[pat][ch][step] = StepData {
            active: true,
            velocity,
            note: 60,
            ..StepData::default()
        };
    }

    fn start_resample_if_pending(&mut self) {
        if self.resample.active && !self.resample.started {
            // Buffer capacity is prepared in ArmResample (non-RT); this path
            // runs inside process_block and must stay allocation-free.
            self.resample.started = true;
            self.resample.frames_done = 0;
        }
    }

    fn finish_resample(&mut self) {
        if !self.resample.active {
            return;
        }
        let pad = self.resample.pad.min(15);
        let done = self.resample.frames_done;
        if done > 0 {
            let trimmed = if let Some(v) = Arc::get_mut(&mut self.resample.capture) {
                let want = done * 2;
                if v.len() > want {
                    v.truncate(want);
                }
                v.len() == want
            } else {
                false
            };
            if trimmed {
                // allocation-free Arc swap into pad slot
                std::mem::swap(
                    &mut self.sampler.pads[pad].buffer,
                    &mut self.resample.capture,
                );
                let p = &mut self.sampler.pads[pad];
                p.active = false;
                p.env = 0.0;
                p.releasing = false;
                p.held = false;
                p.name = empty_pad_name();
            }
        }
        self.resample.active = false;
        self.resample.started = false;
        self.resample.frames_done = 0;
    }

    pub fn handle_command(&mut self, cmd: &AudioCommand) {
        match cmd {
            AudioCommand::NoteOn {
                channel,
                note,
                velocity,
            } => {
                if *channel == 9 || *channel == 10 {
                    let pad = if *note >= 36 {
                        (*note as usize - 36) % 16
                    } else {
                        *note as usize % 16
                    };
                    let ratio = (2.0f32).powf((*note as f32 - 60.0) / 12.0);
                    self.sampler.trigger(pad, *velocity, ratio);
                    self.record_pad_hit(pad, *velocity);
                } else {
                    let p = self.cur;
                    self.synth.note_on(*note, *velocity, &p, self.sr);
                    self.record_synth_note(*note, *velocity);
                }
            }
            AudioCommand::NoteOff { channel, note } => {
                if *channel == 9 || *channel == 10 {
                    let pad = if *note >= 36 {
                        (*note as usize - 36) % 16
                    } else {
                        *note as usize % 16
                    };
                    self.sampler.release(pad);
                } else {
                    self.synth.note_off(*note);
                }
            }
            AudioCommand::AllNotesOff => {
                self.synth.all_off();
                self.sampler.all_off();
                self.pending = [None; PENDING_CAP];
                if self.resample.active && self.resample.unlimited {
                    self.finish_resample();
                }
            }
            AudioCommand::SetParam { param, value } => {
                if !value.is_finite() {
                    return;
                }
                let i = pidx(*param);
                if i >= PARAM_COUNT {
                    return;
                }
                let spec = PARAM_SPECS[i];
                let mut v = value.clamp(spec.min, spec.max);
                if spec.discrete {
                    v = v.round();
                }
                // Preserve the parameter range guarantees of the legacy
                // dedicated tempo/swing/master-gain commands.
                if *param == ParamId::Tempo {
                    v = value.clamp(20.0, 300.0);
                } else if *param == ParamId::Swing {
                    v = value.clamp(0.0, 0.75);
                }
                self.target[i] = v;
                if spec.discrete || *param == ParamId::Tempo {
                    self.cur[i] = v;
                }
                if matches!(
                    param,
                    ParamId::SampleStart
                        | ParamId::SampleEnd
                        | ParamId::SamplePitch
                        | ParamId::SampleAttack
                        | ParamId::SampleRelease
                        | ParamId::SamplePan
                        | ParamId::SampleGain
                        | ParamId::SampleMode
                        | ParamId::SampleDecay
                        | ParamId::SampleSustain
                        | ParamId::SampleFilterCutoff
                        | ParamId::SampleFilterReso
                        | ParamId::SampleLoopStart
                        | ParamId::SampleLoopEnd
                        | ParamId::SampleCrossfade
                        | ParamId::SampleFineCents
                        | ParamId::SampleVelSens
                        | ParamId::SampleChokeGroup
                ) {
                    let pad = self.selected_pad.min(15);
                    apply_pad_param(&mut self.sampler.pads[pad], *param, v);
                }
            }
            AudioCommand::SetPlaying { playing } => {
                if *playing && !self.playing {
                    self.playing = true;
                    self.samples_elapsed = 0;
                    self.clock_pos = 0.0;
                    self.seq_step_abs = 0;
                    self.current_step = -1;
                    self.seq_countdown = 0.0;
                    self.next_bar_at = self.spb();
                    self.pending = [None; PENDING_CAP];
                } else if !*playing {
                    // Release any notes whose scheduled gate-off was still queued;
                    // clearing pending without this would leave stuck voices.
                    for slot in self.pending.iter().flatten() {
                        match slot.kind {
                            PendingKind::SynthOff { note } => self.synth.note_off(note),
                            PendingKind::PadOff { pad } => self.sampler.release(pad),
                            _ => {}
                        }
                    }
                    self.playing = false;
                    self.pending = [None; PENDING_CAP];
                    self.current_step = -1;
                }
            }
            AudioCommand::SetTempo { bpm } => {
                if bpm.is_finite() {
                    let v = bpm.clamp(20.0, 300.0);
                    self.target[pidx(ParamId::Tempo)] = v;
                    self.cur[pidx(ParamId::Tempo)] = v;
                }
            }
            AudioCommand::SetSwing { value } => {
                if value.is_finite() {
                    self.target[pidx(ParamId::Swing)] = value.clamp(0.0, 0.75);
                }
            }
            AudioCommand::SetMasterGain { value } => {
                if value.is_finite() {
                    self.target[pidx(ParamId::MasterGain)] = value.clamp(0.0, 2.0);
                }
            }
            AudioCommand::SelectPad { pad } => {
                self.selected_pad = (*pad).min(15);
            }
            AudioCommand::LoadSample {
                pad,
                data,
                name,
                choke_group,
            } => {
                if *pad < 16 {
                    // Keep the incoming Arc (no RT allocation); odd trailing
                    // samples are ignored because frames are derived from len/2.
                    let buf: Arc<Vec<f32>> = data.clone();
                    let p = &mut self.sampler.pads[*pad];
                    p.buffer = buf;
                    p.name = Arc::clone(name);
                    if *choke_group != 0 {
                        p.choke_group = *choke_group;
                    }
                    p.active = false;
                    p.env = 0.0;
                    p.releasing = false;
                    p.held = false;
                }
            }
            AudioCommand::TriggerPad { pad, velocity } => {
                if *pad < 16 {
                    self.sampler.trigger(*pad, *velocity, 1.0);
                    self.record_pad_hit(*pad, *velocity);
                }
            }
            AudioCommand::ReleasePad { pad } => {
                if *pad < 16 {
                    self.sampler.release(*pad);
                }
            }
            AudioCommand::ClearPad { pad } => {
                if *pad < 16 {
                    let p = &mut self.sampler.pads[*pad];
                    p.buffer = empty_pad_buffer();
                    p.name = empty_pad_name();
                    p.active = false;
                    p.env = 0.0;
                    p.releasing = false;
                    p.held = false;
                }
            }
            AudioCommand::ArmResample { pad, bars } => {
                let pad = (*pad).min(15);
                let unlimited = !bars.is_finite() || *bars <= 0.0;
                let target_frames = if unlimited {
                    self.max_loop_frames
                } else {
                    ((bars.max(1.0 / 16.0)) as f64 * self.spb()) as usize
                };
                let target_frames = target_frames.clamp(1, self.max_loop_frames);
                // Prepare a unique, fully sized capture buffer here (non-RT
                // command context) so process_block never allocates or resizes.
                let need = target_frames * 2;
                match Arc::get_mut(&mut self.resample.capture) {
                    Some(v) => {
                        v.clear();
                        v.reserve(need);
                        v.resize(need, 0.0);
                    }
                    None => {
                        let mut v = Vec::with_capacity(need);
                        v.resize(need, 0.0);
                        self.resample.capture = Arc::new(v);
                    }
                }
                self.resample.active = true;
                self.resample.pad = pad;
                self.resample.target_frames = target_frames;
                self.resample.frames_done = 0;
                self.resample.unlimited = unlimited;
                self.resample.started = !self.playing;
            }
            AudioCommand::Looper { track, action } => {
                let bpm = self.bpm();
                self.looper.action(*track, *action, bpm);
                // Immediate start when transport stopped (keyboard-style looping).
                if *action == LooperAction::ArmRecord && !self.playing {
                    self.looper.start_armed(bpm);
                }
            }
            AudioCommand::SequencerToggle { enabled } => {
                self.seq.enabled = *enabled;
                if !*enabled {
                    self.current_step = -1;
                }
            }
            AudioCommand::SetSequencerStep {
                channel,
                step,
                data,
            } => {
                if *channel < 16 && *step < 64 {
                    let pat = self.seq.active_pattern.min(7);
                    self.seq.patterns[pat][*channel][*step] = *data;
                }
            }
            AudioCommand::SequencerSetChannelMute { channel, muted } => {
                if *channel < 16 {
                    self.seq.muted[*channel] = *muted;
                }
            }
            AudioCommand::SequencerSetChannelSolo { channel, solo } => {
                if *channel < 16 {
                    self.seq.solo[*channel] = *solo;
                }
            }
            AudioCommand::SetRecording { recording } => {
                self.recording = *recording;
            }
            AudioCommand::SequencerStep {
                channel,
                step,
                active,
                velocity,
                note,
                probability,
            } => {
                if *channel < 16 && *step < 64 {
                    let s = &mut self.seq.patterns[self.seq.active_pattern.min(7)][*channel][*step];
                    s.active = *active;
                    s.velocity = *velocity;
                    s.note = *note;
                    s.probability = *probability;
                }
            }
            AudioCommand::SequencerClearPattern { pattern } => {
                if *pattern < 8 {
                    for row in self.seq.patterns[*pattern].iter_mut() {
                        row.fill(StepData::default());
                    }
                }
            }
            AudioCommand::SequencerSelectPattern { pattern } => {
                self.seq.active_pattern = (*pattern).min(7);
            }
            AudioCommand::SequencerSelectChannel { channel } => {
                self.seq.selected_channel = (*channel).min(15);
            }
            AudioCommand::SetSequencerLength { steps } => {
                self.seq.length = (*steps).clamp(1, 64);
            }
            AudioCommand::SequencerSetChannelSource { channel, source } => {
                if *channel < 16 {
                    self.seq.sources[*channel] = *source;
                }
            }
            AudioCommand::Panic => {
                self.synth.panic();
                self.sampler.panic();
                self.pending = [None; PENDING_CAP];
                self.resample.active = false;
                self.resample.started = false;
                self.resample.frames_done = 0;
            }
        }
    }

    pub fn process_block(&mut self, out: &mut [f32]) {
        let frames = out.len() / 2;
        if frames == 0 {
            return;
        }
        // param smoothing (one-pole per block; waves/mode/tempo snap)
        let coef = 1.0 - (-(frames as f32) / (0.02 * self.sr)).exp();
        for i in 0..PARAM_COUNT {
            match i {
                x if x == pidx(ParamId::Osc1Wave)
                    || x == pidx(ParamId::Osc2Wave)
                    || x == pidx(ParamId::SampleMode)
                    || x == pidx(ParamId::Tempo)
                    || x == pidx(ParamId::SynthEngine)
                    || x == pidx(ParamId::UnisonVoices)
                    || x == pidx(ParamId::FilterType)
                    || x == pidx(ParamId::SampleChokeGroup) =>
                {
                    self.cur[i] = self.target[i];
                }
                _ => {
                    self.cur[i] += (self.target[i] - self.cur[i]) * coef;
                }
            }
        }
        if !self.playing {
            let bpm = self.bpm();
            self.looper.start_armed(bpm);
            self.start_resample_if_pending();
        }
        let bpm = self.bpm();
        let spb = self.spb();
        let xf = (0.010 * self.sr) as usize; // 10ms
        let mut sum_l = 0.0f32;
        let mut sum_r = 0.0f32;
        let mut peak_l = 0.0f32;
        let mut peak_r = 0.0f32;

        for f in 0..frames {
            if self.playing {
                self.dispatch_due();
                if self.seq.enabled {
                    self.seq_countdown -= 1.0;
                    if self.seq_countdown <= 0.0 {
                        self.fire_step();
                    }
                }
                if self.clock_pos >= self.next_bar_at {
                    while self.next_bar_at <= self.clock_pos {
                        self.next_bar_at += spb;
                    }
                    self.looper.start_armed(bpm);
                    self.start_resample_if_pending();
                }
                self.samples_elapsed += 1;
                self.clock_pos += 1.0;
            }

            let p = self.cur;
            let (synth_l, synth_r) = self.synth.tick(&p, self.sr);
            let slevel = p[pidx(ParamId::SynthLevel)].clamp(0.0, 1.5);
            let spang = (p[pidx(ParamId::SynthPan)].clamp(-1.0, 1.0) + 1.0)
                * 0.5
                * std::f32::consts::FRAC_PI_2;
            let pan_l = spang.cos() * std::f32::consts::SQRT_2;
            let pan_r = spang.sin() * std::f32::consts::SQRT_2;
            let syn_l = synth_l * slevel * pan_l;
            let syn_r = synth_r * slevel * pan_r;

            let (sam_l, sam_r) = self.sampler.tick(self.sr);
            let inp_l = syn_l + sam_l;
            let inp_r = syn_r + sam_r;

            // resample tap: synth bus only, pre-FX
            if self.resample.active && self.resample.started {
                let idx = self.resample.frames_done * 2;
                if let Some(v) = Arc::get_mut(&mut self.resample.capture) {
                    if idx + 1 < v.len() {
                        v[idx] = syn_l;
                        v[idx + 1] = syn_r;
                    }
                }
                self.resample.frames_done += 1;
                if self.resample.frames_done >= self.resample.target_frames {
                    self.finish_resample();
                }
            }

            let mut lo_l = 0.0f32;
            let mut lo_r = 0.0f32;
            for t in 0..8 {
                let (a, b) = self.looper.tick(t, inp_l, inp_r, xf);
                lo_l += a;
                lo_r += b;
            }

            let (fl, fr) = self.fx.tick(inp_l + lo_l, inp_r + lo_r, &p, bpm);
            // Master DC blocker (~5 Hz at 48 kHz) before gain/limiting.
            let dc_r = 0.995;
            let dl = if fl.is_finite() {
                fl - self.dc_x1_l + dc_r * self.dc_y1_l
            } else {
                0.0
            };
            let dr = if fr.is_finite() {
                fr - self.dc_x1_r + dc_r * self.dc_y1_r
            } else {
                0.0
            };
            self.dc_x1_l = if fl.is_finite() { fl } else { 0.0 };
            self.dc_x1_r = if fr.is_finite() { fr } else { 0.0 };
            self.dc_y1_l = if dl.is_finite() { dl } else { 0.0 };
            self.dc_y1_r = if dr.is_finite() { dr } else { 0.0 };
            let mg = p[pidx(ParamId::MasterGain)].clamp(0.0, 2.0);
            let ol = fx::soft_limit(dl * mg);
            let orr = fx::soft_limit(dr * mg);
            out[f * 2] = ol;
            out[f * 2 + 1] = orr;
            sum_l += ol * ol;
            sum_r += orr * orr;
            if ol.abs() > peak_l {
                peak_l = ol.abs();
            }
            if orr.abs() > peak_r {
                peak_r = orr.abs();
            }
        }
        if out.len() % 2 == 1 {
            if let Some(last) = out.last_mut() {
                *last = 0.0;
            }
        }
        let inv = 1.0 / frames as f32;
        self.last_rms_l = (sum_l * inv).sqrt();
        self.last_rms_r = (sum_r * inv).sqrt();
        self.last_peak_l = peak_l;
        self.last_peak_r = peak_r;
    }

    pub fn telemetry(&self) -> TelemetryFrame {
        let sp16 = self.sp16().max(1.0) as f64;
        let total16 = (self.clock_pos / sp16) as u32;
        let mut states = [protocol::LoopState::Empty; 8];
        let mut phase = [0.0f32; 8];
        for i in 0..8 {
            states[i] = self.looper.tracks[i].state;
            let len = self.looper.tracks[i].len_frames;
            phase[i] = if len > 0 {
                (self.looper.tracks[i].pos % len) as f32 / len as f32
            } else {
                0.0
            };
        }
        let mut pad_loaded = [false; 16];
        for (i, loaded) in pad_loaded.iter_mut().enumerate() {
            *loaded = self.sampler.frames(i) > 0;
        }
        let (active_notes, active_notes_len) = self.synth.active_notes();
        let seq_p = self.seq.active_pattern.min(7);
        let seq_c = self.seq.selected_channel.min(15);
        let mut seq_steps = [0u8; 8];
        for (i, st) in self.seq.patterns[seq_p][seq_c].iter().take(64).enumerate() {
            if st.active {
                seq_steps[i / 8] |= 1 << (i % 8);
            }
        }
        TelemetryFrame {
            pad_loaded,
            params: self.target,
            active_notes,
            active_notes_len,
            pad_active_mask: self.sampler.active_mask(),
            seq_selected_channel: seq_c as u8,
            seq_active_pattern: seq_p as u8,
            seq_steps,
            recording: self.recording,
            channel_muted: (0..16usize).fold(0u16, |m, i| {
                if self.seq.muted[i] {
                    m | (1 << i)
                } else {
                    m
                }
            }),
            channel_solo: (0..16usize)
                .fold(0u16, |m, i| if self.seq.solo[i] { m | (1 << i) } else { m }),
            playing: self.playing,
            bpm: self.bpm(),
            bar: total16 / 64,
            beat: (total16 / 4) % 4,
            step16: total16 % 64,
            song_step: if self.current_step < 0 {
                0
            } else {
                self.current_step as u32
            },
            rms_l: self.last_rms_l,
            rms_r: self.last_rms_r,
            peak_l: self.last_peak_l,
            peak_r: self.last_peak_r,
            cpu_load: self.cpu_load,
            active_voices: self.synth.active_count,
            looper_states: states,
            looper_phase: phase,
            current_step: if self.seq.enabled {
                self.current_step
            } else {
                -1
            },
            resampling_pad: if self.resample.active {
                self.resample.pad as i32
            } else {
                -1
            },
            selected_pad: self.selected_pad,
        }
    }

    // ---- non-RT host/storage accessors (call between blocks only) ----

    /// Copy a looper track into a caller-owned buffer. The host preallocates
    /// capacity so the audio callback never performs a heap allocation.
    pub fn looper_track_into(&self, track: usize, out: &mut Vec<f32>) -> Option<f32> {
        if track >= 8 {
            return None;
        }
        let tr = &self.looper.tracks[track];
        let n = tr.len_frames * 2;
        if n > out.capacity() {
            return None;
        }
        out.clear();
        out.extend_from_slice(&tr.buffer[..n]);
        Some(self.sr)
    }

    pub fn looper_track_data(&self, track: usize) -> Option<(Vec<f32>, f32)> {
        let len = self.looper.tracks.get(track)?.len_frames;
        let mut buf = Vec::with_capacity(len * 2);
        let sr = self.looper_track_into(track, &mut buf)?;
        Some((buf, sr))
    }

    pub fn pad_buffer(&self, pad: usize) -> Option<Arc<Vec<f32>>> {
        if pad >= 16 {
            return None;
        }
        Some(self.sampler.pads[pad].buffer.clone())
    }

    pub fn pad_count(&self) -> usize {
        16
    }

    pub fn apply_project(&mut self, p: &Project) {
        // Apply a complete project state: reset omitted params/sources/steps to
        // defaults, then copy whatever lengths the project provides without panicking.
        self.target = default_params();
        self.cur = self.target;
        for (id, v) in &p.params {
            self.handle_command(&AudioCommand::SetParam {
                param: *id,
                value: *v,
            });
        }
        self.handle_command(&AudioCommand::SetTempo { bpm: p.bpm });
        self.handle_command(&AudioCommand::SetSwing { value: p.swing });
        self.handle_command(&AudioCommand::SetMasterGain {
            value: p.master_gain,
        });
        self.seq.sources = [ChannelSource::Synth; 16];
        for (ch, src) in p.channel_sources.iter().enumerate().take(16) {
            self.handle_command(&AudioCommand::SequencerSetChannelSource {
                channel: ch,
                source: *src,
            });
        }
        self.seq.muted = [false; 16];
        self.seq.solo = [false; 16];
        for (ch, m) in p.channel_muted.iter().enumerate().take(16) {
            self.seq.muted[ch] = *m;
        }
        for (ch, s) in p.channel_solo.iter().enumerate().take(16) {
            self.seq.solo[ch] = *s;
        }
        self.recording = false;
        for pat in self.seq.patterns.iter_mut() {
            for ch in pat.iter_mut() {
                ch.fill(StepData::default());
            }
        }
        // patterns/channels/steps copied directly to preserve micro_shift (no command carries it)
        for (dst_pat, src_pat) in self.seq.patterns.iter_mut().zip(p.patterns.iter()) {
            for (dst_ch, src_ch) in dst_pat.iter_mut().zip(src_pat.iter()) {
                let n = dst_ch.len().min(src_ch.len());
                dst_ch[..n].copy_from_slice(&src_ch[..n]);
            }
        }
        for pad in self.sampler.pads.iter_mut() {
            pad.start = 0.0;
            pad.end = 1.0;
            pad.pitch = 0.0;
            pad.attack = 0.0;
            pad.decay = 0.1;
            pad.sustain = 1.0;
            pad.release = 0.15;
            pad.pan = 0.5;
            pad.gain = 0.9;
            pad.mode = 0;
            pad.loop_start = 0.0;
            pad.loop_end = 1.0;
            pad.crossfade = 0.05;
            pad.fine_cents = 0.0;
            pad.vel_sens = 1.0;
            pad.filter_cutoff = 1.0;
            pad.filter_reso = 0.0;
            pad.choke_group = 0;
        }
        let mut had_pad_params = false;
        for (pad_idx, pairs) in p.pad_params.iter().take(16).enumerate() {
            if !pairs.is_empty() {
                had_pad_params = true;
            }
            for (id, v) in pairs {
                apply_pad_param(&mut self.sampler.pads[pad_idx], *id, *v);
            }
        }
        // Backward compatibility: older projects stored only the selected
        // pad's sampler parameters inside the shared `params` list.
        if !had_pad_params {
            let pad = self.selected_pad.min(15);
            for (id, v) in &p.params {
                if matches!(
                    id,
                    ParamId::SampleStart
                        | ParamId::SampleEnd
                        | ParamId::SamplePitch
                        | ParamId::SampleAttack
                        | ParamId::SampleDecay
                        | ParamId::SampleSustain
                        | ParamId::SampleRelease
                        | ParamId::SamplePan
                        | ParamId::SampleGain
                        | ParamId::SampleMode
                        | ParamId::SampleFilterCutoff
                        | ParamId::SampleFilterReso
                        | ParamId::SampleLoopStart
                        | ParamId::SampleLoopEnd
                        | ParamId::SampleCrossfade
                        | ParamId::SampleFineCents
                        | ParamId::SampleVelSens
                        | ParamId::SampleChokeGroup
                ) {
                    apply_pad_param(&mut self.sampler.pads[pad], *id, *v);
                }
            }
        }
        self.handle_command(&AudioCommand::SequencerSelectPattern {
            pattern: p.active_pattern,
        });
        self.handle_command(&AudioCommand::SetSequencerLength {
            steps: p.pattern_length,
        });
        self.handle_command(&AudioCommand::SequencerToggle {
            enabled: p.sequencer_enabled,
        });
    }

    /// Fill a caller-owned project snapshot without heap allocation when the
    /// destination has been preallocated with the canonical shapes (the host
    /// does this before sending the snapshot request into the audio callback).
    pub fn fill_snapshot(&self, out: &mut Project) {
        out.name.clear();
        out.name.push_str("Untitled");
        out.bpm = self.bpm();
        out.swing = self.target[pidx(ParamId::Swing)];
        out.master_gain = self.target[pidx(ParamId::MasterGain)];
        out.sequencer_enabled = self.seq.enabled;
        out.pattern_length = self.seq.length;
        out.active_pattern = self.seq.active_pattern;

        out.params.clear();
        for id in ParamId::all() {
            out.params.push((*id, self.target[pidx(*id)]));
        }

        if out.patterns.len() != 8 {
            out.patterns = (0..8)
                .map(|_| (0..8).map(|_| vec![StepData::default(); 64]).collect())
                .collect();
        }
        for (pat, dst_pat) in out.patterns.iter_mut().enumerate() {
            if dst_pat.len() != 8 {
                dst_pat.resize_with(8, || vec![StepData::default(); 64]);
            }
            for (ch, dst_ch) in dst_pat.iter_mut().enumerate() {
                if dst_ch.len() != 64 {
                    dst_ch.resize(64, StepData::default());
                }
                dst_ch.copy_from_slice(&self.seq.patterns[pat][ch]);
            }
        }

        out.channel_sources.clear();
        out.channel_sources
            .extend_from_slice(&self.seq.sources[..8]);
        out.channel_muted.clear();
        out.channel_muted.extend_from_slice(&self.seq.muted[..8]);
        out.channel_solo.clear();
        out.channel_solo.extend_from_slice(&self.seq.solo[..8]);

        let name_shape_ok = out.sample_names.len() == 16;
        if !name_shape_ok {
            out.sample_names = (0..16).map(|_| String::new()).collect();
        }
        for (i, dst_name) in out.sample_names.iter_mut().enumerate() {
            dst_name.clear();
            dst_name.push_str(&self.sampler.pads[i].name);
        }

        if out.pad_params.len() != 16 {
            out.pad_params = (0..16).map(|_| Vec::new()).collect();
        }
        for (i, dst_row) in out.pad_params.iter_mut().enumerate() {
            dst_row.clear();
            let p = &self.sampler.pads[i];
            dst_row.extend_from_slice(&[
                (ParamId::SampleStart, p.start),
                (ParamId::SampleEnd, p.end),
                (ParamId::SamplePitch, p.pitch),
                (ParamId::SampleAttack, p.attack),
                (ParamId::SampleDecay, p.decay),
                (ParamId::SampleSustain, p.sustain),
                (ParamId::SampleRelease, p.release),
                (ParamId::SamplePan, p.pan * 2.0 - 1.0),
                (ParamId::SampleGain, p.gain),
                (ParamId::SampleMode, p.mode as f32),
                (ParamId::SampleFilterCutoff, p.filter_cutoff),
                (ParamId::SampleFilterReso, p.filter_reso),
                (ParamId::SampleLoopStart, p.loop_start),
                (ParamId::SampleLoopEnd, p.loop_end),
                (ParamId::SampleCrossfade, p.crossfade),
                (ParamId::SampleFineCents, p.fine_cents),
                (ParamId::SampleVelSens, p.vel_sens),
                (ParamId::SampleChokeGroup, p.choke_group as f32),
            ]);
        }
    }

    pub fn snapshot_project(&self) -> Project {
        let mut out = Project::default();
        self.fill_snapshot(&mut out);
        out
    }
}

impl Default for MasterEngine {
    fn default() -> Self {
        Self::new(44100.0)
    }
}

// PlayMode re-exported use guard (variant ints documented in sampler.rs)
#[allow(dead_code)]
fn _play_mode_ints() -> [PlayMode; 4] {
    [
        PlayMode::OneShot,
        PlayMode::Gate,
        PlayMode::Loop,
        PlayMode::Reverse,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::{AudioCommand as C, ParamId as P};

    fn render(e: &mut MasterEngine, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0; frames * 2];
        e.process_block(&mut out);
        out
    }
    fn peak(buf: &[f32]) -> f32 {
        buf.iter().fold(0.0f32, |m, &x| m.max(x.abs()))
    }
    fn finite(buf: &[f32]) -> bool {
        buf.iter().all(|x| x.is_finite())
    }

    #[test]
    fn sine_saw_nonzero_finite() {
        let mut e = MasterEngine::new(44100.0);
        for wave in [0.0f32, 1.0, 2.0, 3.0] {
            e.handle_command(&C::SetParam {
                param: P::Osc1Wave,
                value: wave,
            });
            e.handle_command(&C::SetParam {
                param: P::Osc1Level,
                value: 1.0,
            });
            e.handle_command(&C::NoteOn {
                channel: 0,
                note: 69,
                velocity: 127,
            });
            let out = render(&mut e, 4096);
            assert!(finite(&out) && peak(&out) > 0.01, "wave {wave} silent");
            e.handle_command(&C::AllNotesOff);
            let _ = render(&mut e, 8192);
        }
    }

    #[test]
    fn envelope_decays_to_silence() {
        let mut e = MasterEngine::new(44100.0);
        e.handle_command(&C::SetParam {
            param: P::AmpSustain,
            value: 0.0,
        });
        e.handle_command(&C::NoteOn {
            channel: 0,
            note: 60,
            velocity: 120,
        });
        let _ = render(&mut e, 44100);
        e.handle_command(&C::NoteOff {
            channel: 0,
            note: 60,
        });
        let tail = render(&mut e, 44100);
        assert!(finite(&tail));
        assert!(
            peak(&tail[tail.len() - 4096..]) < 0.01,
            "tail peak {}",
            peak(&tail[tail.len() - 4096..])
        );
        assert_eq!(e.telemetry().active_voices, 0);
    }

    #[test]
    fn sequencer_fires_synth() {
        let mut e = MasterEngine::new(44100.0);
        e.handle_command(&C::SetTempo { bpm: 120.0 });
        e.handle_command(&C::SequencerToggle { enabled: true });
        e.handle_command(&C::SequencerStep {
            channel: 0,
            step: 0,
            active: true,
            velocity: 127,
            note: 69,
            probability: 1.0,
        });
        e.handle_command(&C::SetPlaying { playing: true });
        let out = render(&mut e, 8192);
        assert!(finite(&out) && peak(&out) > 0.01);
        assert!(e.telemetry().current_step >= 0);
    }

    #[test]
    fn looper_records_then_plays_back() {
        let sr = 8000.0f32;
        let mut e = MasterEngine::new(sr);
        e.handle_command(&C::SetTempo { bpm: 240.0 });
        e.handle_command(&C::SetParam {
            param: P::AmpSustain,
            value: 1.0,
        });
        e.handle_command(&C::Looper {
            track: 0,
            action: LooperAction::ArmRecord,
        });
        // transport stopped => recording starts immediately
        e.handle_command(&C::NoteOn {
            channel: 0,
            note: 69,
            velocity: 127,
        });
        let _ = render(&mut e, 4000); // 0.5s of synth into loop
        e.handle_command(&C::Looper {
            track: 0,
            action: LooperAction::Play,
        }); // finalizes partial loop
        e.handle_command(&C::AllNotesOff);
        let tail = render(&mut e, 22050 / 2); // let synth release die, loop keeps playing
        assert!(finite(&tail));
        assert!(peak(&tail) > 0.01, "looper playback silent");
        assert_eq!(e.telemetry().looper_states[0], protocol::LoopState::Playing);
    }

    #[test]
    fn sampler_trigger_pad_produces_output() {
        let mut e = MasterEngine::new(44100.0);
        let data: Vec<f32> = (0..4410)
            .flat_map(|i| {
                let s = ((i as f32) * 0.05).sin() * 0.8;
                [s, s]
            })
            .collect();
        e.handle_command(&C::LoadSample {
            pad: 0,
            data: Arc::new(data),
            name: "tone".into(),
            choke_group: 0,
        });
        assert_eq!(e.pad_count(), 16);
        e.handle_command(&C::TriggerPad {
            pad: 0,
            velocity: 127,
        });
        let out = render(&mut e, 2048);
        assert!(finite(&out) && peak(&out) > 0.01);
        assert_eq!(e.pad_buffer(0).unwrap().len(), 8820);
        assert!(e.pad_buffer(99).is_none());
    }

    #[test]
    fn all_params_max_no_nan() {
        let mut e = MasterEngine::new(44100.0);
        for id in ParamId::all() {
            let v = if *id == P::Tempo { 300.0 } else { 1.0 };
            e.handle_command(&C::SetParam {
                param: *id,
                value: v,
            });
        }
        e.handle_command(&C::NoteOn {
            channel: 0,
            note: 60,
            velocity: 127,
        });
        e.handle_command(&C::NoteOn {
            channel: 0,
            note: 96,
            velocity: 127,
        });
        e.handle_command(&C::SequencerToggle { enabled: true });
        e.handle_command(&C::SetPlaying { playing: true });
        let out = render(&mut e, 44100);
        assert!(finite(&out));
    }

    #[test]
    fn tempo_change_finite() {
        let mut e = MasterEngine::new(44100.0);
        e.handle_command(&C::NoteOn {
            channel: 0,
            note: 72,
            velocity: 127,
        });
        let _ = render(&mut e, 4096);
        e.handle_command(&C::SetTempo { bpm: 87.5 });
        let out = render(&mut e, 8192);
        assert!(finite(&out) && peak(&out) > 0.0);
        assert!((e.telemetry().bpm - 87.5).abs() < 0.01);
    }

    #[test]
    fn looper_data_and_project_roundtrip() {
        let sr = 8000.0f32;
        let mut e = MasterEngine::new(sr);
        e.handle_command(&C::SetTempo { bpm: 240.0 }); // 4 bars = 4s; stop early via Play below
        e.handle_command(&C::SetParam {
            param: P::AmpSustain,
            value: 1.0,
        });
        e.handle_command(&C::Looper {
            track: 1,
            action: LooperAction::ArmRecord,
        });
        e.handle_command(&C::NoteOn {
            channel: 0,
            note: 69,
            velocity: 127,
        });
        let _ = render(&mut e, 4000);
        e.handle_command(&C::Looper {
            track: 1,
            action: LooperAction::Play,
        }); // Recording -> Playing (partial len kept)
        e.handle_command(&C::NoteOff {
            channel: 0,
            note: 69,
        });
        let _ = render(&mut e, 44100 / 8);
        let (data, rate) = e.looper_track_data(1).expect("track data");
        assert_eq!(rate, sr);
        assert!(data.len() >= 8000, "recorded len frames*2 = {}", data.len());
        assert!(data.iter().any(|x| x.abs() > 0.01));
        assert!(e.looper_track_data(99).is_none());
        let out2 = render(&mut e, 4000);
        assert!(finite(&out2));

        // project roundtrip: bpm survives snapshot -> apply -> snapshot
        e.handle_command(&C::SetTempo { bpm: 132.0 });
        let snap = e.snapshot_project();
        assert!((snap.bpm - 132.0).abs() < 0.01);
        let mut e2 = MasterEngine::new(sr);
        e2.apply_project(&snap);
        let snap2 = e2.snapshot_project();
        assert!((snap2.bpm - 132.0).abs() < 0.01);
        assert_eq!(snap.patterns.len(), snap2.patterns.len());
    }

    #[test]
    fn apply_project_handles_mismatched_lengths_without_panic() {
        let mut e = MasterEngine::new(8000.0);
        e.handle_command(&C::SequencerStep {
            channel: 0,
            step: 0,
            active: true,
            velocity: 100,
            note: 60,
            probability: 1.0,
        });
        let mut p = Project::default();
        let step = StepData {
            active: true,
            micro_shift: -12,
            ..StepData::default()
        };
        p.patterns = vec![vec![vec![step; 3]; 2]];
        p.channel_sources = vec![ChannelSource::SamplerPad(3)];
        p.bpm = 150.0;
        e.apply_project(&p);
        let snap = e.snapshot_project();
        assert_eq!(snap.patterns[0][0].len(), 64);
        assert_eq!(snap.patterns[0][0][0], step);
        assert_eq!(snap.patterns[0][0][3], StepData::default());
        assert_eq!(snap.channel_sources[0], ChannelSource::SamplerPad(3));
        assert_eq!(snap.channel_sources[1], ChannelSource::Synth);
        // Rows beyond the project's 2 channels are reset to defaults.
        assert!(snap.patterns[0][2].iter().all(|s| !s.active));
    }

    #[test]
    fn load_sample_odd_length_is_safe() {
        let mut e = MasterEngine::new(44100.0);
        e.handle_command(&C::LoadSample {
            pad: 0,
            data: Arc::new(vec![0.5f32; 101]),
            name: "odd".into(),
            choke_group: 0,
        });
        e.handle_command(&C::TriggerPad {
            pad: 0,
            velocity: 100,
        });
        let out = render(&mut e, 512);
        assert!(finite(&out) && peak(&out) > 0.0);
    }

    #[test]
    fn arm_resample_replaces_shared_capture_and_finishes() {
        let mut e = MasterEngine::new(8000.0);
        let shared = e.resample.capture.clone();
        e.handle_command(&C::ArmResample {
            pad: 0,
            bars: 1.0 / 16.0,
        });
        // Old Arc stays valid and untouched; engine captured into a fresh unique buffer.
        assert!(shared.is_empty());
        let out = render(&mut e, 2000);
        assert!(finite(&out));
        let pad = e.pad_buffer(0).expect("pad buffer");
        assert!(!pad.is_empty());
        assert_eq!(e.telemetry().resampling_pad, -1);
    }

    #[test]
    fn set_swing_and_gain_are_clamped() {
        let mut e = MasterEngine::new(8000.0);
        e.handle_command(&C::SetSwing { value: 5.0 });
        e.handle_command(&C::SetMasterGain { value: 99.0 });
        let t = e.telemetry();
        assert!((t.params[pidx(P::Swing)] - 0.75).abs() < 1e-6);
        assert!((t.params[pidx(P::MasterGain)] - 2.0).abs() < 1e-6);
    }

    #[test]
    fn snapshot_matches_project_shape() {
        let e = MasterEngine::new(8000.0);
        let snap = e.snapshot_project();
        assert_eq!(snap.patterns.len(), 8);
        assert!(snap.patterns.iter().all(|p| p.len() == 8));
        assert_eq!(snap.channel_sources.len(), 8);
        assert_eq!(snap.sample_names.len(), 16);
        let default = Project::default();
        assert_eq!(snap.patterns.len(), default.patterns.len());
        assert_eq!(snap.channel_sources.len(), default.channel_sources.len());
    }

    #[test]
    fn sequencer_stop_releases_pending_gates() {
        let mut e = MasterEngine::new(8000.0);
        e.handle_command(&C::SetTempo { bpm: 240.0 });
        e.handle_command(&C::SequencerToggle { enabled: true });
        e.handle_command(&C::SequencerStep {
            channel: 0,
            step: 0,
            active: true,
            velocity: 127,
            note: 69,
            probability: 1.0,
        });
        e.handle_command(&C::SetPlaying { playing: true });
        let _ = render(&mut e, 200);
        e.handle_command(&C::SetPlaying { playing: false });
        let _ = render(&mut e, 4000);
        assert_eq!(e.telemetry().active_notes_len, 0);
    }
    #[test]
    fn mixer_mute_solo_gates_sequencer_channel() {
        let sr = 8000.0f32;
        let mut e = MasterEngine::new(sr);
        e.handle_command(&C::SetTempo { bpm: 240.0 });
        e.handle_command(&C::SequencerToggle { enabled: true });
        e.handle_command(&C::SequencerStep {
            channel: 0,
            step: 0,
            active: true,
            velocity: 127,
            note: 69,
            probability: 1.0,
        });
        e.handle_command(&C::SequencerSetChannelMute {
            channel: 0,
            muted: true,
        });
        e.handle_command(&C::SetPlaying { playing: true });
        let muted = render(&mut e, 900);
        assert!(
            peak(&muted) < 0.001,
            "muted channel still audible: {}",
            peak(&muted)
        );
        e.handle_command(&C::SetPlaying { playing: false });
        e.handle_command(&C::SequencerSetChannelMute {
            channel: 0,
            muted: false,
        });
        // Solo on another channel blocks channel 0.
        e.handle_command(&C::SequencerSetChannelSolo {
            channel: 1,
            solo: true,
        });
        e.handle_command(&C::SetPlaying { playing: true });
        let solo_other = render(&mut e, 900);
        assert!(peak(&solo_other) < 0.001, "non-soloed channel audible");
        e.handle_command(&C::SetPlaying { playing: false });
        e.handle_command(&C::SequencerSetChannelSolo {
            channel: 1,
            solo: false,
        });
        e.handle_command(&C::SetPlaying { playing: true });
        let audible = render(&mut e, 900);
        assert!(peak(&audible) > 0.01);
        let t = e.telemetry();
        assert_eq!(t.channel_muted & 1, 0);
        assert_eq!(t.channel_solo, 0);
    }

    #[test]
    fn live_recording_captures_synth_and_sampler_pad_hits() {
        let mut e = MasterEngine::new(8000.0);
        e.handle_command(&C::SetTempo { bpm: 120.0 });
        e.handle_command(&C::SetPlaying { playing: true });
        e.handle_command(&C::SetRecording { recording: true });
        e.handle_command(&C::NoteOn {
            channel: 0,
            note: 64,
            velocity: 91,
        });
        let snap = e.snapshot_project();
        let rec = snap.patterns[0][0][0];
        assert!(rec.active && rec.note == 64 && rec.velocity == 91);
        assert_eq!(rec.ratchet, 1);
        assert!(snap.channel_sources[0] == ChannelSource::Synth);

        // Record a pad hit into a different selected channel.
        let data = Arc::new(vec![0.3f32; 200]);
        e.handle_command(&C::LoadSample {
            pad: 2,
            data,
            name: "hit".into(),
            choke_group: 0,
        });
        e.handle_command(&C::SequencerSelectChannel { channel: 1 });
        e.handle_command(&C::TriggerPad {
            pad: 2,
            velocity: 110,
        });
        let snap = e.snapshot_project();
        assert_eq!(snap.channel_sources[1], ChannelSource::SamplerPad(2));
        assert!(snap.patterns[0][1][0].active);
        e.handle_command(&C::SetRecording { recording: false });
        e.handle_command(&C::SetPlaying { playing: false });
    }

    #[test]
    fn ratchet_gate_accent_step_roundtrips_and_renders() {
        let mut e = MasterEngine::new(8000.0);
        e.handle_command(&C::SetTempo { bpm: 120.0 });
        e.handle_command(&C::SequencerToggle { enabled: true });
        let step = StepData {
            active: true,
            velocity: 100,
            note: 60,
            probability: 1.0,
            micro_shift: 2,
            ratchet: 3,
            gate: 1.5,
            accent: true,
        };
        e.handle_command(&C::SetSequencerStep {
            channel: 0,
            step: 0,
            data: step,
        });
        let snap = e.snapshot_project();
        assert_eq!(snap.patterns[0][0][0], step);
        e.handle_command(&C::SetPlaying { playing: true });
        let out = render(&mut e, 4000);
        assert!(finite(&out) && peak(&out) > 0.01);
        assert!(!e.telemetry().recording);
    }

    #[test]
    fn sampler_extended_params_apply_to_selected_pad() {
        let mut e = MasterEngine::new(8000.0);
        e.handle_command(&C::SelectPad { pad: 4 });
        for (param, value) in [
            (P::SampleDecay, 0.4),
            (P::SampleSustain, 0.6),
            (P::SampleFilterCutoff, 0.7),
            (P::SampleFilterReso, 0.3),
            (P::SampleLoopStart, 0.2),
            (P::SampleLoopEnd, 0.8),
            (P::SampleCrossfade, 0.1),
            (P::SampleFineCents, -25.0),
            (P::SampleVelSens, 0.5),
            (P::SampleChokeGroup, 3.0),
        ] {
            e.handle_command(&C::SetParam { param, value });
        }
        let p = &e.sampler.pads[4];
        assert!((p.decay - 0.4).abs() < 1e-5);
        assert!((p.sustain - 0.6).abs() < 1e-5);
        assert!((p.filter_cutoff - 0.7).abs() < 1e-5);
        assert!((p.loop_start - 0.2).abs() < 1e-5);
        assert!((p.loop_end - 0.8).abs() < 1e-5);
        assert!((p.fine_cents + 25.0).abs() < 1e-5);
        assert_eq!(p.choke_group, 3);
        // Synth pan must remain bipolar.
        e.handle_command(&C::SetParam {
            param: P::SynthPan,
            value: -1.0,
        });
        assert!((e.telemetry().params[P::SynthPan as usize] + 1.0).abs() < 1e-6);
    }

    #[test]
    fn per_pad_sampler_settings_survive_project_roundtrip() {
        let mut e = MasterEngine::new(8000.0);
        e.handle_command(&C::SelectPad { pad: 5 });
        e.handle_command(&C::SetParam {
            param: P::SampleMode,
            value: 2.0,
        });
        e.handle_command(&C::SetParam {
            param: P::SampleFilterCutoff,
            value: 0.35,
        });
        e.handle_command(&C::SetParam {
            param: P::SampleLoopEnd,
            value: 0.6,
        });
        e.handle_command(&C::SetParam {
            param: P::SampleChokeGroup,
            value: 7.0,
        });
        let snap = e.snapshot_project();
        let mut e2 = MasterEngine::new(8000.0);
        e2.apply_project(&snap);
        let p = &e2.sampler.pads[5];
        assert_eq!(p.mode, 2);
        assert!((p.filter_cutoff - 0.35).abs() < 1e-5);
        assert!((p.loop_end - 0.6).abs() < 1e-5);
        assert_eq!(p.choke_group, 7);
        // Other pads keep defaults.
        assert_eq!(e2.sampler.pads[0].mode, 0);
        assert!((e2.sampler.pads[0].filter_cutoff - 1.0).abs() < 1e-6);
    }
    #[test]
    fn looper_into_respects_preallocated_capacity() {
        let mut e = MasterEngine::new(8000.0);
        e.handle_command(&C::SetTempo { bpm: 240.0 });
        e.handle_command(&C::Looper {
            track: 0,
            action: LooperAction::ArmRecord,
        });
        let _ = render(&mut e, 2000);
        e.handle_command(&C::Looper {
            track: 0,
            action: LooperAction::Play,
        });
        let mut small = Vec::with_capacity(16);
        assert!(e.looper_track_into(0, &mut small).is_none());
        let mut big = Vec::with_capacity(9_000_000);
        assert!(e.looper_track_into(0, &mut big).is_some());
        assert_eq!(big.len(), e.looper.tracks[0].len_frames * 2);
        assert!(e.looper_track_into(99, &mut big).is_none());
    }
}
