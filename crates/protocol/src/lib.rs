//! Shared types: UI/MIDI -> DSP commands, DSP -> UI telemetry, project schema.
//! Runtime commands are plain messages; sample payloads travel as Arc so the
//! command ring stays cheap and clone-free on the audio thread.

use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamId {
    // Synth
    Osc1Wave,
    Osc1Level,
    Osc2Wave,
    Osc2Level,
    Osc2DetuneCents,
    SubLevel,
    NoiseLevel,
    MasterTune,
    Glide,
    FilterCutoff,
    FilterResonance,
    FilterDrive,
    FilterMix,
    AmpAttack,
    AmpDecay,
    AmpSustain,
    AmpRelease,
    ModAttack,
    ModDecay,
    ModSustain,
    ModRelease,
    ModEnvAmount,
    Lfo1Rate,
    Lfo1Amount,
    Lfo2Rate,
    Lfo2Amount,
    ChorusMix,
    DelayTimeBeats,
    DelayFeedback,
    DelayMix,
    ReverbSize,
    ReverbMix,
    SynthLevel,
    SynthPan,
    // Sampler (applies to selected pad)
    SampleStart,
    SampleEnd,
    SamplePitch,
    SampleAttack,
    SampleRelease,
    SamplePan,
    SampleGain,
    SampleMode,
    // Sequencer / global
    Swing,
    MasterGain,
    Tempo,
    // Extended synth model / voicing / modulation
    SynthEngine,
    UnisonVoices,
    UnisonDetune,
    UnisonWidth,
    Osc1PulseWidth,
    Osc1Shape,
    FmAmount,
    FmRatio,
    FilterType,
    Lfo1Pitch,
    Lfo2Pitch,
    VelSens,
    // Extended sampler (per selected pad)
    SampleDecay,
    SampleSustain,
    SampleFilterCutoff,
    SampleFilterReso,
    SampleLoopStart,
    SampleLoopEnd,
    SampleCrossfade,
    SampleFineCents,
    SampleVelSens,
    SampleChokeGroup,
}

/// Number of smoothed/telemetry parameters. Must match `PARAM_DEFS` in the UI.
pub const PARAM_COUNT: usize = ParamId::COUNT;
pub type ParamArray = [f32; PARAM_COUNT];

/// Static metadata for a parameter. Single source of truth for engine defaults
/// and clamping ranges; the UI mirrors these values in `PARAM_DEFS`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParamSpec {
    pub min: f32,
    pub max: f32,
    pub default: f32,
    /// Discrete selectors snap and skip interpolation (engine snaps to integer).
    pub discrete: bool,
}

const fn p(min: f32, max: f32, default: f32) -> ParamSpec {
    ParamSpec {
        min,
        max,
        default,
        discrete: false,
    }
}

const fn d(min: f32, max: f32, default: f32) -> ParamSpec {
    ParamSpec {
        min,
        max,
        default,
        discrete: true,
    }
}

