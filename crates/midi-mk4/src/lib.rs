//! Novation Launchkey Mini 25 MK4 driver.
//!
//! Translates hardware MIDI into `protocol::AudioCommand` pushed through an
//! `std::sync::mpsc::Sender` supplied by host. Host merges UI+MIDI senders via
//! mpsc into a single rtrb producer for audio thread (rtrb is SPSC).

use protocol::{AudioCommand, LooperAction, ParamId};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub const ENTER_DAW: [u8; 3] = [0x9F, 0x0C, 0x7F];
pub const EXIT_DAW: [u8; 3] = [0x9F, 0x0C, 0x00];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PadMode {
    #[default]
    Looper,
    Sampler,
    Sequencer,
}
impl PadMode {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Sampler,
            2 => Self::Sequencer,
            _ => Self::Looper,
        }
    }
    fn to_u8(self) -> u8 {
        match self {
            Self::Looper => 0,
            Self::Sampler => 1,
            Self::Sequencer => 2,
        }
    }
}

/// Pad LED: `channel` 1 solid, 2 flash, 3 pulse. `palette` 0..127 color index (velocity value).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PadLed {
    pub palette: u8,
    pub channel: u8,
}
impl PadLed {
    pub fn off() -> Self {
        Self {
            palette: 0,
            channel: 1,
        }
    }
    pub fn solid(p: u8) -> Self {
        Self {
            palette: p.min(127),
            channel: 1,
        }
    }
    pub fn flash(p: u8) -> Self {
        Self {
            palette: p.min(127),
            channel: 2,
        }
    }
    pub fn pulse(p: u8) -> Self {
        Self {
            palette: p.min(127),
            channel: 3,
        }
    }
}
impl Default for PadLed {
    fn default() -> Self {
        Self::off()
    }
}

// Novation palette indices (MK4/LP velocity palette). Named medium shades:
// black/white/greys low, hues in steps. Table below also has dark/light variants
// at adjacent indices for nearest-match `color_index`.
pub const PALETTE_BLACK: u8 = 0;
pub const PALETTE_WHITE: u8 = 1;
pub const PALETTE_RED: u8 = 5;
pub const PALETTE_ORANGE: u8 = 13;
pub const PALETTE_AMBER: u8 = 17;
pub const PALETTE_YELLOW: u8 = 21;
pub const PALETTE_LIME: u8 = 29;
pub const PALETTE_GREEN: u8 = 37;
pub const PALETTE_TEAL: u8 = 45;
pub const PALETTE_CYAN: u8 = 49;
pub const PALETTE_BLUE: u8 = 57;
pub const PALETTE_PURPLE: u8 = 69;
pub const PALETTE_MAGENTA: u8 = 73;
pub const PALETTE_PINK: u8 = 81;

/// (palette index, r, g, b) — small nearest-match table.
pub const PALETTE_TABLE: [(u8, u8, u8, u8); 36] = [
    (0, 0, 0, 0),
    (1, 255, 255, 255),
    (2, 128, 128, 128),
    (3, 64, 64, 64),
    (4, 92, 0, 0),
    (5, 255, 0, 0),
    (6, 255, 80, 80),
    (12, 92, 32, 0),
    (13, 255, 128, 0),
    (14, 255, 180, 80),
    (16, 92, 64, 0),
    (17, 255, 176, 0),
    (18, 255, 210, 90),
    (20, 92, 92, 0),
    (21, 255, 255, 0),
    (22, 255, 255, 110),
    (28, 32, 92, 0),
    (29, 128, 255, 0),
    (30, 190, 255, 90),
    (36, 0, 92, 0),
    (37, 0, 255, 0),
    (38, 90, 255, 90),
    (44, 0, 92, 92),
    (45, 0, 255, 191),
    (46, 90, 255, 220),
    (48, 0, 64, 92),
    (49, 0, 191, 255),
    (50, 90, 220, 255),
    (56, 0, 0, 92),
    (57, 0, 0, 255),
    (58, 90, 90, 255),
    (68, 64, 0, 92),
    (69, 128, 0, 255),
    (72, 92, 0, 92),
    (73, 255, 0, 255),
    (81, 255, 90, 140),
];

/// Nearest palette index to RGB (squared Euclidean over `PALETTE_TABLE`).
pub fn color_index(r: u8, g: u8, b: u8) -> u8 {
    let mut best = PALETTE_TABLE[0];
    let mut best_d = u32::MAX;
    for &(idx, pr, pg, pb) in &PALETTE_TABLE {
        let d = (r as i32 - pr as i32).pow(2) as u32
            + (g as i32 - pg as i32).pow(2) as u32
            + (b as i32 - pb as i32).pow(2) as u32;
        if d < best_d {
            best_d = d;
            best = (idx, pr, pg, pb);
        }
    }
    best.0
}

/// Pad index 0..7 -> 0x60..0x67, 8..15 -> 0x70..0x77. Out-of-range clamped to 15.
pub fn pad_note(index: usize) -> u8 {
    let i = index.min(15);
    if i < 8 {
        0x60 + i as u8
    } else {
        0x70 + (i - 8) as u8
    }
}
fn pad_index_from_note(note: u8) -> Option<usize> {
    match note {
        // DAW mode ranges (primary)
        0x60..=0x67 => Some((note - 0x60) as usize),
        0x70..=0x77 => Some(8 + (note - 0x70) as usize),
        // Standalone/Custom fallback if DAW handshake was missed:
        // pads send C1.. (36..) bottom row first, then top row.
        36..=43 => Some(8 + (note - 36) as usize),
        44..=51 => Some((note - 44) as usize),
        _ => None,
    }
}

/// Real (min, max) for encoder-table params, mirroring the UI/engine ranges.
pub fn param_range(param: ParamId) -> (f32, f32) {
    use ParamId::*;
    match param {
        SamplePitch => (-12.0, 12.0),
        SampleFineCents => (-100.0, 100.0),
        SamplePan | SynthPan => (-1.0, 1.0),
        SampleRelease | AmpDecay | SampleDecay => (0.0, 2.0),
        UnisonVoices => (1.0, 7.0),
        FmRatio => (0.25, 8.0),
        _ => (0.0, 1.0),
    }
}

