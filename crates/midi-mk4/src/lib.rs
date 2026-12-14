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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadMode {
    Looper,
    Sampler,
    Sequencer,
}
impl Default for PadMode {
    fn default() -> Self { Self::Looper }
}
impl PadMode {
    fn from_u8(v: u8) -> Self {
        match v { 1 => Self::Sampler, 2 => Self::Sequencer, _ => Self::Looper }
    }
    fn to_u8(self) -> u8 { match self { Self::Looper => 0, Self::Sampler => 1, Self::Sequencer => 2 } }
}

/// Pad LED: `channel` 1 solid, 2 flash, 3 pulse. `palette` 0..127 color index (velocity value).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PadLed { pub palette: u8, pub channel: u8 }
impl PadLed {
    pub fn off() -> Self { Self { palette: 0, channel: 1 } }
    pub fn solid(p: u8) -> Self { Self { palette: p.min(127), channel: 1 } }
    pub fn flash(p: u8) -> Self { Self { palette: p.min(127), channel: 2 } }
    pub fn pulse(p: u8) -> Self { Self { palette: p.min(127), channel: 3 } }
}
impl Default for PadLed { fn default() -> Self { Self::off() } }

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
    (0, 0, 0, 0), (1, 255, 255, 255), (2, 128, 128, 128), (3, 64, 64, 64),
    (4, 92, 0, 0), (5, 255, 0, 0), (6, 255, 80, 80),
    (12, 92, 32, 0), (13, 255, 128, 0), (14, 255, 180, 80),
    (16, 92, 64, 0), (17, 255, 176, 0), (18, 255, 210, 90),
    (20, 92, 92, 0), (21, 255, 255, 0), (22, 255, 255, 110),
    (28, 32, 92, 0), (29, 128, 255, 0), (30, 190, 255, 90),
    (36, 0, 92, 0), (37, 0, 255, 0), (38, 90, 255, 90),
    (44, 0, 92, 92), (45, 0, 255, 191), (46, 90, 255, 220),
    (48, 0, 64, 92), (49, 0, 191, 255), (50, 90, 220, 255),
    (56, 0, 0, 92), (57, 0, 0, 255), (58, 90, 90, 255),
    (68, 64, 0, 92), (69, 128, 0, 255), (72, 92, 0, 92), (73, 255, 0, 255), (81, 255, 90, 140),
];

/// Nearest palette index to RGB (squared Euclidean over `PALETTE_TABLE`).
pub fn color_index(r: u8, g: u8, b: u8) -> u8 {
    let mut best = PALETTE_TABLE[0];
    let mut best_d = u32::MAX;
    for &(idx, pr, pg, pb) in &PALETTE_TABLE {
        let d = (r as i32 - pr as i32).pow(2) as u32 + (g as i32 - pg as i32).pow(2) as u32 + (b as i32 - pb as i32).pow(2) as u32;
        if d < best_d { best_d = d; best = (idx, pr, pg, pb); }
    }
    best.0
}

/// Pad index 0..7 -> 0x60..0x67, 8..15 -> 0x70..0x77. Out-of-range clamped to 15.
pub fn pad_note(index: usize) -> u8 {
    let i = index.min(15);
    if i < 8 { 0x60 + i as u8 } else { 0x70 + (i - 8) as u8 }
}
fn pad_index_from_note(note: u8) -> Option<usize> {
    match note {
        0x60..=0x67 => Some((note - 0x60) as usize),
        0x70..=0x77 => Some(8 + (note - 0x70) as usize),
        _ => None,
    }
}

/// Note-On on channel 1/2/3 (solid/flash/pulse), velocity = palette index.
pub fn led_message(index: usize, led: PadLed) -> [u8; 3] {
    let ch = led.channel.clamp(1, 3);
    [0x90 | (ch - 1), pad_note(index), led.palette.min(127)]
}

/// Relative encoder decode: 0..63 clockwise (+v), 64..127 counterclockwise (v-128). Pivot 64.
pub fn decode_encoder_delta(value: u8) -> i32 {
    let v = (value & 0x7F) as i32;
    if v < 64 { v } else { v - 128 }
}

/// Assumption: MK4 OLED SysEx is `F0 00 20 29 02 13 01 <text> F7`, text = up to 4 lines, each ASCII truncated/padded to 24 chars and concatenated with no line-address byte.
pub fn build_oled_sysex(lines: &[&str]) -> Vec<u8> {
    let mut out = vec![0xF0, 0x00, 0x20, 0x29, 0x02, 0x13, 0x01];
    for line in lines.iter().take(4) {
        let mut n = 0usize;
        for b in line.bytes() {
            if n >= 24 { break; }
            out.push(if b.is_ascii() { b } else { b'?' });
            n += 1;
        }
        while n < 24 { out.push(b' '); n += 1; }
    }
    out.push(0xF7);
    out
}

