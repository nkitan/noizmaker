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
    AudioCommand, ChannelSource, LooperAction, ParamId, PlayMode, Project, StepData, TelemetryFrame,
};
use std::sync::Arc;

const fn pidx(id: ParamId) -> usize {
    id as usize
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
    target: [f32; 45],
    cur: [f32; 45],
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
    resample: Resample,
    last_rms_l: f32,
    last_rms_r: f32,
    last_peak_l: f32,
    last_peak_r: f32,
    max_loop_frames: usize,
}

/// Must mirror `PARAM_DEFS` defaults in `src/store/useStudioStore.ts`: the UI
/// pushes every param on mount, but the engine is audible before that happens
/// (and in headless/slow-webview starts), so the two must agree.
const fn default_params() -> [f32; 45] {
    let mut p = [0.0f32; 45];
    p[pidx(ParamId::Osc1Wave)] = 0.0;
    p[pidx(ParamId::Osc1Level)] = 0.8;
    p[pidx(ParamId::Osc2Wave)] = 1.0;
    p[pidx(ParamId::Osc2Level)] = 0.45;
    p[pidx(ParamId::Osc2DetuneCents)] = 7.0;
    p[pidx(ParamId::SubLevel)] = 0.25;
    p[pidx(ParamId::NoiseLevel)] = 0.05;
    p[pidx(ParamId::MasterTune)] = 0.0;
    p[pidx(ParamId::Glide)] = 0.0;
    p[pidx(ParamId::FilterCutoff)] = 0.72;
    p[pidx(ParamId::FilterResonance)] = 0.35;
    p[pidx(ParamId::FilterDrive)] = 0.15;
    p[pidx(ParamId::FilterMix)] = 1.0;
    p[pidx(ParamId::AmpAttack)] = 0.01;
    p[pidx(ParamId::AmpDecay)] = 0.25;
    p[pidx(ParamId::AmpSustain)] = 0.65;
    p[pidx(ParamId::AmpRelease)] = 0.35;
    p[pidx(ParamId::ModAttack)] = 0.02;
    p[pidx(ParamId::ModDecay)] = 0.3;
    p[pidx(ParamId::ModSustain)] = 0.0;
    p[pidx(ParamId::ModRelease)] = 0.3;
    p[pidx(ParamId::ModEnvAmount)] = 0.45;
    p[pidx(ParamId::Lfo1Rate)] = 2.0;
    p[pidx(ParamId::Lfo1Amount)] = 0.1;
    p[pidx(ParamId::Lfo2Rate)] = 5.5;
    p[pidx(ParamId::Lfo2Amount)] = 0.0;
    p[pidx(ParamId::ChorusMix)] = 0.12;
    p[pidx(ParamId::DelayTimeBeats)] = 0.75;
    p[pidx(ParamId::DelayFeedback)] = 0.35;
    p[pidx(ParamId::DelayMix)] = 0.18;
    p[pidx(ParamId::ReverbSize)] = 0.5;
    p[pidx(ParamId::ReverbMix)] = 0.22;
    p[pidx(ParamId::SynthLevel)] = 0.8;
    p[pidx(ParamId::SynthPan)] = 0.0;
    p[pidx(ParamId::SampleStart)] = 0.0;
    p[pidx(ParamId::SampleEnd)] = 1.0;
    p[pidx(ParamId::SamplePitch)] = 0.0;
    p[pidx(ParamId::SampleAttack)] = 0.0;
    p[pidx(ParamId::SampleRelease)] = 0.1;
    p[pidx(ParamId::SamplePan)] = 0.0;
    p[pidx(ParamId::SampleGain)] = 0.9;
    p[pidx(ParamId::SampleMode)] = 0.0;
    p[pidx(ParamId::Swing)] = 0.0;
    p[pidx(ParamId::MasterGain)] = 0.8;
    p[pidx(ParamId::Tempo)] = 122.0;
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
            resample: Resample::new(max_loop_frames),
            last_rms_l: 0.0,
            last_rms_r: 0.0,
            last_peak_l: 0.0,
            last_peak_r: 0.0,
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
            let step = self.seq.patterns[pat][ch][step_idx];
            if !step.active {
                continue;
            }
            let prob = step.probability.clamp(0.0, 1.0);
            if prob < 1.0 && self.rng.next_f32() >= prob {
                continue;
            }
            let at = self.clock_pos + step.micro_shift as f64 * (sp16 / 24.0);
            let gate_off = at + 0.45 * sp16;
            match self.seq.sources[ch] {
                ChannelSource::Synth => {
                    let on = PendingKind::SynthOn {
                        note: step.note,
                        vel: step.velocity,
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
                        vel: step.velocity,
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
                p.name.clear();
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
                } else {
                    let p = self.cur;
                    self.synth.note_on(*note, *velocity, &p, self.sr);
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
                let mut v = *value;
                match param {
                    ParamId::Tempo => v = v.clamp(20.0, 300.0),
                    ParamId::Swing => v = v.clamp(0.0, 0.75),
                    ParamId::MasterGain => v = v.clamp(0.0, 2.0),
                    _ => {}
                }
                self.target[i] = v;
                match param {
                    ParamId::Osc1Wave
                    | ParamId::Osc2Wave
                    | ParamId::Tempo
                    | ParamId::SampleMode => {
                        self.cur[i] = v;
                    }
                    _ => {}
                }
                if i >= pidx(ParamId::SampleStart) && i <= pidx(ParamId::SampleMode) {
                    let pad = self.selected_pad.min(15);
                    let p = &mut self.sampler.pads[pad];
                    match param {
                        ParamId::SampleStart => p.start = v,
                        ParamId::SampleEnd => p.end = v,
                        ParamId::SamplePitch => p.pitch = v,
                        ParamId::SampleAttack => p.attack = v,
                        ParamId::SampleRelease => p.release = v,
                        ParamId::SamplePan => p.pan = (v.clamp(-1.0, 1.0) + 1.0) * 0.5,
                        ParamId::SampleGain => p.gain = v,
                        ParamId::SampleMode => p.mode = (v.round() as i32).clamp(0, 3) as u32,
                        _ => {}
                    }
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
                    p.name = name.clone();
                    p.choke_group = *choke_group;
                    p.active = false;
                    p.env = 0.0;
                    p.releasing = false;
                    p.held = false;
                }
            }
            AudioCommand::TriggerPad { pad, velocity } => {
                if *pad < 16 {
                    self.sampler.trigger(*pad, *velocity, 1.0);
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
                    p.buffer = Arc::new(Vec::new());
                    p.name.clear();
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
                    let ms = s.micro_shift;
                    *s = StepData {
                        active: *active,
                        velocity: *velocity,
                        note: *note,
                        probability: *probability,
                        micro_shift: ms,
                    };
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
        for i in 0..45 {
            match i {
                x if x == pidx(ParamId::Osc1Wave)
                    || x == pidx(ParamId::Osc2Wave)
                    || x == pidx(ParamId::SampleMode)
                    || x == pidx(ParamId::Tempo) =>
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
            let synth_mono = self.synth.tick(&p, self.sr);
            let slevel = p[pidx(ParamId::SynthLevel)].clamp(0.0, 1.5);
            let spang = (p[pidx(ParamId::SynthPan)].clamp(-1.0, 1.0) + 1.0)
                * 0.5
                * std::f32::consts::FRAC_PI_2;
            let syn_l = synth_mono * slevel * spang.cos();
            let syn_r = synth_mono * slevel * spang.sin();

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
            let mg = p[pidx(ParamId::MasterGain)].clamp(0.0, 2.0);
            let ol = fx::soft_limit(fl * mg);
            let orr = fx::soft_limit(fr * mg);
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

    pub fn looper_track_data(&self, track: usize) -> Option<(Vec<f32>, f32)> {
        if track >= 8 {
            return None;
        }
        let tr = &self.looper.tracks[track];
        let n = tr.len_frames * 2;
        Some((tr.buffer[..n].to_vec(), self.sr))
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

    pub fn snapshot_project(&self) -> Project {
        let params: Vec<(ParamId, f32)> = ParamId::all()
            .iter()
            .map(|id| (*id, self.target[pidx(*id)]))
            .collect();
        // Project format and UI own 8 channels x 8 patterns x 64 steps;
        // engine rows beyond 8 are internal headroom and not serialized.
        let patterns: Vec<Vec<Vec<StepData>>> = (0..8)
            .map(|pat| {
                (0..8)
                    .map(|ch| self.seq.patterns[pat][ch].to_vec())
                    .collect()
            })
            .collect();
        Project {
            name: "Untitled".to_string(),
            bpm: self.bpm(),
            swing: self.target[pidx(ParamId::Swing)],
            master_gain: self.target[pidx(ParamId::MasterGain)],
            params,
            sequencer_enabled: self.seq.enabled,
            pattern_length: self.seq.length,
            active_pattern: self.seq.active_pattern,
            patterns,
            channel_sources: self.seq.sources[..8].to_vec(),
            sample_names: (0..16).map(|i| self.sampler.pads[i].name.clone()).collect(),
        }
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
}
