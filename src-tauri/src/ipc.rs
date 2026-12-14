//! Tauri commands. Wire format is the JSON union documented in src/lib/tauriBridge.ts.

use crate::audio_host::{AudioHostHandle, AudioSettings};
use crate::storage;
use protocol::{AudioCommand, ChannelSource, LooperAction, ParamId, Project};
use serde_json::{json, Value};
use std::sync::{mpsc, Arc, Mutex};
use tauri::State;

pub struct AppState {
    pub host: Arc<AudioHostHandle>,
    pub midi: Mutex<Option<midi_mk4::Launchkey>>,
    pub midi_mode: Mutex<String>,
    pub sample_names: Mutex<Vec<String>>,
    pub settings: Mutex<AudioSettings>,
    pub telemetry_rx: Mutex<Option<rtrb::Consumer<protocol::TelemetryFrame>>>,
}

pub fn send(state: &AppState, cmd: AudioCommand) {
    state.host.send_cmd(cmd);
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

pub fn json_to_command(v: &Value) -> Result<AudioCommand, String> {
    let ty = v["type"].as_str().ok_or("missing type")?;
    let f = |k: &str, d: f32| v[k].as_f64().map(|x| x as f32).unwrap_or(d);
    let u = |k: &str, d: u64| v[k].as_u64().unwrap_or(d);
    Ok(match ty {
        "noteOn" => AudioCommand::NoteOn {
            channel: u("channel", 0) as u8,
            note: u("note", 60) as u8,
            velocity: u("velocity", 100) as u8,
        },
        "noteOff" => AudioCommand::NoteOff {
            channel: u("channel", 0) as u8,
            note: u("note", 60) as u8,
        },
        "allNotesOff" => AudioCommand::AllNotesOff,
        "panic" => AudioCommand::Panic,
        "setParam" => {
            let p = v["param"].as_str().ok_or("param")?;
            AudioCommand::SetParam {
                param: parse_param(p).ok_or_else(|| format!("unknown param {p}"))?,
                value: f("value", 0.0),
            }
        }
        "setPlaying" => AudioCommand::SetPlaying {
            playing: v["playing"].as_bool().unwrap_or(false),
        },
        "setTempo" => AudioCommand::SetTempo {
            bpm: f("bpm", 120.0),
        },
        "setSwing" => AudioCommand::SetSwing {
            value: f("value", 0.0),
        },
        "setMasterGain" => AudioCommand::SetMasterGain {
            value: f("value", 0.8),
        },
        "triggerPad" => AudioCommand::TriggerPad {
            pad: u("pad", 0) as usize,
            velocity: u("velocity", 100) as u8,
        },
        "releasePad" => AudioCommand::ReleasePad {
            pad: u("pad", 0) as usize,
        },
        "clearPad" => AudioCommand::ClearPad {
            pad: u("pad", 0) as usize,
        },
        "selectPad" => AudioCommand::SelectPad {
            pad: u("pad", 0) as usize,
        },
        "armResample" => AudioCommand::ArmResample {
            pad: u("pad", 0) as usize,
            bars: f("bars", 4.0),
        },
        "looper" => {
            let a = match v["action"].as_str().unwrap_or("play") {
                "armRecord" | "arm" => LooperAction::ArmRecord,
                "play" => LooperAction::Play,
                "overdub" => LooperAction::Overdub,
                "mute" => LooperAction::Mute,
                "unmute" => LooperAction::Unmute,
                "clear" => LooperAction::Clear,
                "undo" => LooperAction::Undo,
                _ => LooperAction::Stop,
            };
            AudioCommand::Looper {
                track: u("track", 0) as usize,
                action: a,
            }
        }
        "sequencerToggle" => AudioCommand::SequencerToggle {
            enabled: v["enabled"].as_bool().unwrap_or(false),
        },
        "sequencerStep" => AudioCommand::SequencerStep {
            channel: u("channel", 0) as usize,
            step: u("step", 0) as usize,
            active: v["active"].as_bool().unwrap_or(true),
            velocity: u("velocity", 100) as u8,
            note: u("note", 60) as u8,
            probability: f("probability", 1.0),
        },
        "clearPattern" => AudioCommand::SequencerClearPattern {
            pattern: u("pattern", 0) as usize,
        },
        "selectPattern" => AudioCommand::SequencerSelectPattern {
            pattern: u("pattern", 0) as usize,
        },
        "selectChannel" => AudioCommand::SequencerSelectChannel {
            channel: u("channel", 0) as usize,
        },
        "sequencerLength" => AudioCommand::SetSequencerLength {
            steps: u("steps", 16) as usize,
        },
        "setChannelSource" => {
            let src = match v["source"].as_str().unwrap_or("synth") {
                "synth" => ChannelSource::Synth,
                s if s.starts_with("sampler") => ChannelSource::SamplerPad(u("sourcePad", 0) as u8),
                _ => ChannelSource::Synth,
            };
            AudioCommand::SequencerSetChannelSource {
                channel: u("channel", 0) as usize,
                source: src,
            }
        }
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
    p.sample_names = state.sample_names.lock().unwrap().clone();
    Ok(p)
}

#[tauri::command]
pub fn apply_project(state: State<'_, AppState>, project: Project) -> Result<(), String> {
    let names = project.sample_names.clone();
    state.host.apply_project(project);
    *state.sample_names.lock().unwrap() = names;
    Ok(())
}

#[tauri::command]
pub fn save_project(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let p = get_project(state.clone())?;
    let mut samples = Vec::new();
    for pad in 0..16 {
        if let Some(buf) = state.host.pad_buffer(pad)? {
            let name = p.sample_names.get(pad).cloned().unwrap_or_default();
            samples.push((pad, buf, name));
        }
    }
    let sr = state.host.sample_rate() as u32;
    storage::save_project(std::path::Path::new(&path), &p, &samples, sr)
}

#[tauri::command]
pub fn open_project(state: State<'_, AppState>, path: String) -> Result<Project, String> {
    let dir = std::path::Path::new(&path);
    let (project, base) = storage::load_project(dir)?;
    apply_project(state.clone(), project.clone())?;
    let sr = state.host.sample_rate();
    for (pad, name) in project.sample_names.iter().enumerate() {
        if name.is_empty() {
            continue;
        }
        if let Ok(data) = storage::load_wav(&base.join("samples").join(name), sr) {
            send(
                &state,
                AudioCommand::LoadSample {
                    pad,
                    data,
                    name: name.clone(),
                    choke_group: 0,
                },
            );
        }
    }
    Ok(project)
}

#[tauri::command]
pub fn load_sample(state: State<'_, AppState>, pad: usize, path: String) -> Result<(), String> {
    if !state.host.is_running() {
        return Err("audio not running".into());
    }
    let sr = state.host.sample_rate();
    let data = storage::load_wav(std::path::Path::new(&path), sr)?;
    let name = std::path::Path::new(&path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if pad < 16 {
        state.sample_names.lock().unwrap()[pad] = name.clone();
    }
    send(
        &state,
        AudioCommand::LoadSample {
            pad,
            data,
            name,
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
    match state.host.pad_buffer(pad)? {
        Some(b) => Ok(storage::peaks(&b, points.max(1))),
        None => Ok(vec![]),
    }
}

#[tauri::command]
pub fn export_loop(state: State<'_, AppState>, track: usize, path: String) -> Result<(), String> {
    let (data, sr) = state.host.looper_track_data(track)?.ok_or("empty track")?;
    storage::write_wav(std::path::Path::new(&path), &data, sr as u32)
}

#[tauri::command]
pub fn start_master_recording(state: State<'_, AppState>) -> Result<(), String> {
    state.host.recorder.start(state.host.sample_rate());
    Ok(())
}

#[tauri::command]
pub fn stop_master_recording(state: State<'_, AppState>, path: String) -> Result<(), String> {
    let data = state.host.recorder.stop_take();
    let sr = state.host.sample_rate() as u32;
    storage::write_wav(std::path::Path::new(&path), &data, sr)
}

/// First call starts master recording; next call stops and writes the WAV.
#[tauri::command]
pub fn export_master(state: State<'_, AppState>, path: String) -> Result<(), String> {
    if !state.host.recorder.is_recording() {
        state.host.recorder.start(state.host.sample_rate());
        return Ok(());
    }
    let data = state.host.recorder.stop_take();
    let sr = state.host.sample_rate() as u32;
    if data.is_empty() {
        return Err("nothing recorded yet — recording started, press Export again".into());
    }
    storage::write_wav(std::path::Path::new(&path), &data, sr)
}

#[tauri::command]
pub fn audio_settings(state: State<'_, AppState>) -> Value {
    let sr = state.host.sample_rate() as u32;
    let dev = state.host.device_name();
    json!({ "devices": crate::audio_host::list_output_devices(), "device": dev, "deviceId": dev, "deviceName": dev, "sampleRate": sr, "bufferSize": state.host.buffer_size(), "sampleRates": [44100, 48000], "bufferSizes": [256, 512, 1024, 2048] })
}

#[tauri::command]
pub fn set_audio_settings(
    state: State<'_, AppState>,
    sample_rate: u32,
    buffer_size: u32,
    device: Option<String>,
) -> Result<(), String> {
    let settings = AudioSettings {
        device,
        sample_rate,
        buffer_size,
    };
    *state.settings.lock().unwrap() = settings.clone();
    let (ptx, prx) = rtrb::RingBuffer::<protocol::TelemetryFrame>::new(256);
    state.host.start(settings, ptx)?;
    *state.telemetry_rx.lock().unwrap() = Some(prx);
    // New engine instance = empty pads: reload factory one-shots at new rate.
    {
        let mut names = state.sample_names.lock().unwrap();
        crate::builtin_pads::load_builtin_pads(&state.host, &mut names);
    }
    Ok(())
}

#[tauri::command]
pub fn hardware_status(state: State<'_, AppState>) -> Value {
    let connected = state.midi.lock().map(|m| m.is_some()).unwrap_or(false);
    let mode = state.midi_mode.lock().unwrap().clone();
    json!({ "connected": connected, "name": if connected { "Launchkey Mini 25 MK4" } else { "" }, "mode": mode, "ports": midi_mk4::scan_ports() })
}

#[tauri::command]
pub fn connect_hardware(state: State<'_, AppState>) -> Result<Value, String> {
    // MIDI driver pushes into the same mpsc the host forwarder drains:
    let (midi_tx, midi_rx) = mpsc::channel::<AudioCommand>();
    let host = state.host.clone();
    std::thread::spawn(move || {
        while let Ok(c) = midi_rx.recv() {
            host.send_cmd(c);
        }
    });
    let mut driver = midi_mk4::Launchkey::connect(midi_tx)?;
    // Apply the UI's current pad mode (driver defaults to Looper otherwise).
    driver.set_mode(match state.midi_mode.lock().unwrap().as_str() {
        "sampler" => midi_mk4::PadMode::Sampler,
        "sequencer" => midi_mk4::PadMode::Sequencer,
        _ => midi_mk4::PadMode::Looper,
    });
    *state.midi.lock().unwrap() = Some(driver);
    state.host.send_cmd(protocol::AudioCommand::AllNotesOff);
    {
        let host2 = state.host.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1800));
            host2.send_cmd(protocol::AudioCommand::AllNotesOff);
        });
    }
    Ok(
        json!({ "connected": true, "name": "Launchkey Mini 25 MK4", "mode": *state.midi_mode.lock().unwrap() }),
    )
}

#[tauri::command]
pub fn set_mode(state: State<'_, AppState>, mode: String) -> Result<(), String> {
    *state.midi_mode.lock().unwrap() = mode.clone();
    let m = match mode.as_str() {
        "sampler" => midi_mk4::PadMode::Sampler,
        "sequencer" => midi_mk4::PadMode::Sequencer,
        _ => midi_mk4::PadMode::Looper,
    };
    if let Ok(mut g) = state.midi.lock() {
        if let Some(d) = g.as_mut() {
            d.set_mode(m);
        }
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
    let proj = state.host.snapshot_project()?;
    if let Ok(mut g) = state.midi.lock() {
        if let Some(d) = g.as_mut() {
            d.set_selected_channel(channel);
            d.set_pattern_state(pattern);
            if let Some(en) = seq_enabled { d.set_seq_enabled(en); }
            if let Some(steps) = proj
                .patterns
                .get(pattern)
                .and_then(|p| p.get(channel))
            {
                for (i, st) in steps.iter().take(64).enumerate() {
                    d.sync_step_mirror(i, st.active);
                }
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub fn set_pad_leds(state: State<'_, AppState>, leds: Vec<Value>) -> Result<(), String> {
    // leds: [{"palette":u8,"channel":u8} x16] — called by telemetry sync task in main.rs normally;
    // exposed for the UI "hardware mirror" preview.
    let mut arr = [midi_mk4::PadLed::off(); 16];
    for (i, v) in leds.iter().take(16).enumerate() {
        arr[i] = midi_mk4::PadLed {
            palette: v["palette"].as_u64().unwrap_or(0) as u8,
            channel: v["channel"].as_u64().unwrap_or(1) as u8,
        };
    }
    if let Ok(mut g) = state.midi.lock() {
        if let Some(d) = g.as_mut() {
            return d.set_pad_leds(arr).map_err(|e| e.to_string());
        }
    }
    Ok(())
}