/// Parameter specs in exact `ParamId::all()` order.
pub const PARAM_SPECS: [ParamSpec; PARAM_COUNT] = [
    // Synth
    d(0.0, 4.0, 0.0),      // Osc1Wave
    p(0.0, 1.0, 0.8),      // Osc1Level
    d(0.0, 4.0, 1.0),      // Osc2Wave
    p(0.0, 1.0, 0.45),     // Osc2Level
    p(-100.0, 100.0, 7.0), // Osc2DetuneCents
    p(0.0, 1.0, 0.25),     // SubLevel
    p(0.0, 1.0, 0.05),     // NoiseLevel
    p(-12.0, 12.0, 0.0),   // MasterTune
    p(0.0, 1.0, 0.0),      // Glide
    p(0.0, 1.0, 0.72),     // FilterCutoff
    p(0.0, 1.0, 0.35),     // FilterResonance
    p(0.0, 1.0, 0.15),     // FilterDrive
    p(0.0, 1.0, 1.0),      // FilterMix
    p(0.001, 2.0, 0.01),   // AmpAttack
    p(0.001, 2.0, 0.25),   // AmpDecay
    p(0.0, 1.0, 0.65),     // AmpSustain
    p(0.005, 2.0, 0.35),   // AmpRelease
    p(0.001, 2.0, 0.02),   // ModAttack
    p(0.001, 2.0, 0.3),    // ModDecay
    p(0.0, 1.0, 0.0),      // ModSustain
    p(0.005, 2.0, 0.3),    // ModRelease
    p(0.0, 1.0, 0.45),     // ModEnvAmount
    p(0.05, 20.0, 2.0),    // Lfo1Rate
    p(0.0, 1.0, 0.1),      // Lfo1Amount
    p(0.05, 20.0, 5.5),    // Lfo2Rate
    p(0.0, 1.0, 0.0),      // Lfo2Amount
    p(0.0, 1.0, 0.12),     // ChorusMix
    p(0.03, 4.0, 0.75),    // DelayTimeBeats
    p(0.0, 0.9, 0.35),     // DelayFeedback
    p(0.0, 1.0, 0.18),     // DelayMix
    p(0.0, 1.0, 0.5),      // ReverbSize
    p(0.0, 1.0, 0.22),     // ReverbMix
    p(0.0, 1.0, 0.8),      // SynthLevel
    p(-1.0, 1.0, 0.0),     // SynthPan
    // Sampler (selected pad)
    p(0.0, 1.0, 0.0),    // SampleStart
    p(0.0, 1.0, 1.0),    // SampleEnd
    p(-12.0, 12.0, 0.0), // SamplePitch
    p(0.0, 1.0, 0.0),    // SampleAttack
    p(0.0, 2.0, 0.1),    // SampleRelease
    p(-1.0, 1.0, 0.0),   // SamplePan
    p(0.0, 1.0, 0.9),    // SampleGain
    d(0.0, 4.0, 0.0),    // SampleMode
    // Global
    p(0.0, 0.75, 0.0),     // Swing
    p(0.0, 2.0, 0.8),      // MasterGain
    p(20.0, 300.0, 122.0), // Tempo
    // Extended synth
    d(0.0, 9.0, 0.0),   // SynthEngine
    d(1.0, 7.0, 1.0),   // UnisonVoices
    p(0.0, 1.0, 0.15),  // UnisonDetune
    p(0.0, 1.0, 0.6),   // UnisonWidth
    p(0.05, 0.95, 0.5), // Osc1PulseWidth
    p(0.0, 1.0, 0.5),   // Osc1Shape
    p(0.0, 1.0, 0.0),   // FmAmount
    p(0.25, 8.0, 2.0),  // FmRatio
    d(0.0, 4.0, 0.0),   // FilterType
    p(0.0, 1.0, 0.0),   // Lfo1Pitch
    p(0.0, 1.0, 0.0),   // Lfo2Pitch
    p(0.0, 1.0, 0.8),   // VelSens
    // Extended sampler
    p(0.0, 2.0, 0.1),      // SampleDecay
    p(0.0, 1.0, 1.0),      // SampleSustain
    p(0.0, 1.0, 1.0),      // SampleFilterCutoff
    p(0.0, 1.0, 0.0),      // SampleFilterReso
    p(0.0, 1.0, 0.0),      // SampleLoopStart
    p(0.0, 1.0, 1.0),      // SampleLoopEnd
    p(0.0, 1.0, 0.05),     // SampleCrossfade
    p(-100.0, 100.0, 0.0), // SampleFineCents
    p(0.0, 1.0, 1.0),      // SampleVelSens
    d(0.0, 15.0, 0.0),     // SampleChokeGroup
];

impl ParamId {
    pub fn spec(self) -> ParamSpec {
        PARAM_SPECS[self as usize]
    }
}

impl ParamId {
    pub const COUNT: usize = 67;

