//! Tauri commands. Wire format is the JSON union documented in src/lib/tauriBridge.ts.

use crate::audio_host::{AudioHostHandle, AudioSettings};
use crate::storage;
use protocol::{AudioCommand, ChannelSource, LooperAction, ParamId, Project};
use serde_json::{json, Value};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
use tauri::State;

pub struct AppState {
    pub host: Arc<AudioHostHandle>,
    pub midi: Mutex<Option<midi_mk4::Launchkey>>,
    pub midi_mode: Mutex<String>,
    pub sample_names: Mutex<Vec<String>>,
    pub settings: Mutex<AudioSettings>,
    pub telemetry_rx: Mutex<Option<rtrb::Consumer<protocol::TelemetryFrame>>>,
    pub last_oled: Mutex<String>,
    pub shutdown: std::sync::atomic::AtomicBool,
}

pub fn send(state: &AppState, cmd: AudioCommand) {
    state.host.send_cmd(cmd);
}

/// Recover from mutex poisoning instead of panicking in a Tauri command.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn parse_param(s: &str) -> Option<ParamId> {
    ParamId::all().iter().copied().find(|p| {
        format!("{:?}", p).eq_ignore_ascii_case(s) || {
            // frontend uses camelCase ids: osc1Wave, filterCutoff, ...
            let camel = {
                let mut out = String::new();
                let mut up = false;
                for c in s.chars() {
                    if c == '_' {
                        up = true;
                    } else if up {
                        out.push(c.to_ascii_uppercase());
                        up = false;
                    } else {
                        out.push(c);
                    }
                }
                out
            };
            format!("{:?}", p).eq_ignore_ascii_case(&camel)
        }
    })
}

fn field_f32(v: &Value, k: &str, default: f32) -> Result<f32, String> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(default),
        Some(x) => {
            let n = x.as_f64().ok_or_else(|| format!("{k}: expected number"))?;
            let f = n as f32;
            if f.is_finite() {
                Ok(f)
            } else {
                Err(format!("{k}: number out of range"))
            }
        }
    }
}

fn field_u64(v: &Value, k: &str, default: u64) -> Result<u64, String> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(default),
        Some(x) => x
            .as_u64()
            .ok_or_else(|| format!("{k}: expected non-negative integer")),
    }
}

fn field_bool(v: &Value, k: &str, default: bool) -> Result<bool, String> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(default),
        Some(x) => x.as_bool().ok_or_else(|| format!("{k}: expected boolean")),
    }
}

fn field_u8(v: &Value, k: &str, default: u8) -> Result<u8, String> {
    let n = field_u64(v, k, default as u64)?;
    u8::try_from(n).map_err(|_| format!("{k}: {n} does not fit in u8"))
}

fn field_midi(v: &Value, k: &str, default: u8) -> Result<u8, String> {
    let n = field_u8(v, k, default)?;
    if n > 127 {
        Err(format!("{k}: {n} out of MIDI range 0..=127"))
    } else {
        Ok(n)
    }
}

fn field_usize(v: &Value, k: &str, default: usize, max: usize) -> Result<usize, String> {
    let n = field_u64(v, k, default as u64)?;
    let u = usize::try_from(n).map_err(|_| format!("{k}: {n} does not fit in usize"))?;
    if u > max {
        Err(format!("{k}: {u} exceeds maximum {max}"))
    } else {
        Ok(u)
    }
}