/// DAW-mode button CCs (Programmer's Reference, "The surface in DAW mode";
/// buttons report on channel 1, value 127 press / 0 release). Mini SKUs only
/// have Play + Record physically (no Stop button): Play toggles transport.
pub const CC_TRACK_LEFT: u8 = 0x67;
pub const CC_TRACK_RIGHT: u8 = 0x66;
pub const CC_TRACK_LEFT_SHIFTED: u8 = 0x6D; // device sends instead while Shift held
pub const CC_TRACK_RIGHT_SHIFTED: u8 = 0x6C;
pub const CC_PAD_UP: u8 = 0x6A;
pub const CC_PAD_DOWN: u8 = 0x6B;
pub const CC_SCENE_LAUNCH: u8 = 0x68;
pub const CC_FUNCTION: u8 = 0x69;
pub const CC_PARAM_UP: u8 = 0x33;
pub const CC_PARAM_DOWN: u8 = 0x34;
pub const CC_CAPTURE: u8 = 0x4A;
pub const CC_QUANTIZE: u8 = 0x4B;
pub const CC_METRONOME: u8 = 0x4C;
pub const CC_UNDO: u8 = 0x4D;
pub const CC_PLAY: u8 = 0x73;
pub const CC_STOP: u8 = 0x74;
pub const CC_RECORD: u8 = 0x75;
pub const CC_LOOP: u8 = 0x76;
/// Feature-report CCs on channel 7 (status B6h): Shift state + layout reports.
/// The device reports physical Shift as CC63 (alt CC72); it must be tracked
/// here or Shift+anything can never work host-side.
pub const CC_SHIFT: u8 = 0x3F;
pub const CC_SHIFT_ALT: u8 = 0x48;
pub const CC_PAD_LAYOUT: u8 = 0x1D;
pub const CC_PAD_LAYOUT_ALT: u8 = 0x40;
pub const CC_ENC_LAYOUT: u8 = 0x1E;
pub const CC_ENC_LAYOUT_ALT: u8 = 0x41;
pub const CC_FADER_LAYOUT: u8 = 0x1F;
pub const CC_DAW_DRUM_RACK: u8 = 0x54;
pub const CC_ENC_RELATIVE: u8 = 0x45;
pub const CC_TOUCH_EVENTS: u8 = 0x47;
/// Pad layout values (CC29): 1=Drum, 2=DAW, 15=DAW Drum.
pub const PAD_LAYOUT_DAW: u8 = 2;
pub const PAD_LAYOUT_DAW_DRUM: u8 = 15;

/// Driver UI state consulted by `translate_transport` for toggles and
/// +/- navigation (`pattern`/`channel` are the last-known selections).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportState {
    pub selected_pad: usize,
    pub playing: bool,
    pub seq_enabled: bool,
    pub recording: bool,
    pub pattern: usize,
    pub channel: usize,
}

/// Pure button translation. `value` 0 = release (ignored).
pub fn translate_transport(
    cc: u8,
    value: u8,
    shift: bool,
    mode: PadMode,
    state: TransportState,
) -> Option<AudioCommand> {
    let TransportState {
        selected_pad,
        playing,
        seq_enabled,
        recording,
        pattern,
        channel,
    } = state;
    if value == 0 {
        return None;
    }
    let sel = selected_pad.min(15);
    Some(match cc {
        // Mini SKUs have no Stop button: Play toggles transport.
        CC_PLAY => AudioCommand::SetPlaying { playing: !playing },
        CC_STOP => AudioCommand::SetPlaying { playing: false },
        CC_RECORD => {
            if mode == PadMode::Looper && !shift {
                AudioCommand::Looper {
                    track: 0,
                    action: LooperAction::ArmRecord,
                }
            } else if mode == PadMode::Sequencer {
                AudioCommand::SetRecording {
                    recording: !recording,
                }
            } else {
                AudioCommand::ArmResample {
                    pad: sel,
                    bars: 4.0,
                }
            }
        }
        CC_LOOP => AudioCommand::SequencerToggle {
            enabled: !seq_enabled,
        },
        CC_TRACK_LEFT | CC_TRACK_LEFT_SHIFTED => AudioCommand::SequencerSelectPattern {
            pattern: (pattern + 7) % 8,
        },
        CC_TRACK_RIGHT | CC_TRACK_RIGHT_SHIFTED | CC_PARAM_UP => {
            AudioCommand::SequencerSelectPattern {
                pattern: (pattern + 1) % 8,
            }
        }
        CC_PARAM_DOWN => AudioCommand::SequencerSelectPattern {
            pattern: (pattern + 7) % 8,
        },
        CC_PAD_UP => AudioCommand::SequencerSelectChannel {
            channel: (channel + 15) % 16,
        },
        CC_PAD_DOWN => AudioCommand::SequencerSelectChannel {
            channel: (channel + 1) % 16,
        },
        CC_SCENE_LAUNCH => AudioCommand::SetPlaying { playing: true },
        CC_CAPTURE => AudioCommand::ArmResample {
            pad: sel,
            bars: 1.0,
        },
        CC_UNDO => AudioCommand::Looper {
            track: 0,
            action: LooperAction::Undo,
        },
        _ => return None,
    })
}

/// Note-On on channel 1/2/3 (solid/flash/pulse), velocity = palette index.
pub fn led_message(index: usize, led: PadLed) -> [u8; 3] {
    let ch = led.channel.clamp(1, 3);
    [0x90 | (ch - 1), pad_note(index), led.palette.min(127)]
}

/// Relative encoder decode: 0..63 clockwise (+v), 64..127 counterclockwise (v-128). Pivot 64.
pub fn decode_encoder_delta(value: u8) -> i32 {
    let v = (value & 0x7F) as i32;
    if v < 64 {
        v
    } else {
        v - 128
    }
}

/// Mini-SKU display SysEx bodies (without F0/F7 framing):
/// configure: `04h <target> <config>`; text: `06h <target> (<field> <text>)+`.
/// Target 0x20 = stationary display; config bit6 = auto temp display on
/// change, low 5 bits = arrangement (1 = 2 lines: name + text value).
pub fn oled_messages(lines: &[&str]) -> Vec<Vec<u8>> {
    const HDR: [u8; 6] = [0xF0, 0x00, 0x20, 0x29, 0x02, 0x13];
    let mut cfg = HDR.to_vec();
    cfg.extend_from_slice(&[0x04, 0x20, 0x41]); // arrangement 1 + auto-trigger
    cfg.push(0xF7);
    let mut txt = HDR.to_vec();
    txt.extend_from_slice(&[0x06, 0x20]);
    for (i, line) in lines.iter().take(2).enumerate() {
        txt.push(i as u8);
        for b in line.bytes().take(32) {
            txt.push(if b.is_ascii() { b } else { b'?' });
        }
    }
    txt.push(0xF7);
    vec![cfg, txt]
}

/// Legacy single-message builder kept for compatibility (unused by set_oled).
pub fn build_oled_sysex(lines: &[&str]) -> Vec<u8> {
    let mut out = vec![0xF0, 0x00, 0x20, 0x29, 0x02, 0x13, 0x01];
    for line in lines.iter().take(4) {
        let mut n = 0usize;
        for b in line.bytes() {
            if n >= 24 {
                break;
            }
            out.push(if b.is_ascii() { b } else { b'?' });
            n += 1;
        }
        while n < 24 {
            out.push(b' ');
            n += 1;
        }
    }
    out.push(0xF7);
    out
}

pub fn clock_messages_per_bar() -> u32 {
    24
}

