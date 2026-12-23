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
}

impl ParamId {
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
        name: String,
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

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StepData {
    pub active: bool,
    pub velocity: u8,
    pub note: u8,
    pub probability: f32,
    pub micro_shift: i8,
}
impl Default for StepData {
    fn default() -> Self {
        Self {
            active: false,
            velocity: 100,
            note: 60,
            probability: 1.0,
            micro_shift: 0,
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

/// serde has no impl for [f32; 45] (arrays >32); (de)serialize as a sequence.
mod arr45 {
    use serde::de::{self, SeqAccess, Visitor};
    use serde::ser::SerializeSeq;
    use serde::{Deserializer, Serializer};
    use std::fmt;

    pub fn serialize<S: Serializer>(v: &[f32; 45], s: S) -> Result<S::Ok, S::Error> {
        let mut seq = s.serialize_seq(Some(45))?;
        for x in v {
            seq.serialize_element(x)?;
        }
        seq.end()
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[f32; 45], D::Error> {
        struct V;
        impl<'de> Visitor<'de> for V {
            type Value = [f32; 45];
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("array of 45 f32")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<[f32; 45], A::Error> {
                let mut out = [0f32; 45];
                for (i, slot) in out.iter_mut().enumerate() {
                    *slot = seq
                        .next_element()?
                        .ok_or_else(|| de::Error::invalid_length(i, &self))?;
                }
                // Reject oversized arrays instead of silently truncating them.
                if seq.next_element::<de::IgnoredAny>()?.is_some() {
                    return Err(de::Error::invalid_length(46, &self));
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
    #[serde(with = "arr45")]
    pub params: [f32; 45],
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
        }
    }
}

#[cfg(test)]
mod telemetry_tests {
    use super::*;
    #[test]
    fn telemetry_new_fields_roundtrip() {
        let mut params = [0f32; 45];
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
        };
        let j = serde_json::to_value(&f).unwrap();
        assert_eq!(j["params"].as_array().unwrap().len(), 45);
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
mod arr45_tests {
    use super::*;

    #[derive(Debug, Deserialize)]
    struct Holder {
        #[serde(with = "arr45")]
        params: [f32; 45],
    }

    #[test]
    fn rejects_short_and_trailing_arrays() {
        let short = serde_json::json!({ "params": vec![0.0f32; 44] });
        assert!(serde_json::from_value::<Holder>(short).is_err());

        let mut trailing = vec![0.0f32; 45];
        trailing.push(1.0);
        let long = serde_json::json!({ "params": trailing });
        assert!(serde_json::from_value::<Holder>(long).is_err());

        let ok = serde_json::json!({ "params": vec![0.0f32; 45] });
        let h = serde_json::from_value::<Holder>(ok).expect("45 values decode");
        assert_eq!(h.params.len(), 45);
    }
}