fn parse_channel_source(v: &Value) -> Result<ChannelSource, String> {
    let src = v
        .get("source")
        .and_then(Value::as_str)
        .ok_or("source: expected string")?;
    let parse_pad = |s: &str| -> Result<ChannelSource, String> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("source: invalid pad index {s:?}"));
        }
        let n: u8 = s
            .parse()
            .map_err(|_| format!("source: invalid pad index {s:?}"))?;
        if n >= 16 {
            return Err(format!("source: pad {n} exceeds maximum 15"));
        }
        Ok(ChannelSource::SamplerPad(n))
    };
    if src == "synth" {
        return Ok(ChannelSource::Synth);
    }
    if let Some(rest) = src
        .strip_prefix("pad:")
        .or_else(|| src.strip_prefix("sampler:"))
        .or_else(|| src.strip_prefix("sampler_pad:"))
    {
        return parse_pad(rest);
    }
    if src == "sampler" || src == "sampler_pad" {
        let pad = field_usize(v, "sourcePad", 0, 15)?;
        return Ok(ChannelSource::SamplerPad(pad as u8));
    }
    Err(format!("source: unknown channel source {src:?}"))
}

pub fn json_to_command(v: &Value) -> Result<AudioCommand, String> {
    let ty = v["type"].as_str().ok_or("missing type")?;
    Ok(match ty {
        "noteOn" => AudioCommand::NoteOn {
            channel: field_usize(v, "channel", 0, 15)? as u8,
            note: field_midi(v, "note", 60)?,
            velocity: field_midi(v, "velocity", 100)?,
        },
        "noteOff" => AudioCommand::NoteOff {
            channel: field_usize(v, "channel", 0, 15)? as u8,
            note: field_midi(v, "note", 60)?,
        },
        "allNotesOff" => AudioCommand::AllNotesOff,
        "panic" => AudioCommand::Panic,
        "setParam" => {
            let p = v["param"].as_str().ok_or("param")?;
            AudioCommand::SetParam {
                param: parse_param(p).ok_or_else(|| format!("unknown param {p}"))?,
                value: field_f32(v, "value", 0.0)?,
            }
        }
        "setPlaying" => AudioCommand::SetPlaying {
            playing: field_bool(v, "playing", false)?,
        },
        "setTempo" => AudioCommand::SetTempo {
            bpm: field_f32(v, "bpm", 120.0)?,
        },
        "setSwing" => AudioCommand::SetSwing {
            value: field_f32(v, "value", 0.0)?,
        },
        "setMasterGain" => AudioCommand::SetMasterGain {
            value: field_f32(v, "value", 0.8)?,
        },
        "triggerPad" => AudioCommand::TriggerPad {
            pad: field_usize(v, "pad", 0, 15)?,
            velocity: field_midi(v, "velocity", 100)?,
        },
        "releasePad" => AudioCommand::ReleasePad {
            pad: field_usize(v, "pad", 0, 15)?,
        },
        "clearPad" => AudioCommand::ClearPad {
            pad: field_usize(v, "pad", 0, 15)?,
        },
        "selectPad" => AudioCommand::SelectPad {
            pad: field_usize(v, "pad", 0, 15)?,
        },
        "armResample" => AudioCommand::ArmResample {
            pad: field_usize(v, "pad", 0, 15)?,
            bars: field_f32(v, "bars", 4.0)?,
        },
        "looper" => {
            let action = v["action"].as_str().ok_or("action: expected string")?;
            let a = match action {
                "armRecord" | "arm" => LooperAction::ArmRecord,
                "play" => LooperAction::Play,
                "overdub" => LooperAction::Overdub,
                "mute" => LooperAction::Mute,
                "unmute" => LooperAction::Unmute,
                "clear" => LooperAction::Clear,
                "undo" => LooperAction::Undo,
                "stop" => LooperAction::Stop,
                other => return Err(format!("unknown looper action {other:?}")),
            };
            AudioCommand::Looper {
                track: field_usize(v, "track", 0, 7)?,
                action: a,
            }
        }
        "sequencerToggle" => AudioCommand::SequencerToggle {
            enabled: field_bool(v, "enabled", false)?,
        },
        "sequencerStep" => AudioCommand::SequencerStep {
            channel: field_usize(v, "channel", 0, 15)?,
            step: field_usize(v, "step", 0, 63)?,
            active: field_bool(v, "active", true)?,
            velocity: field_midi(v, "velocity", 100)?,
            note: field_midi(v, "note", 60)?,
            probability: field_f32(v, "probability", 1.0)?,
        },
        "setSequencerStep" => {
            let channel = field_usize(v, "channel", 0, 15)?;
            let step = field_usize(v, "step", 0, 63)?;
            let ms = field_f32(v, "microShift", field_f32(v, "micro_shift", 0.0)?)?;
            let ratchet_f = field_f32(v, "ratchet", 1.0)?;
            let gate = field_f32(v, "gate", 1.0)?;
            if !(0.05..=4.0).contains(&gate) {
                return Err(format!("gate: {gate} out of range 0.05..=4"));
            }
            AudioCommand::SetSequencerStep {
                channel,
                step,
                data: protocol::StepData {
                    active: field_bool(v, "active", true)?,
                    velocity: field_midi(v, "velocity", 100)?,
                    note: field_midi(v, "note", 60)?,
                    probability: field_f32(v, "probability", 1.0)?.clamp(0.0, 1.0),
                    micro_shift: ms.round().clamp(-128.0, 127.0) as i8,
                    ratchet: ratchet_f.round().clamp(1.0, 4.0) as u8,
                    gate: gate.clamp(0.1, 2.0),
                    accent: field_bool(v, "accent", false)?,
                },
            }
        }
        "sequencerChannelMute" => AudioCommand::SequencerSetChannelMute {
            channel: field_usize(v, "channel", 0, 15)?,
            muted: field_bool(v, "muted", false)?,
        },
        "sequencerChannelSolo" => AudioCommand::SequencerSetChannelSolo {
            channel: field_usize(v, "channel", 0, 15)?,
            solo: field_bool(v, "solo", false)?,
        },
        "setRecording" => AudioCommand::SetRecording {
            recording: field_bool(v, "recording", false)?,
        },
        "clearPattern" => AudioCommand::SequencerClearPattern {
            pattern: field_usize(v, "pattern", 0, 7)?,
        },
        "selectPattern" => AudioCommand::SequencerSelectPattern {
            pattern: field_usize(v, "pattern", 0, 7)?,
        },
        "selectChannel" => AudioCommand::SequencerSelectChannel {
            channel: field_usize(v, "channel", 0, 15)?,
        },
        "sequencerLength" => AudioCommand::SetSequencerLength {
            steps: field_usize(v, "steps", 16, 64)?.max(1),
        },
        "setChannelSource" => AudioCommand::SequencerSetChannelSource {
            channel: field_usize(v, "channel", 0, 15)?,
            source: parse_channel_source(v)?,
        },
        _ => return Err(format!("unknown command {ty}")),
    })
}