// --- Sequencer step mirror (selected channel, 64 steps). Driver cannot know engine state, so it toggles mirror. ---
thread_local! {
    static STEP_MIRROR: RefCell<[bool; 64]> = const { RefCell::new([false; 64]) };
}
pub fn sync_step_mirror(step: usize, active: bool) {
    STEP_MIRROR.with(|m| {
        let mut m = m.borrow_mut();
        if step < 64 {
            m[step] = active;
        }
    });
}
pub fn step_mirror(step: usize) -> bool {
    if step >= 64 {
        return false;
    }
    STEP_MIRROR.with(|m| m.borrow()[step])
}
fn toggle_step(step: usize) -> bool {
    STEP_MIRROR.with(|m| {
        let mut m = m.borrow_mut();
        if step < 64 {
            m[step] = !m[step];
            m[step]
        } else {
            true
        }
    })
}

pub fn translate_pad_release(mode: PadMode, pad: usize) -> Option<AudioCommand> {
    match mode {
        PadMode::Sampler => Some(AudioCommand::ReleasePad { pad }),
        _ => None,
    }
}

/// Pure pad translation (no shift). Looper: 0..7 ArmRecord(track=pad), engine decides
/// record/overdub semantics; 8..15 Mute(track=pad-8), engine toggles mute. Sampler:
/// press TriggerPad, vel 0 None (use translate_pad_release). Sequencer: toggles internal
/// step mirror (see sync_step_mirror) and sends SequencerStep{active: mirrored}.
pub fn translate_pad(
    mode: PadMode,
    pad: usize,
    velocity: u8,
    selected_channel: usize,
) -> Option<AudioCommand> {
    translate_pad_shifted(mode, pad, velocity, selected_channel, false)
}

pub fn translate_pad_shifted(
    mode: PadMode,
    pad: usize,
    velocity: u8,
    selected_channel: usize,
    shift: bool,
) -> Option<AudioCommand> {
    if pad >= 16 || velocity == 0 {
        return None;
    }
    if shift {
        match mode {
            PadMode::Sampler => return Some(AudioCommand::ArmResample { pad, bars: 4.0 }),
            PadMode::Looper if pad >= 8 => {
                return Some(AudioCommand::Looper {
                    track: pad - 8,
                    action: LooperAction::Clear,
                })
            }
            _ => {}
        }
    }
    match mode {
        PadMode::Looper => {
            if pad < 8 {
                Some(AudioCommand::Looper {
                    track: pad,
                    action: LooperAction::ArmRecord,
                })
            } else {
                Some(AudioCommand::Looper {
                    track: pad - 8,
                    action: LooperAction::Mute,
                })
            }
        }
        PadMode::Sampler => Some(AudioCommand::TriggerPad { pad, velocity }),
        PadMode::Sequencer => {
            let active = toggle_step(pad);
            Some(AudioCommand::SequencerStep {
                channel: selected_channel,
                step: pad,
                active,
                velocity,
                note: 60,
                probability: 1.0,
            })
        }
    }
}

const ENCODER_TABLES: [[ParamId; 8]; 3] = [
    // Looper
    [
        ParamId::MasterGain,
        ParamId::FilterCutoff,
        ParamId::FilterResonance,
        ParamId::ChorusMix,
        ParamId::DelayMix,
        ParamId::ReverbMix,
        ParamId::Swing,
        ParamId::SynthLevel,
    ],
    // Sampler (per selected pad, full modern voice controls)
    [
        ParamId::SampleStart,
        ParamId::SampleEnd,
        ParamId::SamplePitch,
        ParamId::SampleFilterCutoff,
        ParamId::SampleAttack,
        ParamId::SampleRelease,
        ParamId::SampleLoopStart,
        ParamId::SampleLoopEnd,
    ],
    // Sequencer
    [
        ParamId::FilterCutoff,
        ParamId::FilterResonance,
        ParamId::ModEnvAmount,
        ParamId::AmpDecay,
        ParamId::FilterDrive,
        ParamId::DelayMix,
        ParamId::ReverbMix,
        ParamId::Swing,
    ],
];

/// Encoder tick -> (param, real-world value, new normalized 0..1).
/// `current_norm` is the stored normalized position for this physical encoder.
pub fn translate_encoder(
    mode: PadMode,
    encoder: usize,
    value: u8,
    current_norm: f32,
) -> Option<(ParamId, f32, f32)> {
    if encoder >= 8 {
        return None;
    }
    let param = ENCODER_TABLES[mode.to_u8() as usize][encoder];
    let norm = (current_norm + decode_encoder_delta(value) as f32 * 0.01).clamp(0.0, 1.0);
    let (mn, mx) = param_range(param);
    Some((param, mn + norm * (mx - mn), norm))
}

/// Absolute-style encoder delta (CC 21..28 fallback): signed shortest delta.
pub fn absolute_delta(prev: i32, now: i32) -> i32 {
    let mut d = now - prev;
    if d > 64 {
        d -= 128;
    }
    if d < -64 {
        d += 128;
    }
    d
}

pub fn scan_ports() -> Vec<String> {
    match midir::MidiInput::new("midi-mk4-scan") {
        Ok(input) => input
            .ports()
            .iter()
            .filter_map(|p| input.port_name(p).ok())
            .collect(),
        Err(_) => Vec::new(),
    }
}

struct Shared {
    mode: AtomicU8,
    shift: AtomicBool,
    selected_pad: AtomicUsize,
    selected_channel: AtomicUsize,
    playing: AtomicBool,
    seq_enabled: AtomicBool,
    recording: AtomicBool,
    pattern: AtomicUsize,
    pad_layout: AtomicU8,
    /// Connection instant: the device emits a burst of state-sync messages
    /// (button/encoder reports, sometimes a Real-Time Start) right after
    /// DAW entry. Transport presses and note-ons inside this window are
    /// ignored so plug-in alone cannot start the sequencer or stick notes.
    born: Mutex<std::time::Instant>,
    encoder_values: Mutex<[f32; 8]>,
    encoder_abs: Mutex<[i32; 8]>,
}
impl Shared {
    fn new() -> Self {
        Self {
            mode: AtomicU8::new(0),
            shift: AtomicBool::new(false),
            selected_pad: AtomicUsize::new(0),
            selected_channel: AtomicUsize::new(0),
            playing: AtomicBool::new(false),
            seq_enabled: AtomicBool::new(true),
            recording: AtomicBool::new(false),
            pattern: AtomicUsize::new(0),
            pad_layout: AtomicU8::new(PAD_LAYOUT_DAW),
            born: Mutex::new(std::time::Instant::now()),
            encoder_values: Mutex::new([0.5; 8]),
            encoder_abs: Mutex::new([-999; 8]),
        }
    }
}

fn push(tx: &std::sync::mpsc::Sender<AudioCommand>, cmd: AudioCommand) {
    if midi_debug() {
        eprintln!("[midi:cmd] {cmd:?}");
    }
    let _ = tx.send(cmd);
}