pub fn clock_messages_per_bar() -> u32 { 24 }

// --- Sequencer step mirror (selected channel, 64 steps). Driver cannot know engine state, so it toggles mirror. ---
thread_local! {
    static STEP_MIRROR: RefCell<[bool; 64]> = RefCell::new([false; 64]);
}
pub fn sync_step_mirror(step: usize, active: bool) {
    STEP_MIRROR.with(|m| { let mut m = m.borrow_mut(); if step < 64 { m[step] = active; } });
}
pub fn step_mirror(step: usize) -> bool {
    if step >= 64 { return false; }
    STEP_MIRROR.with(|m| m.borrow()[step])
}
fn toggle_step(step: usize) -> bool {
    STEP_MIRROR.with(|m| { let mut m = m.borrow_mut(); if step < 64 { m[step] = !m[step]; m[step] } else { true } })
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
pub fn translate_pad(mode: PadMode, pad: usize, velocity: u8, selected_channel: usize) -> Option<AudioCommand> {
    translate_pad_shifted(mode, pad, velocity, selected_channel, false)
}

pub fn translate_pad_shifted(mode: PadMode, pad: usize, velocity: u8, selected_channel: usize, shift: bool) -> Option<AudioCommand> {
    if pad >= 16 || velocity == 0 { return None; }
    if shift {
        match mode {
            PadMode::Sampler => return Some(AudioCommand::ArmResample { pad, bars: 4.0 }),
            PadMode::Looper if pad >= 8 => return Some(AudioCommand::Looper { track: pad - 8, action: LooperAction::Clear }),
            _ => {}
        }
    }
    match mode {
        PadMode::Looper => {
            if pad < 8 { Some(AudioCommand::Looper { track: pad, action: LooperAction::ArmRecord }) }
            else { Some(AudioCommand::Looper { track: pad - 8, action: LooperAction::Mute }) }
        }
        PadMode::Sampler => Some(AudioCommand::TriggerPad { pad, velocity }),
        PadMode::Sequencer => {
            let active = toggle_step(pad);
            Some(AudioCommand::SequencerStep { channel: selected_channel, step: pad, active, velocity, note: 60, probability: 1.0 })
        }
    }
}

const ENCODER_TABLES: [[ParamId; 8]; 3] = [
    // Looper
    [ParamId::MasterGain, ParamId::FilterCutoff, ParamId::FilterResonance, ParamId::ChorusMix,
     ParamId::DelayMix, ParamId::ReverbMix, ParamId::Swing, ParamId::SynthLevel],
    // Sampler
    [ParamId::SampleStart, ParamId::SampleEnd, ParamId::SamplePitch, ParamId::FilterCutoff,
     ParamId::SampleAttack, ParamId::SampleRelease, ParamId::SamplePan, ParamId::SampleGain],
    // Sequencer
    [ParamId::FilterCutoff, ParamId::FilterResonance, ParamId::ModEnvAmount, ParamId::AmpDecay,
     ParamId::FilterDrive, ParamId::DelayMix, ParamId::ReverbMix, ParamId::Swing],
];

/// Relative encoder -> (param, new clamped 0..1 value). Step 0.01 per tick.
pub fn translate_encoder(mode: PadMode, encoder: usize, value: u8, current: f32) -> Option<(ParamId, f32)> {
    if encoder >= 8 { return None; }
    let param = ENCODER_TABLES[mode.to_u8() as usize][encoder];
    let new = (current + decode_encoder_delta(value) as f32 * 0.01).clamp(0.0, 1.0);
    Some((param, new))
}

pub fn scan_ports() -> Vec<String> {
    match midir::MidiInput::new("midi-mk4-scan") {
        Ok(input) => input.ports().iter().filter_map(|p| input.port_name(p).ok()).collect(),
        Err(_) => Vec::new(),
    }
}

struct Shared {
    mode: AtomicU8,
    shift: AtomicBool,
    selected_channel: AtomicUsize,
    encoder_values: Mutex<[f32; 8]>,
}
impl Shared {
    fn new() -> Self { Self { mode: AtomicU8::new(0), shift: AtomicBool::new(false), selected_channel: AtomicUsize::new(0), encoder_values: Mutex::new([0.5; 8]) } }
}

fn push(tx: &std::sync::mpsc::Sender<AudioCommand>, cmd: AudioCommand) { let _ = tx.send(cmd); }

fn handle_keys(tx: &std::sync::mpsc::Sender<AudioCommand>, msg: &[u8]) {
    if msg.len() < 3 { return; }
    match msg[0] & 0xF0 {
        0x90 if msg[2] > 0 => push(tx, AudioCommand::NoteOn { channel: msg[0] & 0x0F, note: msg[1], velocity: msg[2] }),
        0x80 | 0x90 => push(tx, AudioCommand::NoteOff { channel: msg[0] & 0x0F, note: msg[1] }),
        _ => {}
    }
}

fn handle_daw(tx: &std::sync::mpsc::Sender<AudioCommand>, shared: &Shared, msg: &[u8]) {
    if msg.len() < 3 { return; }
    let mode = PadMode::from_u8(shared.mode.load(Ordering::Relaxed));
    match msg[0] & 0xF0 {
        0x90 | 0x80 => {
            if let Some(pad) = pad_index_from_note(msg[1]) {
                let vel = if msg[0] & 0xF0 == 0x90 { msg[2] } else { 0 };
                let ch = shared.selected_channel.load(Ordering::Relaxed);
                if vel > 0 {
                    if let Some(cmd) = translate_pad_shifted(mode, pad, vel, ch, shared.shift.load(Ordering::Relaxed)) { push(tx, cmd); }
                } else if let Some(cmd) = translate_pad_release(mode, pad) { push(tx, cmd); }
            } else {
                handle_keys(tx, msg);
            }
        }
        0xB0 => {
            let cc = msg[1];
            // Encoders: CC 0x55..0x5C (85..92), relative decode only. Absolute 0x15..0x1C ignored/documented.
            if (0x55..=0x5C).contains(&cc) {
                let enc = (cc - 0x55) as usize;
                let mut vals = shared.encoder_values.lock().unwrap_or_else(|e| e.into_inner());
                if let Some((param, new)) = translate_encoder(mode, enc, msg[2], vals[enc]) {
                    vals[enc] = new;
                    drop(vals);
                    push(tx, AudioCommand::SetParam { param, value: new });
                }
            }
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
        let input = midir::MidiInput::new("midi-mk4-input").map_err(|e| format!("MidiInput: {e}"))?;
        let output = midir::MidiOutput::new("midi-mk4-output").map_err(|e| format!("MidiOutput: {e}"))?;
        let in_ports = input.ports();
        let out_ports = output.ports();
        let in_names: Vec<String> = in_ports.iter().map(|p| input.port_name(p).unwrap_or_default()).collect();
        let out_names: Vec<String> = out_ports.iter().map(|p| output.port_name(p).unwrap_or_default()).collect();
        let is_launch = |n: &str| n.to_ascii_lowercase().contains("launchkey mini");
        let is_daw = |n: &str| n.to_ascii_lowercase().contains("daw");
        let daw_in = in_ports.iter().zip(&in_names).find(|(_, n)| is_launch(n) && is_daw(n)).map(|(p, _)| p.clone());
        let daw_out = out_ports.iter().zip(&out_names).find(|(_, n)| is_launch(n) && is_daw(n)).map(|(p, _)| p.clone());
        let keys_port = in_ports.iter().zip(&in_names).find(|(_, n)| is_launch(n) && !is_daw(n)).map(|(p, _)| p.clone())
            .or_else(|| daw_in.clone());
        if daw_in.is_none() || daw_out.is_none() {
            return Err(format!("Launchkey Mini MK4 DAW port not found. Inputs: {:?} Outputs: {:?}", in_names, out_names));
        }
        let shared = Arc::new(Shared::new());

        // Keys port callback
        let mut keys_conn = None;
        if let Some(p) = &keys_port {
            let tx2 = tx.clone(); let sh = shared.clone();
            let is_daw_port = daw_in.as_ref() == Some(p);
            let conn = input.connect(p, "midi-mk4-keys", move |_, msg: &[u8], _| {
                if is_daw_port { handle_daw(&tx2, &sh, msg); } else { handle_keys(&tx2, msg); }
            }, ()).map_err(|e| format!("connect keys: {e}"))?;
            keys_conn = Some(conn);
        }
        let mut daw_conn = None;
        if daw_in.as_ref() != keys_port.as_ref() {
            if let Some(p) = &daw_in {
                // midir 0.10 `connect` consumes MidiInput; fresh instance per connection.
                let input2 = midir::MidiInput::new("midi-mk4-daw-input").map_err(|e| format!("MidiInput DAW: {e}"))?;
                let tx2 = tx.clone(); let sh = shared.clone();
                daw_conn = Some(input2.connect(p, "midi-mk4-daw", move |_, msg: &[u8], _| handle_daw(&tx2, &sh, msg), ())
                    .map_err(|e| format!("connect DAW in: {e}"))?);
            }
        }
        let mut out_conn = output.connect(&daw_out.unwrap(), "midi-mk4-daw-out").map_err(|e| format!("connect DAW out: {e}"))?;
        let _ = out_conn.send(&ENTER_DAW);
        Ok(Self { shared, _keys_conn: keys_conn, _daw_conn: daw_conn, out_conn: Some(out_conn), connected: true })
    }

    pub fn is_connected(&self) -> bool { self.connected && self.out_conn.is_some() }
    pub fn set_mode(&mut self, mode: PadMode) { self.shared.mode.store(mode.to_u8(), Ordering::Relaxed); }
    pub fn mode(&self) -> PadMode { PadMode::from_u8(self.shared.mode.load(Ordering::Relaxed)) }
    pub fn set_shift(&mut self, v: bool) { self.shared.shift.store(v, Ordering::Relaxed); }
    pub fn shift(&self) -> bool { self.shared.shift.load(Ordering::Relaxed) }
    pub fn selected_channel(&self) -> usize { self.shared.selected_channel.load(Ordering::Relaxed) }
    pub fn set_selected_channel(&mut self, ch: usize) { self.shared.selected_channel.store(ch, Ordering::Relaxed); }
    pub fn sync_step_mirror(&self, step: usize, active: bool) { sync_step_mirror(step, active); }

    pub fn set_pad_leds(&mut self, leds: [PadLed; 16]) -> Result<(), String> {
        let out = self.out_conn.as_mut().ok_or("not connected")?;
        for (i, led) in leds.iter().enumerate() { out.send(&led_message(i, *led)).map_err(|e| format!("send LED: {e}"))?; }
        Ok(())
    }
    pub fn set_oled(&mut self, lines: &[&str]) -> Result<(), String> {
        let out = self.out_conn.as_mut().ok_or("not connected")?;
        out.send(&build_oled_sysex(lines)).map_err(|e| format!("send OLED: {e}"))
    }
    pub fn all_pads_off(&mut self) {
        if let Some(out) = self.out_conn.as_mut() {
            for i in 0..16 { let _ = out.send(&led_message(i, PadLed::off())); }
        }
    }
    /// MIDI clock tick (0xF8) on DAW out, for LED flash sync if host wants hardware clock.
    pub fn send_clock(&mut self) -> Result<(), String> {
        let out = self.out_conn.as_mut().ok_or("not connected")?;
        out.send(&[0xF8]).map_err(|e| format!("send clock: {e}"))
    }
    pub fn shutdown(mut self) {
        if self.connected {
            if let Some(out) = self.out_conn.as_mut() { let _ = out.send(&EXIT_DAW); }
            self.connected = false;
        }
    }
}

impl Drop for Launchkey {
    fn drop(&mut self) {
        if self.connected {
            if let Some(out) = self.out_conn.as_mut() { let _ = out.send(&EXIT_DAW); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn pad_notes() {
        assert_eq!(pad_note(0), 0x60); assert_eq!(pad_note(7), 0x67);
        assert_eq!(pad_note(8), 0x70); assert_eq!(pad_note(15), 0x77); assert_eq!(pad_note(99), 0x77);
    }
    #[test] fn led_bytes() {
        assert_eq!(led_message(0, PadLed::solid(PALETTE_RED)), [0x90, 0x60, 5]);
        assert_eq!(led_message(8, PadLed::flash(37)), [0x91, 0x70, 37]);
        assert_eq!(led_message(15, PadLed::pulse(57)), [0x92, 0x77, 57]);
        assert_eq!(led_message(0, PadLed::off()), [0x90, 0x60, 0]);
        assert_eq!(PadLed::solid(200).palette, 127);
    }
    #[test] fn encoder_decode() {
        assert_eq!(decode_encoder_delta(0), 0); assert_eq!(decode_encoder_delta(1), 1);
        assert_eq!(decode_encoder_delta(63), 63); assert_eq!(decode_encoder_delta(64), -64);
        assert_eq!(decode_encoder_delta(127), -1); assert_eq!(decode_encoder_delta(65), -63);
    }
    #[test] fn oled_framing() {
        let m = build_oled_sysex(&["Hi", "012345678901234567890123456789"]);
        assert_eq!(&m[..7], &[0xF0, 0x00, 0x20, 0x29, 0x02, 0x13, 0x01]);
        assert_eq!(*m.last().unwrap(), 0xF7);
        // "Hi" + 22 spaces, then 24 chars truncated
        assert_eq!(&m[7..9], b"Hi"); assert_eq!(m[9], b' '); assert_eq!(m.len(), 7 + 48 + 1);
        assert_eq!(&m[31..55], b"012345678901234567890123");
        assert_eq!(build_oled_sysex(&[]).len(), 8);
    }
    #[test] fn color_nearest() {
        assert_eq!(color_index(0, 0, 0), PALETTE_BLACK);
        assert_eq!(color_index(255, 0, 0), PALETTE_RED);
        assert_eq!(color_index(0, 255, 0), PALETTE_GREEN);
        assert_eq!(color_index(0, 0, 255), PALETTE_BLUE);
        assert_eq!(color_index(255, 255, 255), PALETTE_WHITE);
    }
    #[test] fn translate_sampler_looper() {
        assert!(matches!(translate_pad(PadMode::Sampler, 3, 100, 0), Some(AudioCommand::TriggerPad { pad: 3, velocity: 100 })));
        assert!(translate_pad(PadMode::Sampler, 3, 0, 0).is_none());
        assert!(matches!(translate_pad_release(PadMode::Sampler, 3), Some(AudioCommand::ReleasePad { pad: 3 })));
        assert!(matches!(translate_pad(PadMode::Looper, 2, 127, 0), Some(AudioCommand::Looper { track: 2, action: LooperAction::ArmRecord })));
        assert!(matches!(translate_pad(PadMode::Looper, 10, 127, 0), Some(AudioCommand::Looper { track: 2, action: LooperAction::Mute })));
        assert!(translate_pad(PadMode::Looper, 2, 0, 0).is_none());
        assert!(translate_pad_release(PadMode::Looper, 2).is_none());
    }
    #[test] fn translate_shift() {
        assert!(matches!(translate_pad_shifted(PadMode::Sampler, 5, 90, 0, true), Some(AudioCommand::ArmResample { pad: 5, bars: 4.0 })));
        assert!(matches!(translate_pad_shifted(PadMode::Looper, 9, 90, 0, true), Some(AudioCommand::Looper { track: 1, action: LooperAction::Clear })));
    }
    #[test] fn translate_sequencer_toggle() {
        sync_step_mirror(4, false);
        let a = translate_pad(PadMode::Sequencer, 4, 100, 2).unwrap();
        assert!(matches!(a, AudioCommand::SequencerStep { channel: 2, step: 4, active: true, .. }));
        let b = translate_pad(PadMode::Sequencer, 4, 100, 2).unwrap();
        assert!(matches!(b, AudioCommand::SequencerStep { channel: 2, step: 4, active: false, .. }));
        sync_step_mirror(4, true);
        let c = translate_pad(PadMode::Sequencer, 4, 100, 2).unwrap();
        assert!(matches!(c, AudioCommand::SequencerStep { active: false, .. }));
    }
    #[test] fn encoder_translate_clamp() {
        assert_eq!(translate_encoder(PadMode::Looper, 0, 5, 0.5), Some((ParamId::MasterGain, 0.55)));
        assert_eq!(translate_encoder(PadMode::Looper, 0, 127, 0.5).unwrap().1, 0.49);
        assert_eq!(translate_encoder(PadMode::Sampler, 0, 63, 0.99).unwrap(), (ParamId::SampleStart, 1.0));
        assert_eq!(translate_encoder(PadMode::Sequencer, 7, 64, 0.1).unwrap().1, 0.0);
        assert!(translate_encoder(PadMode::Looper, 8, 1, 0.5).is_none());
    }
    #[test] fn clock_and_daw_consts() {
        assert_eq!(clock_messages_per_bar(), 24);
        assert_eq!(ENTER_DAW, [0x9F, 0x0C, 0x7F]); assert_eq!(EXIT_DAW, [0x9F, 0x0C, 0x00]);
    }
    #[test] fn pad_index_roundtrip() {
        for i in 0..16 { assert_eq!(pad_index_from_note(pad_note(i)), Some(i)); }
        assert_eq!(pad_index_from_note(0x3C), None);
    }
}