#[tauri::command]
pub fn send_command(state: State<'_, AppState>, cmd: Value) -> Result<(), String> {
    // loadSample / setMode / project / export handled below as dedicated commands;
    // tolerate them arriving here as no-ops for forward-compat.
    match cmd["type"].as_str() {
        Some("loadSample") => return Err("use load_sample command".into()),
        Some("setMode") => return Ok(()),
        _ => {}
    }
    send(&state, json_to_command(&cmd)?);
    if std::env::var_os("NOIZMAKER_CMD_LOG").is_some() {
        eprintln!("[cmd] {}", cmd);
    }
    Ok(())
}

#[tauri::command]
pub fn get_project(state: State<'_, AppState>) -> Result<Project, String> {
    let mut p = state.host.snapshot_project()?;
    p.sample_names = lock(&state.sample_names).clone();
    Ok(p)
}

#[tauri::command]
pub fn apply_project(state: State<'_, AppState>, project: Project) -> Result<(), String> {
    let names = project.sample_names.clone();
    state.host.apply_project(project);
    *lock(&state.sample_names) = names;
    Ok(())
}

fn require_path(path: &str) -> Result<&std::path::Path, String> {
    if path.trim().is_empty() {
        return Err("path must not be empty".into());
    }
    Ok(std::path::Path::new(path))
}