/// True during the post-connect state-sync burst (see Shared::born).
fn handshake_elapsed(shared: &Shared) -> std::time::Duration {
    shared
        .born
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .elapsed()
}
fn in_handshake(shared: &Shared) -> bool {
    handshake_elapsed(shared) < std::time::Duration::from_millis(3000)
}
fn in_handshake_notes(shared: &Shared) -> bool {
    handshake_elapsed(shared) < std::time::Duration::from_millis(2000)
}
fn reset_handshake(shared: &Shared) {
    *shared.born.lock().unwrap_or_else(|e| e.into_inner()) = std::time::Instant::now();
}

fn daw_in_name(names: &[String]) -> Option<String> {
    names
        .iter()
        .find(|n| n.to_ascii_lowercase().contains("daw"))
        .cloned()
}
fn daw_out_name(names: &[String]) -> Option<String> {
    daw_in_name(names)
}
fn keys_port_name(names: &[String]) -> Option<String> {
    names
        .iter()
        .find(|n| {
            n.to_ascii_lowercase().contains("launchkey") && !n.to_ascii_lowercase().contains("daw")
        })
        .cloned()
}

pub fn midi_debug() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("NOIZMAKER_MIDI_DEBUG").is_some())
}
fn dbg_log(tag: &str, msg: &[u8]) {
    if midi_debug() {
        eprintln!("[midi:{tag}] {:02x?}", msg);
    }
}

/// Send an encoder absolute/relative update for physical encoder `enc`.
fn push_encoder(
    tx: &std::sync::mpsc::Sender<AudioCommand>,
    shared: &Shared,
    mode: PadMode,
    enc: usize,
    delta: i32,
) {
    let param = ENCODER_TABLES[mode.to_u8() as usize][enc];
    let (mn, mx) = param_range(param);
    // Shift held = fine adjust (1/10 step), matching the device's own convention.
    let step = if shared.shift.load(Ordering::Relaxed) {
        0.001
    } else {
        0.01
    };
    let mut vals = shared
        .encoder_values
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let norm = (vals[enc] + delta as f32 * step).clamp(0.0, 1.0);
    vals[enc] = norm;
    drop(vals);
    push(
        tx,
        AudioCommand::SetParam {
            param,
            value: mn + norm * (mx - mn),
        },
    );
}

fn handle_keys(tx: &std::sync::mpsc::Sender<AudioCommand>, shared: &Shared, msg: &[u8]) {
    dbg_log("keys", msg);
    if msg.len() == 1 {
        // Standalone-mode transport on Mini SKUs is MIDI Real-Time Start/Stop.
        match msg[0] {
            0xFA if !in_handshake(shared) => {
                let now = !shared.playing.load(Ordering::Relaxed);
                shared.playing.store(now, Ordering::Relaxed);
                push(tx, AudioCommand::SetPlaying { playing: now });
            }
            0xFC if !in_handshake(shared) => {
                shared.playing.store(false, Ordering::Relaxed);
                push(tx, AudioCommand::SetPlaying { playing: false });
            }
            _ => {}
        }
        return;
    }
    if msg.len() < 3 {
        return;
    }
    match msg[0] & 0xF0 {
        0x90 if msg[2] > 0 => {
            if in_handshake_notes(shared) {
                return;
            } // plug-in burst: no stuck notes
            let ch = msg[0] & 0x0F;
            // Drum-layout pads arrive here as ch10 notes 36..51 (standalone).
            if ch == 9 {
                if let Some(pad) = pad_index_from_note(msg[1]) {
                    push(tx, AudioCommand::SelectPad { pad });
                    push(
                        tx,
                        AudioCommand::TriggerPad {
                            pad,
                            velocity: msg[2],
                        },
                    );
                    return;
                }
            }
            push(
                tx,
                AudioCommand::NoteOn {
                    channel: ch,
                    note: msg[1],
                    velocity: msg[2],
                },
            );
        }
        0x80 | 0x90 => {
            let ch = msg[0] & 0x0F;
            if ch == 9 {
                if let Some(pad) = pad_index_from_note(msg[1]) {
                    push(tx, AudioCommand::ReleasePad { pad });
                    return;
                }
            }
            push(
                tx,
                AudioCommand::NoteOff {
                    channel: ch,
                    note: msg[1],
                },
            );
        }
        _ => {}
    }
}