    /// Modes/routes handled specially by the engine, not as f32 smoothing.
    pub fn all() -> &'static [ParamId] {
        use ParamId::*;
        &[
            Osc1Wave,
            Osc1Level,
            Osc2Wave,
            Osc2Level,
            Osc2DetuneCents,
            SubLevel,
            NoiseLevel,
            MasterTune,
            Glide,
            FilterCutoff,
            FilterResonance,
            FilterDrive,
            FilterMix,
            AmpAttack,
            AmpDecay,
            AmpSustain,
            AmpRelease,
            ModAttack,
            ModDecay,
            ModSustain,
            ModRelease,
            ModEnvAmount,
            Lfo1Rate,
            Lfo1Amount,
            Lfo2Rate,
            Lfo2Amount,
            ChorusMix,
            DelayTimeBeats,
            DelayFeedback,
            DelayMix,
            ReverbSize,
            ReverbMix,
            SynthLevel,
            SynthPan,
            SampleStart,
            SampleEnd,
            SamplePitch,
            SampleAttack,
            SampleRelease,
            SamplePan,
            SampleGain,
            SampleMode,
            Swing,
            MasterGain,
            Tempo,
            SynthEngine,
            UnisonVoices,
            UnisonDetune,
            UnisonWidth,
            Osc1PulseWidth,
            Osc1Shape,
            FmAmount,
            FmRatio,
            FilterType,
            Lfo1Pitch,
            Lfo2Pitch,
            VelSens,
            SampleDecay,
            SampleSustain,
            SampleFilterCutoff,
            SampleFilterReso,
            SampleLoopStart,
            SampleLoopEnd,
            SampleCrossfade,
            SampleFineCents,
            SampleVelSens,
            SampleChokeGroup,
        ]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlayMode {
    OneShot = 0,
    Gate = 1,
    Loop = 2,
    Reverse = 3,
}

#[derive(Debug, Clone)]
pub enum AudioCommand {
    NoteOn {
        channel: u8,
        note: u8,
        velocity: u8,
    },
    NoteOff {
        channel: u8,
        note: u8,
    },
    AllNotesOff,
    /// value semantics depend on ParamId (0..1 normalized for most; Tempo = bpm; waves/mode = int as f32)
    SetParam {
        param: ParamId,
        value: f32,
    },
    SetPlaying {
        playing: bool,
    },
    SetTempo {
        bpm: f32,
    },
    SetSwing {
        value: f32,
    },
    SetMasterGain {
        value: f32,
    },
    SelectPad {
        pad: usize,
    },
    /// Stereo interleaved f32 already resampled to engine rate by the storage thread.
    LoadSample {
        pad: usize,
        data: Arc<Vec<f32>>,
        name: Arc<str>,
        choke_group: u8,
    },
    TriggerPad {
        pad: usize,
        velocity: u8,
    },
    ReleasePad {
        pad: usize,
    },
    ClearPad {
        pad: usize,
    },
    /// Resampler: capture synth bus into pad over next `bars` bars (0 = until note-off/gate).
    ArmResample {
        pad: usize,
        bars: f32,
    },
    Looper {
        track: usize,
        action: LooperAction,
    },
    SequencerToggle {
        enabled: bool,
    },
    /// Full step replacement including micro-shift, ratchet, gate and accent.
    SetSequencerStep {
        channel: usize,
        step: usize,
        data: StepData,
    },
    SequencerSetChannelMute {
        channel: usize,
        muted: bool,
    },
    SequencerSetChannelSolo {
        channel: usize,
        solo: bool,
    },
    /// Live-record incoming synth notes / pad hits into the active pattern.
    SetRecording {
        recording: bool,
    },
    SequencerStep {
        channel: usize,
        step: usize,
        active: bool,
        velocity: u8,
        note: u8,
        probability: f32,
    },
    SequencerClearPattern {
        pattern: usize,
    },
    SequencerSelectPattern {
        pattern: usize,
    },
    SequencerSelectChannel {
        channel: usize,
    },
    SetSequencerLength {
        steps: usize,
    },
    /// Channels are defined by the UI project; engine stores up to 16 rows.
    SequencerSetChannelSource {
        channel: usize,
        source: ChannelSource,
    },
    Panic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LooperAction {
    ArmRecord,
    Play,
    Overdub,
    Mute,
    Unmute,
    Clear,
    Undo,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelSource {
    Synth,
    SamplerPad(u8),
}

fn default_probability() -> f32 {
    1.0
}
fn default_one_f32() -> f32 {
    1.0
}
fn default_ratchet() -> u8 {
    1
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StepData {
    pub active: bool,
    pub velocity: u8,
    pub note: u8,
    #[serde(default = "default_probability")]
    pub probability: f32,
    pub micro_shift: i8,
    /// 1..=4 repeated hits per step.
    #[serde(default = "default_ratchet")]
    pub ratchet: u8,
    /// Gate-length multiplier (0.1..=2.0; 1.0 = legacy 45% of a step).
    #[serde(default = "default_one_f32")]
    pub gate: f32,
    /// Accent raises velocity and filter drive slightly.
    #[serde(default)]
    pub accent: bool,
}
impl Default for StepData {
    fn default() -> Self {
        Self {
            active: false,
            velocity: 100,
            note: 60,
            probability: 1.0,
            micro_shift: 0,
            ratchet: 1,
            gate: 1.0,
            accent: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoopState {
    Empty,
    Armed,
    Recording,
    Playing,
    Overdubbing,
    Muted,
}

/// serde has no impl for arrays >32; (de)serialize parameter arrays as a sequence.
mod arr_params {
    use super::PARAM_COUNT;
    use serde::de::{self, SeqAccess, Visitor};
    use serde::ser::SerializeSeq;
    use serde::{Deserializer, Serializer};
    use std::fmt;

    pub fn serialize<S: Serializer>(v: &[f32; PARAM_COUNT], s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(PARAM_COUNT))?;
        for x in v {
            seq.serialize_element(x)?;
        }
        seq.end()
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[f32; PARAM_COUNT], D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = [f32; PARAM_COUNT];
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                write!(f, "array of {PARAM_COUNT} f32")
            }
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<[f32; PARAM_COUNT], A::Error> {
                let mut out = [0f32; PARAM_COUNT];
                for (i, slot) in out.iter_mut().enumerate() {
                    *slot = seq
                        .next_element()?
                        .ok_or_else(|| de::Error::invalid_length(i, &self))?;
                }
                // Reject oversized arrays instead of silently truncating them.
                if seq.next_element::<de::IgnoredAny>()?.is_some() {
                    return Err(de::Error::invalid_length(PARAM_COUNT + 1, &self));
                }
                Ok(out)
            }
        }
        d.deserialize_seq(V)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetryFrame {
    pub playing: bool,
    pub bpm: f32,
    pub bar: u32,
    pub beat: u32,      // 0..3
    pub step16: u32,    // 0..63 across 4 bars
    pub song_step: u32, // sequencer step
    pub rms_l: f32,
    pub rms_r: f32,
    pub peak_l: f32,
    pub peak_r: f32,
    pub cpu_load: f32, // callback_duration / block_duration estimate 0..1+
    pub active_voices: u32,
    pub looper_states: [LoopState; 8],
    pub looper_phase: [f32; 8], // 0..1 playhead
    pub current_step: i32,      // -1 if sequencer off
    pub resampling_pad: i32,
    pub selected_pad: usize,
    pub pad_loaded: [bool; 16],
    /// Current target param values in `ParamId::all()` order (hardware/UI mirror).
    #[serde(with = "arr_params")]
    pub params: [f32; PARAM_COUNT],
    /// Active synth notes (zero-padded, `active_notes_len` valid).
    pub active_notes: [u8; 16],
    pub active_notes_len: u8,
    /// Sampler pads with a sounding voice, bit i = pad i.
    pub pad_active_mask: u16,
    /// Sequencer state for the selected pattern/channel (UI mirror).
    pub seq_selected_channel: u8,
    pub seq_active_pattern: u8,
    /// 64 step-active bits for (active_pattern, selected_channel), byte-packed.
    pub seq_steps: [u8; 8],
    /// Live sequencer recording armed/active.
    pub recording: bool,
    /// 16 channel mute/solo bits (UI + hardware mirror).
    pub channel_muted: u16,
    pub channel_solo: u16,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub bpm: f32,
    pub swing: f32,
    pub master_gain: f32,
    pub params: Vec<(ParamId, f32)>,
    pub sequencer_enabled: bool,
    pub pattern_length: usize,
    pub active_pattern: usize,
    /// patterns[pattern][channel][step]
    pub patterns: Vec<Vec<Vec<StepData>>>,
    pub channel_sources: Vec<ChannelSource>,
    pub sample_names: Vec<String>, // 16 slots, "" = empty (files live beside project.json)
    #[serde(default)]
    pub channel_muted: Vec<bool>,
    #[serde(default)]
    pub channel_solo: Vec<bool>,
    /// Per-pad sampler voice parameters (16 slots; empty = engine defaults).
    #[serde(default)]
    pub pad_params: Vec<Vec<(ParamId, f32)>>,
}
impl Default for Project {
    fn default() -> Self {
        Self {
            name: "Untitled".into(),
            bpm: 120.0,
            swing: 0.0,
            master_gain: 0.8,
            params: vec![],
            sequencer_enabled: false,
            pattern_length: 16,
            active_pattern: 0,
            patterns: vec![vec![vec![StepData::default(); 64]; 8]; 8],
            channel_sources: vec![ChannelSource::Synth; 8],
            sample_names: vec![String::new(); 16],
            channel_muted: vec![false; 8],
            channel_solo: vec![false; 8],
            pad_params: vec![vec![]; 16],
        }
    }
}

#[cfg(test)]
mod telemetry_tests {
    use super::*;
    #[test]
    fn telemetry_new_fields_roundtrip() {
        let mut params = [0f32; PARAM_COUNT];
        params[0] = 1.0;
        params[44] = 122.0;
        let f = TelemetryFrame {
            playing: true,
            bpm: 122.0,
            bar: 3,
            beat: 1,
            step16: 9,
            song_step: 4,
            rms_l: 0.1,
            rms_r: 0.2,
            peak_l: 0.3,
            peak_r: 0.4,
            cpu_load: 0.05,
            active_voices: 2,
            looper_states: [LoopState::Playing; 8],
            looper_phase: [0.5; 8],
            current_step: 7,
            resampling_pad: -1,
            selected_pad: 3,
            pad_loaded: [true; 16],
            params,
            active_notes: [60, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            active_notes_len: 2,
            pad_active_mask: 0b101,
            seq_selected_channel: 2,
            seq_active_pattern: 1,
            seq_steps: [0xFF, 0, 0, 0, 0, 0, 0, 0x80],
            recording: false,
            channel_muted: 0,
            channel_solo: 0,
        };
        let j = serde_json::to_value(&f).unwrap();
        assert_eq!(j["params"].as_array().unwrap().len(), PARAM_COUNT);
        assert_eq!(j["params"][44], 122.0);
        assert_eq!(j["active_notes_len"], 2);
        assert_eq!(j["pad_active_mask"], 5);
        assert_eq!(j["seq_steps"][7], 128);
        let back: TelemetryFrame = serde_json::from_value(j).unwrap();
        assert_eq!(back.params, params);
        assert_eq!(back.seq_steps, f.seq_steps);
    }
}

#[cfg(test)]
mod arr_params_tests {
    use super::*;

    #[derive(Debug, Deserialize)]
    struct Holder {
        #[serde(with = "arr_params")]
        params: [f32; PARAM_COUNT],
    }

    #[test]
    fn rejects_short_and_trailing_arrays() {
        let short = serde_json::json!({ "params": vec![0.0f32; PARAM_COUNT - 1] });
        assert!(serde_json::from_value::<Holder>(short).is_err());

        let mut trailing = vec![0.0f32; PARAM_COUNT];
        trailing.push(1.0);
        let long = serde_json::json!({ "params": trailing });
        assert!(serde_json::from_value::<Holder>(long).is_err());

        let ok = serde_json::json!({ "params": vec![0.0f32; PARAM_COUNT] });
        let h = serde_json::from_value::<Holder>(ok).expect("param array decodes");
        assert_eq!(h.params.len(), PARAM_COUNT);
    }
}

#[cfg(test)]
mod param_spec_tests {
    use super::*;

    #[test]
    fn param_specs_match_enum_order_and_ranges() {
        assert_eq!(PARAM_SPECS.len(), ParamId::all().len());
        for (i, id) in ParamId::all().iter().enumerate() {
            assert_eq!(*id as usize, i);
            let spec = PARAM_SPECS[i];
            assert!(spec.min <= spec.max, "{id:?}");
            assert!(
                spec.default >= spec.min && spec.default <= spec.max,
                "{id:?}"
            );
        }
        assert_eq!(ParamId::Tempo.spec().default, 122.0);
        assert!(ParamId::SynthEngine.spec().discrete);
        assert!(ParamId::SampleMode.spec().discrete);
    }
}