#[tauri::command]
pub fn save_project(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let dir = require_path(&path)?;
    let p = get_project(state.clone())?;
    let mut samples = Vec::new();
    for pad in 0..16 {
        if let Some(buf) = state.host.pad_buffer(pad)? {
            if buf.is_empty() {
                continue;
            }
            let name = p.sample_names.get(pad).cloned().unwrap_or_default();
            samples.push((pad, buf, name));
        }
    }
    let sr = state.host.sample_rate() as u32;
    storage::save_project(dir, &p, &samples, sr)
}

#[tauri::command]
pub fn open_project(state: State<'_, AppState>, path: String) -> Result<Project, String> {
    let dir = require_path(&path)?;
    let (mut project, base) = storage::load_project(dir)?;
    if project.sample_names.len() != 16 {
        project.sample_names.resize(16, String::new());
    }
    // Load every referenced sample before mutating engine/UI state so a
    // corrupt or missing WAV cannot leave a half-opened project.
    let sr = state.host.sample_rate();
    let mut loaded: [Option<(Arc<Vec<f32>>, String)>; 16] = std::array::from_fn(|_| None);
    for (pad, name) in project.sample_names.iter().enumerate() {
        if name.is_empty() {
            continue;
        }
        let path = base.join("samples").join(name);
        let data = storage::load_wav(&path, sr)
            .map_err(|e| format!("sample for pad {} ({name}): {e}", pad + 1))?;
        loaded[pad] = Some((data, name.clone()));
    }
    let names = project.sample_names.clone();
    state.host.apply_project(project.clone());
    *lock(&state.sample_names) = names;
    for (pad, entry) in loaded.into_iter().enumerate() {
        match entry {
            Some((data, name)) => send(
                &state,
                AudioCommand::LoadSample {
                    pad,
                    data,
                    name: Arc::from(name.as_str()),
                    choke_group: 0,
                },
            ),
            None => send(&state, AudioCommand::ClearPad { pad }),
        }
    }
    Ok(project)
}

#[tauri::command]
pub fn load_sample(state: State<'_, AppState>, pad: usize, path: String) -> Result<(), String> {
    if !state.host.is_running() {
        return Err("audio not running".into());
    }
    if pad >= 16 {
        return Err(format!("pad {pad} out of range 0..=15"));
    }
    let file = require_path(&path)?;
    let sr = state.host.sample_rate();
    let data = storage::load_wav(file, sr)?;
    let name = file
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    lock(&state.sample_names)[pad] = name.clone();
    send(
        &state,
        AudioCommand::LoadSample {
            pad,
            data,
            name: Arc::from(name.as_str()),
            choke_group: 0,
        },
    );
    Ok(())
}

#[tauri::command]
pub fn get_pad_peaks(
    state: State<'_, AppState>,
    pad: usize,
    points: usize,
) -> Result<Vec<f32>, String> {
    if pad >= 16 {
        return Err(format!("pad {pad} out of range 0..=15"));
    }
    match state.host.pad_buffer(pad)? {
        Some(b) => Ok(storage::peaks(&b, points.clamp(1, 4096))),
        None => Ok(vec![]),
    }
}

#[tauri::command]
pub fn export_loop(state: State<'_, AppState>, track: usize, path: String) -> Result<(), String> {
    let file = require_path(&path)?;
    let (data, sr) = state
        .host
        .looper_track_data(track)?
        .ok_or("invalid or empty track")?;
    storage::write_wav(file, &data, sr as u32)
}

#[tauri::command]
pub fn start_master_recording(state: State<'_, AppState>) -> Result<(), String> {
    state.host.recorder.start(state.host.sample_rate());
    Ok(())
}

#[tauri::command]
pub fn stop_master_recording(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let file = require_path(&path)?;
    let data = state.host.recorder.stop_take();
    let sr = state.host.sample_rate() as u32;
    storage::write_wav(file, &data, sr)
}