fn handle_daw(tx: &std::sync::mpsc::Sender<AudioCommand>, shared: &Shared, msg: &[u8]) {
    dbg_log("daw", msg);
    if msg.len() == 1 {
        match msg[0] {
            0xFA if !in_handshake(shared) => {
                let now = !shared.playing.load(Ordering::Relaxed);
                shared.playing.store(now, Ordering::Relaxed);
                push(tx, AudioCommand::SetPlaying { playing: now });
            }
            0xFC if !in_handshake(shared) => {
                shared.playing.store(false, Ordering::Relaxed);
                push(tx, AudioCommand::SetPlaying { playing: false });
            }
            _ => {}
        }
        return;
    }
    if msg.len() < 3 {
        return;
    }
    let mode = PadMode::from_u8(shared.mode.load(Ordering::Relaxed));
    let shift = shared.shift.load(Ordering::Relaxed);
    match msg[0] & 0xF0 {
        0x90 | 0x80 => {
            let vel = if msg[0] & 0xF0 == 0x90 { msg[2] } else { 0 };
            let ch = msg[0] & 0x0F;
            // DAW-layout pads: notes 0x60..0x77. DAW-Drum-layout pads: ch10
            // notes 36..51. Anything else on this port is a redirected key.
            let pad = pad_index_from_note(msg[1]);
            match pad {
                Some(pad) if (0x60..=0x77).contains(&msg[1]) || ch == 9 => {
                    if vel > 0 && in_handshake_notes(shared) {
                        return;
                    }
                    let selch = shared.selected_channel.load(Ordering::Relaxed);
                    if vel > 0 {
                        // Selecting the pad in the engine keeps UI selection,
                        // sample-param edits and resample targeting in sync.
                        if mode == PadMode::Sampler && !shift {
                            shared.selected_pad.store(pad, Ordering::Relaxed);
                            push(tx, AudioCommand::SelectPad { pad });
                        }
                        if let Some(cmd) = translate_pad_shifted(mode, pad, vel, selch, shift) {
                            push(tx, cmd);
                        }
                    } else if let Some(cmd) = translate_pad_release(mode, pad) {
                        push(tx, cmd);
                    }
                }
                _ if ch == 15 && (msg[1] == 11 || msg[1] == 12) => {
                    // Echo of our ENTER_DAW / feature-enable (9F 0Bh/0Ch 7Fh):
                    // never a performance note.
                    if vel > 0 && midi_debug() {
                        eprintln!("[midi:daw] handshake echo ignored note={}", msg[1]);
                    }
                }
                _ => handle_keys(tx, shared, msg),
            }
        }
        0xB0 => {
            let cc = msg[1];
            let value = msg[2];
            let channel = msg[0] & 0x0F;
            // Shift state reports (ch7 feature reports): this is how the
            // physical Shift button reaches the host in DAW mode.
            if (cc == CC_SHIFT || cc == CC_SHIFT_ALT) && channel == 6 {
                shared.shift.store(value > 0, Ordering::Relaxed);
                return;
            }
            // Layout reports from the device (user pressed Shift+pad on the
            // hardware itself): track pad layout so drum notes decode right.
            if (cc == CC_PAD_LAYOUT || cc == CC_PAD_LAYOUT_ALT) && channel == 6 {
                shared.pad_layout.store(value, Ordering::Relaxed);
                return;
            }
            if (cc == CC_ENC_LAYOUT || cc == CC_ENC_LAYOUT_ALT || cc == CC_FADER_LAYOUT)
                && channel == 6
            {
                return; // encoding (absolute vs relative) handled per-message below
            }
            if cc == CC_DAW_DRUM_RACK && channel == 6 {
                shared.pad_layout.store(
                    if value > 0 {
                        PAD_LAYOUT_DAW_DRUM
                    } else {
                        PAD_LAYOUT_DAW
                    },
                    Ordering::Relaxed,
                );
                return;
            }
            // Transport / navigation buttons report on channel 1 only (B0h).
            // Feature CCs on B6h share numbers (115 = external feedback,
            // 116-118 = power-on defaults) and must never act as transport.
            if channel == 0 && in_handshake(shared) {
                if midi_debug() {
                    eprintln!("[midi:daw] handshake burst suppressed cc={cc} v={value}");
                }
                return;
            }
            let transport_cmd = if channel == 0 {
                translate_transport(
                    cc,
                    value,
                    shift,
                    mode,
                    TransportState {
                        selected_pad: shared.selected_pad.load(Ordering::Relaxed),
                        playing: shared.playing.load(Ordering::Relaxed),
                        seq_enabled: shared.seq_enabled.load(Ordering::Relaxed),
                        recording: shared.recording.load(Ordering::Relaxed),
                        pattern: shared.pattern.load(Ordering::Relaxed),
                        channel: shared.selected_channel.load(Ordering::Relaxed),
                    },
                )
            } else {
                None
            };
            if let Some(cmd) = transport_cmd {
                match &cmd {
                    AudioCommand::SetPlaying { playing } => {
                        shared.playing.store(*playing, Ordering::Relaxed)
                    }
                    AudioCommand::SequencerToggle { enabled } => {
                        shared.seq_enabled.store(*enabled, Ordering::Relaxed)
                    }
                    AudioCommand::SetRecording { recording } => {
                        shared.recording.store(*recording, Ordering::Relaxed)
                    }
                    AudioCommand::SequencerSelectPattern { pattern } => {
                        shared.pattern.store(*pattern, Ordering::Relaxed);
                    }
                    AudioCommand::SequencerSelectChannel { channel } => {
                        shared.selected_channel.store(*channel, Ordering::Relaxed);
                    }
                    _ => {}
                }
                push(tx, cmd);
                return;
            }
            // Encoders, absolute: CC 21..28 on channel 16 (Plugin/Mixer/Sends).
            if (21..=28).contains(&cc) {
                let enc = (cc - 21) as usize;
                let mut abs = shared.encoder_abs.lock().unwrap_or_else(|e| e.into_inner());
                let prev = abs[enc];
                let now = value as i32;
                abs[enc] = now;
                drop(abs);
                if prev >= 0 {
                    push_encoder(tx, shared, mode, enc, absolute_delta(prev, now));
                }
                return;
            }
            // Encoders, relative: CC 85..92 on channel 16 (Transport enc mode).
            if (85..=92).contains(&cc) {
                let enc = (cc - 85) as usize;
                let cur = shared
                    .encoder_values
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())[enc];
                if let Some((param, real, norm)) = translate_encoder(mode, enc, value, cur) {
                    shared
                        .encoder_values
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())[enc] = norm;
                    push(tx, AudioCommand::SetParam { param, value: real });
                }
                return;
            }
            let _ = channel;
        }
        _ => {}
    }
}

pub struct Launchkey {
    shared: Arc<Shared>,
    _keys_conn: Option<midir::MidiInputConnection<()>>,
    _daw_conn: Option<midir::MidiInputConnection<()>>,
    out_conn: Option<midir::MidiOutputConnection>,
    connected: bool,
}

impl Launchkey {
    pub fn connect(tx: std::sync::mpsc::Sender<AudioCommand>) -> Result<Self, String> {
        let input =
            midir::MidiInput::new("midi-mk4-input").map_err(|e| format!("MidiInput: {e}"))?;
        let output =
            midir::MidiOutput::new("midi-mk4-output").map_err(|e| format!("MidiOutput: {e}"))?;
        let in_ports = input.ports();
        let out_ports = output.ports();
        let in_names: Vec<String> = in_ports
            .iter()
            .map(|p| input.port_name(p).unwrap_or_default())
            .collect();
        let out_names: Vec<String> = out_ports
            .iter()
            .map(|p| output.port_name(p).unwrap_or_default())
            .collect();
        let is_launch = |n: &str| n.to_ascii_lowercase().contains("launchkey mini");
        let is_daw = |n: &str| n.to_ascii_lowercase().contains("daw");
        let daw_in = in_ports
            .iter()
            .zip(&in_names)
            .find(|(_, n)| is_launch(n) && is_daw(n))
            .map(|(p, _)| p.clone());
        let daw_out = out_ports
            .iter()
            .zip(&out_names)
            .find(|(_, n)| is_launch(n) && is_daw(n))
            .map(|(p, _)| p.clone());
        let keys_port = in_ports
            .iter()
            .zip(&in_names)
            .find(|(_, n)| is_launch(n) && !is_daw(n))
            .map(|(p, _)| p.clone())
            .or_else(|| daw_in.clone());
        let (Some(daw_in), Some(daw_out)) = (daw_in, daw_out) else {
            return Err(format!(
                "Launchkey Mini MK4 DAW port not found. Inputs: {:?} Outputs: {:?}",
                in_names, out_names
            ));
        };
        let shared = Arc::new(Shared::new());

        // Keys port callback
        let mut keys_conn = None;
        if let Some(p) = &keys_port {
            let tx2 = tx.clone();
            let sh = shared.clone();
            let is_daw_port = &daw_in == p;
            let conn = input
                .connect(
                    p,
                    "midi-mk4-keys",
                    move |_, msg: &[u8], _| {
                        if is_daw_port {
                            handle_daw(&tx2, &sh, msg);
                        } else {
                            handle_keys(&tx2, &sh, msg);
                        }
                    },
                    (),
                )
                .map_err(|e| format!("connect keys: {e}"))?;
            keys_conn = Some(conn);
        }
        let mut daw_conn = None;
        if Some(&daw_in) != keys_port.as_ref() {
            {
                // midir 0.10 `connect` consumes MidiInput; fresh instance per connection.
                let input2 = midir::MidiInput::new("midi-mk4-daw-input")
                    .map_err(|e| format!("MidiInput DAW: {e}"))?;
                let tx2 = tx.clone();
                let sh = shared.clone();
                let p = &daw_in;
                daw_conn = Some(
                    input2
                        .connect(
                            p,
                            "midi-mk4-daw",
                            move |_, msg: &[u8], _| handle_daw(&tx2, &sh, msg),
                            (),
                        )
                        .map_err(|e| format!("connect DAW in: {e}"))?,
                );
            }
        }
        let mut out_conn = output
            .connect(&daw_out, "midi-mk4-daw-out")
            .map_err(|e| format!("connect DAW out: {e}"))?;
        if midi_debug() {
            eprintln!(
                "[midi] connected launchkey={:?} daw_in={:?} daw_out={:?} keys={:?}",
                is_launch("x"),
                daw_in_name(&in_names),
                daw_out_name(&out_names),
                keys_port_name(&in_names)
            );
        }
        reset_handshake(&shared);
        let _ = out_conn.send(&ENTER_DAW);
        let _ = out_conn.send(&[0x9F, 0x0B, 0x7F]); // enable feature controls
        let _ = out_conn.send(&[0xB6, CC_DAW_DRUM_RACK, 0]); // pads = DAW layout (notes 60h..77h)
        let _ = out_conn.send(&[0xB6, CC_ENC_RELATIVE, 0]); // encoders absolute CC21..28 ch16
        let _ = out_conn.send(&[0xB6, CC_TOUCH_EVENTS, 0]);
        let _ = out_conn.send(&[0xB6, CC_PAD_LAYOUT, PAD_LAYOUT_DAW]);
        let _ = out_conn.send(&[0xB7, CC_PAD_LAYOUT, 0]); // queries on ch8; replies arrive ch7
        let _ = out_conn.send(&[0xB7, CC_ENC_LAYOUT, 0]);
        shared.pad_layout.store(PAD_LAYOUT_DAW, Ordering::Relaxed);
        Ok(Self {
            shared,
            _keys_conn: keys_conn,
            _daw_conn: daw_conn,
            out_conn: Some(out_conn),
            connected: true,
        })
    }