/// First call starts master recording; next call stops and writes the WAV.
#[tauri::command]
pub fn export_master(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let file = require_path(&path)?;
    if !state.host.recorder.is_recording() {
        state.host.recorder.start(state.host.sample_rate());
        return Ok(());
    }
    let data = state.host.recorder.stop_take();
    let sr = state.host.sample_rate() as u32;
    if data.is_empty() {
        return Err("nothing recorded yet — recording started, press Export again".into());
    }
    storage::write_wav(file, &data, sr)
}

#[tauri::command]
pub fn audio_settings(state: State<'_, AppState>) -> Value {
    let sr = state.host.sample_rate() as u32;
    let dev = state.host.device_name();
    json!({ "devices": crate::audio_host::list_output_devices(), "device": dev, "deviceId": dev, "deviceName": dev, "sampleRate": sr, "bufferSize": state.host.buffer_size(), "sampleRates": [44100, 48000, 96000], "bufferSizes": [128, 256, 512, 1024, 2048], "streamErrors": state.host.stream_errors() })
}

#[tauri::command]
pub fn set_audio_settings(
    state: State<'_, AppState>,
    sample_rate: u32,
    buffer_size: u32,
    device: Option<String>,
) -> Result<(), String> {
    if sample_rate == 0 || buffer_size == 0 {
        return Err("sample rate and buffer size must be greater than 0".into());
    }
    let settings = AudioSettings {
        device,
        sample_rate,
        buffer_size,
    };
    let (ptx, prx) = rtrb::RingBuffer::<protocol::TelemetryFrame>::new(256);
    state.host.start(settings.clone(), ptx)?;
    *lock(&state.settings) = settings;
    *lock(&state.telemetry_rx) = Some(prx);
    // New engine instance = empty pads: reload factory one-shots at new rate.
    {
        let mut names = lock(&state.sample_names);
        crate::builtin_pads::load_builtin_pads(&state.host, &mut names);
    }
    Ok(())
}

#[tauri::command]
pub fn hardware_status(state: State<'_, AppState>) -> Value {
    let connected = lock(&state.midi).is_some();
    let mode = lock(&state.midi_mode).clone();
    json!({ "connected": connected, "name": if connected { "Launchkey Mini 25 MK4" } else { "" }, "mode": mode, "ports": midi_mk4::scan_ports() })
}

fn pad_mode(mode: &str) -> Result<midi_mk4::PadMode, String> {
    match mode {
        "sampler" => Ok(midi_mk4::PadMode::Sampler),
        "sequencer" => Ok(midi_mk4::PadMode::Sequencer),
        "looper" => Ok(midi_mk4::PadMode::Looper),
        other => Err(format!("unknown mode {other:?}")),
    }
}

#[tauri::command]
pub fn connect_hardware(state: State<'_, AppState>) -> Result<Value, String> {
    // MIDI driver pushes into the same mpsc the host forwarder drains:
    let (midi_tx, midi_rx) = mpsc::channel::<AudioCommand>();
    let mut driver = midi_mk4::Launchkey::connect(midi_tx)?;
    // Only spawn the forwarder after connect succeeds; on failure the sender
    // and receiver drop together without leaking a thread.
    let host = state.host.clone();
    if let Err(e) = std::thread::Builder::new()
        .name("midi-forwarder".into())
        .spawn(move || {
            while let Ok(c) = midi_rx.recv() {
                host.send_cmd(c);
            }
        })
    {
        driver.shutdown();
        return Err(format!("spawn midi forwarder: {e}"));
    }
    // Apply the UI's current pad mode (driver defaults to Looper otherwise).
    let mode = lock(&state.midi_mode).clone();
    if let Err(e) = pad_mode(&mode).map(|m| driver.set_mode(m)) {
        driver.shutdown();
        return Err(e);
    }
    *lock(&state.midi) = Some(driver);
    state.host.send_cmd(protocol::AudioCommand::AllNotesOff);
    {
        let host2 = state.host.clone();
        let _ = std::thread::Builder::new()
            .name("midi-notes-off".into())
            .spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(1800));
                host2.send_cmd(protocol::AudioCommand::AllNotesOff);
            });
    }
    Ok(json!({ "connected": true, "name": "Launchkey Mini 25 MK4", "mode": mode }))
}