    pub fn is_connected(&self) -> bool {
        self.connected && self.out_conn.is_some()
    }
    /// (Re)send the DAW-mode handshake; harmless if already in DAW mode.
    pub fn ensure_daw_mode(&mut self) {
        reset_handshake(&self.shared);
        if let Some(out) = self.out_conn.as_mut() {
            let _ = out.send(&ENTER_DAW);
        }
    }
    pub fn set_mode(&mut self, mode: PadMode) {
        self.shared.mode.store(mode.to_u8(), Ordering::Relaxed);
        self.ensure_daw_mode();
        if let Some(out) = self.out_conn.as_mut() {
            let _ = out.send(&[0xB6, CC_PAD_LAYOUT, PAD_LAYOUT_DAW]);
            self.shared
                .pad_layout
                .store(PAD_LAYOUT_DAW, Ordering::Relaxed);
        }
    }
    /// Host telemetry sync: keeps Shift+Play toggle, Track </> and Loop
    /// button state identical to the engine's real state.
    pub fn set_playing_state(&self, v: bool) {
        self.shared.playing.store(v, Ordering::Relaxed);
    }
    pub fn set_pattern_state(&self, v: usize) {
        self.shared.pattern.store(v.min(7), Ordering::Relaxed);
    }
    pub fn set_seq_enabled(&self, v: bool) {
        self.shared.seq_enabled.store(v, Ordering::Relaxed);
    }
    pub fn set_recording_state(&self, v: bool) {
        self.shared.recording.store(v, Ordering::Relaxed);
    }
    pub fn recording(&self) -> bool {
        self.shared.recording.load(Ordering::Relaxed)
    }
    pub fn pad_layout(&self) -> u8 {
        self.shared.pad_layout.load(Ordering::Relaxed)
    }
    pub fn mode(&self) -> PadMode {
        PadMode::from_u8(self.shared.mode.load(Ordering::Relaxed))
    }
    pub fn set_shift(&mut self, v: bool) {
        self.shared.shift.store(v, Ordering::Relaxed);
    }
    pub fn shift(&self) -> bool {
        self.shared.shift.load(Ordering::Relaxed)
    }
    pub fn selected_channel(&self) -> usize {
        self.shared.selected_channel.load(Ordering::Relaxed)
    }
    pub fn set_selected_channel(&mut self, ch: usize) {
        self.shared.selected_channel.store(ch, Ordering::Relaxed);
    }
    pub fn set_selected_pad(&mut self, pad: usize) {
        self.shared
            .selected_pad
            .store(pad.min(15), Ordering::Relaxed);
    }
    pub fn sync_step_mirror(&self, step: usize, active: bool) {
        sync_step_mirror(step, active);
    }

    pub fn set_pad_leds(&mut self, leds: [PadLed; 16]) -> Result<(), String> {
        let out = self.out_conn.as_mut().ok_or("not connected")?;
        for (i, led) in leds.iter().enumerate() {
            out.send(&led_message(i, *led))
                .map_err(|e| format!("send LED: {e}"))?;
        }
        Ok(())
    }
    pub fn set_oled(&mut self, lines: &[&str]) -> Result<(), String> {
        let out = self.out_conn.as_mut().ok_or("not connected")?;
        for m in oled_messages(lines) {
            out.send(&m).map_err(|e| format!("send OLED: {e}"))?;
        }
        Ok(())
    }
    pub fn all_pads_off(&mut self) {
        if let Some(out) = self.out_conn.as_mut() {
            for i in 0..16 {
                let _ = out.send(&led_message(i, PadLed::off()));
            }
        }
    }
    /// MIDI clock tick (0xF8) on DAW out, for LED flash sync if host wants hardware clock.
    pub fn send_clock(&mut self) -> Result<(), String> {
        let out = self.out_conn.as_mut().ok_or("not connected")?;
        out.send(&[0xF8]).map_err(|e| format!("send clock: {e}"))
    }
    pub fn shutdown(mut self) {
        if self.connected {
            if let Some(out) = self.out_conn.as_mut() {
                let _ = out.send(&EXIT_DAW);
            }
            self.connected = false;
        }
    }
}