#[tauri::command]
pub fn set_mode(state: State<'_, AppState>, mode: String) -> Result<(), String> {
    let m = pad_mode(&mode)?;
    *lock(&state.midi_mode) = mode;
    if let Some(d) = lock(&state.midi).as_mut() {
        d.set_mode(m);
    }
    Ok(())
}

/// Keep the driver's selected-channel + step mirror in sync with the UI's
/// sequencer selection (hardware pad toggles edit this channel's steps).
#[tauri::command]
pub fn sync_hardware_sequencer(
    state: State<'_, AppState>,
    channel: usize,
    pattern: usize,
    seq_enabled: Option<bool>,
) -> Result<(), String> {
    if channel > 15 {
        return Err(format!("channel {channel} out of range 0..=15"));
    }
    if pattern > 7 {
        return Err(format!("pattern {pattern} out of range 0..=7"));
    }
    let proj = state.host.snapshot_project()?;
    if let Some(d) = lock(&state.midi).as_mut() {
        d.set_selected_channel(channel);
        d.set_pattern_state(pattern);
        if let Some(en) = seq_enabled {
            d.set_seq_enabled(en);
        }
        if let Some(steps) = proj.patterns.get(pattern).and_then(|p| p.get(channel)) {
            for (i, st) in steps.iter().take(64).enumerate() {
                d.sync_step_mirror(i, st.active);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub fn set_pad_leds(state: State<'_, AppState>, leds: Vec<Value>) -> Result<(), String> {
    // leds: [{"palette":u8,"channel":u8} x16] — called by telemetry sync task in main.rs normally;
    // exposed for the UI "hardware mirror" preview.
    if leds.len() > 16 {
        return Err(format!("expected at most 16 pad LEDs, got {}", leds.len()));
    }
    let mut arr = [midi_mk4::PadLed::off(); 16];
    for (i, v) in leds.iter().enumerate() {
        if !v.is_object() {
            return Err(format!("pad LED {i}: expected object"));
        }
        arr[i] = midi_mk4::PadLed {
            palette: field_u8(v, "palette", 0)?,
            channel: field_u8(v, "channel", 1)?,
        };
    }
    if let Some(d) = lock(&state.midi).as_mut() {
        return d.set_pad_leds(arr).map_err(|e| e.to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(v: serde_json::Value) -> Result<AudioCommand, String> {
        json_to_command(&v)
    }

    #[test]
    fn parses_valid_commands_and_source_variants() {
        assert!(matches!(
            cmd(json!({ "type": "noteOn", "channel": 2, "note": 60, "velocity": 100 })),
            Ok(AudioCommand::NoteOn {
                channel: 2,
                note: 60,
                velocity: 100
            })
        ));
        assert!(matches!(
            cmd(json!({ "type": "setChannelSource", "channel": 1, "source": "pad:11" })),
            Ok(AudioCommand::SequencerSetChannelSource {
                channel: 1,
                source: ChannelSource::SamplerPad(11)
            })
        ));
        assert!(matches!(
            cmd(
                json!({ "type": "setChannelSource", "channel": 1, "source": "sampler", "sourcePad": 3 })
            ),
            Ok(AudioCommand::SequencerSetChannelSource {
                channel: 1,
                source: ChannelSource::SamplerPad(3)
            })
        ));
        assert!(matches!(
            cmd(json!({ "type": "looper", "track": 7, "action": "undo" })),
            Ok(AudioCommand::Looper {
                track: 7,
                action: LooperAction::Undo
            })
        ));
        assert!(matches!(
            cmd(json!({ "type": "sequencerLength", "steps": 64 })),
            Ok(AudioCommand::SetSequencerLength { steps: 64 })
        ));
        assert!(matches!(
            cmd(json!({ "type": "setParam", "param": "filterCutoff", "value": 0.5 })),
            Ok(AudioCommand::SetParam { param: ParamId::FilterCutoff, value }) if (value - 0.5).abs() < 1e-6
        ));
        assert!(matches!(
            cmd(json!({ "type": "setParam", "param": "synth_engine", "value": 2 })),
            Ok(AudioCommand::SetParam {
                param: ParamId::SynthEngine,
                ..
            })
        ));
        assert!(matches!(
            cmd(json!({ "type": "setParam", "param": "sample_loop_start", "value": 0.25 })),
            Ok(AudioCommand::SetParam {
                param: ParamId::SampleLoopStart,
                ..
            })
        ));
        assert!(matches!(
            cmd(json!({ "type": "setRecording", "recording": true })),
            Ok(AudioCommand::SetRecording { recording: true })
        ));
        assert!(matches!(
            cmd(json!({ "type": "sequencerChannelMute", "channel": 2, "muted": true })),
            Ok(AudioCommand::SequencerSetChannelMute {
                channel: 2,
                muted: true
            })
        ));
        assert!(matches!(
            cmd(json!({ "type": "setSequencerStep", "channel": 1, "step": 4, "active": true,
                "velocity": 90, "note": 64, "probability": 0.5, "microShift": -3,
                "ratchet": 3, "gate": 1.5, "accent": true })),
            Ok(AudioCommand::SetSequencerStep { channel: 1, step: 4, data })
                if data.ratchet == 3 && data.micro_shift == -3 && data.accent && (data.gate - 1.5).abs() < 1e-6
        ));
    }

    #[test]
    fn rejects_out_of_range_and_mistyped_fields() {
        assert!(
            cmd(json!({ "type": "noteOn", "channel": 0, "note": 200, "velocity": 100 })).is_err()
        );
        assert!(
            cmd(json!({ "type": "noteOn", "channel": 0, "note": 60, "velocity": -1 })).is_err()
        );
        assert!(
            cmd(json!({ "type": "noteOn", "channel": 16, "note": 60, "velocity": 100 })).is_err()
        );
        assert!(
            cmd(json!({ "type": "noteOn", "channel": 0, "note": 60, "velocity": 300 })).is_err()
        );
        assert!(
            cmd(json!({ "type": "noteOn", "channel": "0", "note": 60, "velocity": 100 })).is_err()
        );
        assert!(cmd(json!({ "type": "triggerPad", "pad": 16 })).is_err());
        assert!(cmd(json!({ "type": "sequencerStep", "channel": 0, "step": 64 })).is_err());
        assert!(cmd(
            json!({ "type": "sequencerStep", "channel": 0, "step": 0, "probability": 1e300 })
        )
        .is_err());
        assert!(cmd(json!({ "type": "looper", "track": 8, "action": "play" })).is_err());
        assert!(cmd(json!({ "type": "looper", "track": 0, "action": "bogus" })).is_err());
        assert!(
            cmd(json!({ "type": "setChannelSource", "channel": 0, "source": "pad:16" })).is_err()
        );
        assert!(
            cmd(json!({ "type": "setChannelSource", "channel": 0, "source": "other" })).is_err()
        );
        assert!(cmd(json!({ "type": "setParam", "param": "nope", "value": 1.0 })).is_err());
        assert!(cmd(json!({ "type": "unknown" })).is_err());
        assert!(cmd(json!({ "type": "setTempo", "bpm": "fast" })).is_err());
        assert!(cmd(json!({ "type": "sequencerLength", "steps": 0 })).is_ok());
        assert!(
            cmd(json!({ "type": "setSequencerStep", "channel": 0, "step": 0, "gate": 99.0 }))
                .is_err()
        );
        assert!(
            cmd(json!({ "type": "sequencerChannelSolo", "channel": 16, "solo": true })).is_err()
        );
    }
}