impl Drop for Launchkey {
    fn drop(&mut self) {
        if self.connected {
            if let Some(out) = self.out_conn.as_mut() {
                let _ = out.send(&EXIT_DAW);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pad_notes() {
        assert_eq!(pad_note(0), 0x60);
        assert_eq!(pad_note(7), 0x67);
        assert_eq!(pad_note(8), 0x70);
        assert_eq!(pad_note(15), 0x77);
        assert_eq!(pad_note(99), 0x77);
    }
    #[test]
    fn led_bytes() {
        assert_eq!(led_message(0, PadLed::solid(PALETTE_RED)), [0x90, 0x60, 5]);
        assert_eq!(led_message(8, PadLed::flash(37)), [0x91, 0x70, 37]);
        assert_eq!(led_message(15, PadLed::pulse(57)), [0x92, 0x77, 57]);
        assert_eq!(led_message(0, PadLed::off()), [0x90, 0x60, 0]);
        assert_eq!(PadLed::solid(200).palette, 127);
    }
    #[test]
    fn encoder_decode() {
        assert_eq!(decode_encoder_delta(0), 0);
        assert_eq!(decode_encoder_delta(1), 1);
        assert_eq!(decode_encoder_delta(63), 63);
        assert_eq!(decode_encoder_delta(64), -64);
        assert_eq!(decode_encoder_delta(127), -1);
        assert_eq!(decode_encoder_delta(65), -63);
    }
    #[test]
    fn oled_framing() {
        let m = build_oled_sysex(&["Hi", "012345678901234567890123456789"]);
        assert_eq!(&m[..7], &[0xF0, 0x00, 0x20, 0x29, 0x02, 0x13, 0x01]);
        assert_eq!(*m.last().unwrap(), 0xF7);
        // "Hi" + 22 spaces, then 24 chars truncated
        assert_eq!(&m[7..9], b"Hi");
        assert_eq!(m[9], b' ');
        assert_eq!(m.len(), 7 + 48 + 1);
        assert_eq!(&m[31..55], b"012345678901234567890123");
        assert_eq!(build_oled_sysex(&[]).len(), 8);
    }
    #[test]
    fn color_nearest() {
        assert_eq!(color_index(0, 0, 0), PALETTE_BLACK);
        assert_eq!(color_index(255, 0, 0), PALETTE_RED);
        assert_eq!(color_index(0, 255, 0), PALETTE_GREEN);
        assert_eq!(color_index(0, 0, 255), PALETTE_BLUE);
        assert_eq!(color_index(255, 255, 255), PALETTE_WHITE);
    }
    #[test]
    fn translate_sampler_looper() {
        assert!(matches!(
            translate_pad(PadMode::Sampler, 3, 100, 0),
            Some(AudioCommand::TriggerPad {
                pad: 3,
                velocity: 100
            })
        ));
        assert!(translate_pad(PadMode::Sampler, 3, 0, 0).is_none());
        assert!(matches!(
            translate_pad_release(PadMode::Sampler, 3),
            Some(AudioCommand::ReleasePad { pad: 3 })
        ));
        assert!(matches!(
            translate_pad(PadMode::Looper, 2, 127, 0),
            Some(AudioCommand::Looper {
                track: 2,
                action: LooperAction::ArmRecord
            })
        ));
        assert!(matches!(
            translate_pad(PadMode::Looper, 10, 127, 0),
            Some(AudioCommand::Looper {
                track: 2,
                action: LooperAction::Mute
            })
        ));
        assert!(translate_pad(PadMode::Looper, 2, 0, 0).is_none());
        assert!(translate_pad_release(PadMode::Looper, 2).is_none());
    }
    #[test]
    fn translate_shift() {
        assert!(matches!(
            translate_pad_shifted(PadMode::Sampler, 5, 90, 0, true),
            Some(AudioCommand::ArmResample { pad: 5, bars: 4.0 })
        ));
        assert!(matches!(
            translate_pad_shifted(PadMode::Looper, 9, 90, 0, true),
            Some(AudioCommand::Looper {
                track: 1,
                action: LooperAction::Clear
            })
        ));
    }
    #[test]
    fn translate_sequencer_toggle() {
        sync_step_mirror(4, false);
        let a = translate_pad(PadMode::Sequencer, 4, 100, 2).unwrap();
        assert!(matches!(
            a,
            AudioCommand::SequencerStep {
                channel: 2,
                step: 4,
                active: true,
                ..
            }
        ));
        let b = translate_pad(PadMode::Sequencer, 4, 100, 2).unwrap();
        assert!(matches!(
            b,
            AudioCommand::SequencerStep {
                channel: 2,
                step: 4,
                active: false,
                ..
            }
        ));
        sync_step_mirror(4, true);
        let c = translate_pad(PadMode::Sequencer, 4, 100, 2).unwrap();
        assert!(matches!(
            c,
            AudioCommand::SequencerStep { active: false, .. }
        ));
    }
    #[test]
    fn encoder_translate_clamp() {
        // (param, real value, new norm); MasterGain/SampleStart ranges are 0..1
        assert_eq!(
            translate_encoder(PadMode::Looper, 0, 5, 0.5),
            Some((ParamId::MasterGain, 0.55, 0.55))
        );
        assert_eq!(
            translate_encoder(PadMode::Looper, 0, 127, 0.5).unwrap().1,
            0.49
        );
        assert_eq!(
            translate_encoder(PadMode::Sampler, 0, 63, 0.99).unwrap(),
            (ParamId::SampleStart, 1.0, 1.0)
        );
        assert_eq!(
            translate_encoder(PadMode::Sequencer, 7, 64, 0.1).unwrap().1,
            0.0
        );
        assert!(translate_encoder(PadMode::Looper, 8, 1, 0.5).is_none());
        // SamplePitch range -12..12: norm 0.55 -> ~1.2
        assert!((translate_encoder(PadMode::Sampler, 2, 5, 0.5).unwrap().1 - 1.2).abs() < 1e-5);
        // AmpDecay range 0..2: norm 0.55 -> ~1.1
        assert!((translate_encoder(PadMode::Sequencer, 3, 5, 0.5).unwrap().1 - 1.1).abs() < 1e-5);
    }
    #[test]
    fn pad_fallback_and_transport() {
        assert_eq!(pad_index_from_note(36), Some(8));
        assert_eq!(pad_index_from_note(51), Some(7));
        assert_eq!(pad_index_from_note(44), Some(0));
        // Spec CCs (ch1): Play 115, Stop 116, Record 117, Loop 118.
        let tr = |cc, val, shift, mode, pad, playing, seq, pat, chn| {
            translate_transport(
                cc,
                val,
                shift,
                mode,
                TransportState {
                    selected_pad: pad,
                    playing,
                    seq_enabled: seq,
                    recording: false,
                    pattern: pat,
                    channel: chn,
                },
            )
        };
        // Play toggles (Mini has no Stop button): stopped->play, playing->stop.
        assert!(matches!(
            tr(115, 127, false, PadMode::Sampler, 0, false, true, 0, 0),
            Some(AudioCommand::SetPlaying { playing: true })
        ));
        assert!(matches!(
            tr(115, 127, false, PadMode::Sampler, 0, true, true, 0, 0),
            Some(AudioCommand::SetPlaying { playing: false })
        ));
        assert!(matches!(
            tr(116, 127, false, PadMode::Sampler, 0, true, true, 0, 0),
            Some(AudioCommand::SetPlaying { playing: false })
        ));
        // Shift+Play = pause/continue toggle (also Mini's Stop).
        assert!(matches!(
            tr(115, 127, true, PadMode::Sampler, 0, true, true, 0, 0),
            Some(AudioCommand::SetPlaying { playing: false })
        ));
        assert!(matches!(
            tr(115, 127, true, PadMode::Sampler, 0, false, true, 0, 0),
            Some(AudioCommand::SetPlaying { playing: true })
        ));
        // Release events never act.
        assert!(tr(115, 0, false, PadMode::Sampler, 0, false, true, 0, 0).is_none());
        assert!(tr(117, 0, false, PadMode::Sampler, 3, false, true, 0, 0).is_none());
        // Record: looper track 0 arm in Looper mode; resample elsewhere.
        assert!(matches!(
            tr(117, 127, false, PadMode::Looper, 0, false, true, 0, 0),
            Some(AudioCommand::Looper {
                track: 0,
                action: LooperAction::ArmRecord
            })
        ));
        assert!(matches!(
            tr(117, 127, false, PadMode::Sampler, 3, false, true, 0, 0),
            Some(AudioCommand::ArmResample { pad: 3, .. })
        ));
        // Loop toggles sequencer enable.
        assert!(matches!(
            tr(118, 127, false, PadMode::Sequencer, 0, false, true, 0, 0),
            Some(AudioCommand::SequencerToggle { enabled: false })
        ));
        // Track buttons switch patterns (wrap 0..8); pad bank switches channel.
        assert!(matches!(
            tr(102, 127, false, PadMode::Sampler, 0, false, true, 0, 0),
            Some(AudioCommand::SequencerSelectPattern { pattern: 1 })
        ));
        assert!(matches!(
            tr(103, 127, false, PadMode::Sampler, 0, false, true, 0, 0),
            Some(AudioCommand::SequencerSelectPattern { pattern: 7 })
        ));
        assert!(matches!(
            tr(109, 127, false, PadMode::Sampler, 0, false, true, 2, 0),
            Some(AudioCommand::SequencerSelectPattern { pattern: 1 })
        ));
        assert!(matches!(
            tr(107, 127, false, PadMode::Sampler, 0, false, true, 0, 3),
            Some(AudioCommand::SequencerSelectChannel { channel: 4 })
        ));
        assert!(matches!(
            tr(106, 127, false, PadMode::Sampler, 0, false, true, 0, 0),
            Some(AudioCommand::SequencerSelectChannel { channel: 15 })
        ));
        assert!(tr(21, 127, false, PadMode::Sampler, 0, false, true, 0, 0).is_none());
        assert_eq!(absolute_delta(120, 3), 11);
        assert_eq!(absolute_delta(3, 120), -11);
        // Spec button constants.
        assert_eq!(
            (CC_PLAY, CC_STOP, CC_RECORD, CC_LOOP),
            (0x73, 0x74, 0x75, 0x76)
        );
        assert_eq!((CC_SHIFT, CC_SHIFT_ALT), (0x3F, 0x48));
    }
    #[test]
    fn clock_and_daw_consts() {
        assert_eq!(clock_messages_per_bar(), 24);
        assert_eq!(ENTER_DAW, [0x9F, 0x0C, 0x7F]);
        assert_eq!(EXIT_DAW, [0x9F, 0x0C, 0x00]);
    }
    #[test]
    fn pad_index_roundtrip() {
        for i in 0..16 {
            assert_eq!(pad_index_from_note(pad_note(i)), Some(i));
        }
        assert_eq!(pad_index_from_note(0x3C), None);
    }

    #[test]
    fn daw_shift_reports_only_on_feature_channel() {
        let shared = Shared::new();
        let (tx, rx) = std::sync::mpsc::channel();
        // Wrong channel must not toggle shift.
        handle_daw(&tx, &shared, &[0xB0, CC_SHIFT, 127]);
        assert!(!shared.shift.load(Ordering::Relaxed));
        // Feature reports arrive on channel 7 (status B6h).
        handle_daw(&tx, &shared, &[0xB6, CC_SHIFT, 127]);
        assert!(shared.shift.load(Ordering::Relaxed));
        handle_daw(&tx, &shared, &[0xB6, CC_SHIFT_ALT, 0]);
        assert!(!shared.shift.load(Ordering::Relaxed));
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn daw_pad_press_selects_and_triggers_after_handshake() {
        let shared = Shared::new();
        *shared.born.lock().unwrap_or_else(|e| e.into_inner()) =
            std::time::Instant::now() - std::time::Duration::from_secs(4);
        shared
            .mode
            .store(PadMode::Sampler.to_u8(), Ordering::Relaxed);
        let (tx, rx) = std::sync::mpsc::channel();
        handle_daw(&tx, &shared, &[0x90, 0x65, 100]); // pad 5
        let cmds: Vec<AudioCommand> = rx.try_iter().collect();
        assert!(matches!(cmds[0], AudioCommand::SelectPad { pad: 5 }));
        assert!(matches!(
            cmds[1],
            AudioCommand::TriggerPad {
                pad: 5,
                velocity: 100
            }
        ));
        handle_daw(&tx, &shared, &[0x80, 0x65, 0]);
        let cmds: Vec<AudioCommand> = rx.try_iter().collect();
        assert!(matches!(cmds[0], AudioCommand::ReleasePad { pad: 5 }));
    }

    #[test]
    fn sequencer_record_button_toggles_live_recording() {
        let tr = |rec, mode| {
            translate_transport(
                CC_RECORD,
                127,
                false,
                mode,
                TransportState {
                    selected_pad: 0,
                    playing: true,
                    seq_enabled: true,
                    recording: rec,
                    pattern: 0,
                    channel: 0,
                },
            )
        };
        assert!(matches!(
            tr(false, PadMode::Sequencer),
            Some(AudioCommand::SetRecording { recording: true })
        ));
        assert!(matches!(
            tr(true, PadMode::Sequencer),
            Some(AudioCommand::SetRecording { recording: false })
        ));
        // Sampler keeps existing resample semantics.
        assert!(matches!(
            tr(false, PadMode::Sampler),
            Some(AudioCommand::ArmResample { .. })
        ));
    }

    #[test]
    fn new_param_ranges_cover_extended_controls() {
        assert_eq!(param_range(ParamId::SampleFineCents), (-100.0, 100.0));
        assert_eq!(param_range(ParamId::UnisonVoices), (1.0, 7.0));
        assert_eq!(param_range(ParamId::FmRatio), (0.25, 8.0));
        assert_eq!(param_range(ParamId::SampleLoopStart), (0.0, 1.0));
    }

    #[test]
    fn daw_non_pad_note_falls_through_to_synth() {
        let shared = Shared::new();
        *shared.born.lock().unwrap_or_else(|e| e.into_inner()) =
            std::time::Instant::now() - std::time::Duration::from_secs(4);
        let (tx, rx) = std::sync::mpsc::channel();
        handle_daw(&tx, &shared, &[0x90, 0x3C, 100]);
        let cmds: Vec<AudioCommand> = rx.try_iter().collect();
        assert!(matches!(
            cmds[0],
            AudioCommand::NoteOn {
                channel: 0,
                note: 60,
                velocity: 100
            }
        ));
    }
}
