#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_host;
mod builtin_pads;
mod ipc;
mod storage;

use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard};
use tauri::{Emitter, Manager};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn pad_mode(mode: &str) -> midi_mk4::PadMode {
    match mode {
        "sampler" => midi_mk4::PadMode::Sampler,
        "sequencer" => midi_mk4::PadMode::Sequencer,
        _ => midi_mk4::PadMode::Looper,
    }
}

fn main() {
    let (tel_tx, tel_rx) = rtrb::RingBuffer::<protocol::TelemetryFrame>::new(256);
    let host = match audio_host::AudioHostHandle::spawn() {
        Ok(h) => h,
        Err(e) => {
            eprintln!("[audio] failed to start audio host: {e}");
            return;
        }
    };
    if let Err(e) = host.start(audio_host::AudioSettings::default(), tel_tx) {
        eprintln!(
            "[audio] start failed: {e} (UI will still load; pick a device in Audio Settings)"
        );
    } else {
        // Factory one-shots so every sampler pad (UI + hardware) sounds
        // from the first launch; user WAVs replace pads afterwards.
        let mut names = vec![String::new(); 16];
        builtin_pads::load_builtin_pads(&host, &mut names);
    }

    let state = ipc::AppState {
        host,
        midi: std::sync::Mutex::new(None),
        midi_mode: std::sync::Mutex::new("sequencer".into()),
        sample_names: std::sync::Mutex::new({
            let mut n = vec![String::new(); 16];
            for (i, name) in builtin_pads::PAD_NAMES.iter().enumerate() {
                n[i] = name.to_string();
            }
            n
        }),
        settings: std::sync::Mutex::new(audio_host::AudioSettings::default()),
        telemetry_rx: std::sync::Mutex::new(Some(tel_rx)),
        last_oled: std::sync::Mutex::new(String::new()),
        shutdown: std::sync::atomic::AtomicBool::new(false),
    };

    let run_result = tauri::Builder::default()
        .manage(state)
        .setup(|app| {
            // Telemetry pump: drain ring (owned by state) -> "telemetry" events @ ~60Hz.
            let handle = app.handle().clone();
            let _ = std::thread::Builder::new()
                .name("telemetry-pump".into())
                .spawn(move || {
                    let st = handle.state::<ipc::AppState>();
                    loop {
                        if st.shutdown.load(Ordering::Relaxed) {
                            break;
                        }
                        let mut frames = Vec::new();
                        {
                            let mut rxg = lock(&st.telemetry_rx);
                            if let Some(rx) = rxg.as_mut() {
                                while let Ok(f) = rx.pop() {
                                    frames.push(f);
                                }
                            }
                        }
                        if let Some(f) = frames.pop() {
                            let _ = handle.emit("telemetry", &f);
                            sync_hardware_leds(&st, &f);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(30));
                    }
                });
            // Hot-plug watcher: (re)connect the Launchkey whenever it appears;
            // on disappearance, drop the driver and stop stuck audio.
            let handle2 = app.handle().clone();
            let _ = std::thread::Builder::new()
                .name("midi-hotplug".into())
                .spawn(move || {
                    let st = handle2.state::<ipc::AppState>();
                    let mut missing = 0u32;
                    loop {
                        std::thread::sleep(std::time::Duration::from_millis(1500));
                        if st.shutdown.load(Ordering::Relaxed) {
                            break;
                        }
                        let connected = lock(&st.midi).is_some();
                        if connected {
                            // Disconnect detection: port vanished twice in a row.
                            let present = midi_mk4::scan_ports()
                                .iter()
                                .any(|n| n.to_ascii_lowercase().contains("launchkey"));
                            if present {
                                missing = 0;
                                continue;
                            }
                            missing += 1;
                            if missing < 2 {
                                continue;
                            }
                            missing = 0;
                            let driver = lock(&st.midi).take();
                            if let Some(d) = driver {
                                d.shutdown();
                            }
                            // Unplug must not leave a drone/pattern running.
                            st.host.send_cmd(protocol::AudioCommand::AllNotesOff);
                            st.host
                                .send_cmd(protocol::AudioCommand::SetPlaying { playing: false });
                            if std::env::var_os("NOIZMAKER_MIDI_DEBUG").is_some() {
                                eprintln!("[midi] controller gone: driver dropped, notes off, transport stopped");
                            }
                            continue;
                        }
                        let (mtx, mrx) = std::sync::mpsc::channel();
                        let Ok(mut d) = midi_mk4::Launchkey::connect(mtx) else {
                            continue;
                        };
                        let host = st.host.clone();
                        if let Err(e) = std::thread::Builder::new()
                            .name("midi-forwarder".into())
                            .spawn(move || {
                                while let Ok(c) = mrx.recv() {
                                    host.send_cmd(c);
                                }
                            })
                        {
                            eprintln!("[midi] forwarder spawn failed: {e}");
                            d.shutdown();
                            continue;
                        }
                        let mut g = lock(&st.midi);
                        if g.is_none() {
                            let mode = lock(&st.midi_mode).clone();
                            d.set_mode(pad_mode(&mode));
                            *g = Some(d);
                            drop(g);
                            // Kill any voices the plug-in burst may have stuck
                            // before the driver gated it, plus a delayed pass.
                            st.host.send_cmd(protocol::AudioCommand::AllNotesOff);
                            let host2 = st.host.clone();
                            let _ = std::thread::Builder::new()
                                .name("midi-notes-off".into())
                                .spawn(move || {
                                    std::thread::sleep(std::time::Duration::from_millis(1800));
                                    host2.send_cmd(protocol::AudioCommand::AllNotesOff);
                                });
                        } else {
                            drop(g);
                            d.shutdown();
                        }
                    }
                });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            ipc::send_command,
            ipc::get_project,
            ipc::apply_project,
            ipc::save_project,
            ipc::open_project,
            ipc::load_sample,
            ipc::get_pad_peaks,
            ipc::export_loop,
            ipc::start_master_recording,
            ipc::stop_master_recording,
            ipc::export_master,
            ipc::audio_settings,
            ipc::set_audio_settings,
            ipc::hardware_status,
            ipc::connect_hardware,
            ipc::set_mode,
            ipc::set_pad_leds,
            ipc::sync_hardware_sequencer,
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                let st = window.state::<ipc::AppState>();
                st.shutdown.store(true, Ordering::Relaxed);
                let driver = lock(&st.midi).take();
                if let Some(d) = driver {
                    d.shutdown();
                }
                st.host.stop();
            }
        })
        .run(tauri::generate_context!());
    if let Err(e) = run_result {
        eprintln!("[app] error while running tauri application: {e}");
        std::process::exit(1);
    }
}

/// Mirror engine state onto the 16 pads (Looper mode: tracks; Sampler: pad loaded/trig;
/// Sequencer handled by driver internally). Solid=playing green, flash=armed red,
/// pulse=recording red, dim amber=muted — channels 1/2/3 per MK4 spec.
fn sync_hardware_leds(state: &ipc::AppState, f: &protocol::TelemetryFrame) {
    use protocol::LoopState;
    let mode = lock(&state.midi_mode).clone();
    {
        let mut g = lock(&state.midi);
        if let Some(d) = g.as_mut() {
            // Keep hardware button state (Shift+Play toggle, Track </>,
            // pad-bank channel) identical to the engine's real state.
            d.set_playing_state(f.playing);
            d.set_pattern_state(f.seq_active_pattern as usize);
            d.set_selected_channel(f.seq_selected_channel as usize);
            d.set_selected_pad(f.selected_pad);
            d.set_recording_state(f.recording);
            // OLED: only resend when the displayed status changes.
            let mode_tag = match mode.as_str() {
                "sampler" => "SMP",
                "sequencer" => "SEQ",
                _ => "LPR",
            };
            let line1 = format!("NOIZ {}BPM {}", f.bpm.round() as i32, mode_tag);
            let rec_tag = if f.recording { " REC" } else { "" };
            let line2 = if mode == "looper" {
                format!("BAR {} BEAT {}{}", f.bar + 1, f.beat + 1, rec_tag)
            } else if mode == "sampler" {
                format!(
                    "PAD {:02}{}",
                    f.selected_pad + 1,
                    if f.resampling_pad >= 0 {
                        " RESMP"
                    } else {
                        rec_tag
                    }
                )
            } else {
                format!(
                    "P{:02} CH{:02} ST{:02}{}",
                    f.seq_active_pattern + 1,
                    f.seq_selected_channel + 1,
                    if f.current_step >= 0 {
                        f.current_step + 1
                    } else {
                        0
                    },
                    rec_tag
                )
            };
            let oled_sig = format!("{line1}|{line2}");
            {
                // Avoid MIDI flooding at telemetry rate; only send on visible change.
                // Lock is host-side only (never the audio path).
                if let Ok(mut sig) = state.last_oled.lock() {
                    if *sig != oled_sig {
                        let _ = d.set_oled(&[line1.as_str(), line2.as_str()]);
                        *sig = oled_sig;
                    }
                }
            }
            let mut leds = [midi_mk4::PadLed::off(); 16];
            if mode == "sampler" {
                for i in 0..16 {
                    leds[i] = if f.pad_loaded[i] {
                        if i == f.selected_pad {
                            midi_mk4::PadLed::solid(midi_mk4::color_index(255, 170, 40))
                        } else {
                            midi_mk4::PadLed::solid(midi_mk4::color_index(40, 255, 80))
                        }
                    } else if i == f.selected_pad {
                        midi_mk4::PadLed::pulse(midi_mk4::color_index(255, 170, 40))
                    } else {
                        midi_mk4::PadLed::off()
                    };
                }
                if f.resampling_pad >= 0 && (f.resampling_pad as usize) < 16 {
                    leds[f.resampling_pad as usize] =
                        midi_mk4::PadLed::flash(midi_mk4::color_index(255, 40, 40));
                }
                let _ = d.set_pad_leds(leds);
                return;
            }
            if mode == "sequencer" {
                // Pad bank mirrors the 16 steps of the current page: active
                // steps amber, beat markers dim blue, playhead bright white,
                // recording armed red pulse on beat 1.
                let page_base = if f.current_step >= 0 {
                    (f.current_step as usize / 16) * 16
                } else {
                    0
                };
                for (i, led) in leds.iter_mut().enumerate() {
                    let step = page_base + i;
                    let bit = step < 64
                        && f.seq_steps
                            .get(step / 8)
                            .map(|b| (b >> (step % 8)) & 1 == 1)
                            .unwrap_or(false);
                    let is_cur = f.current_step >= 0 && (f.current_step as usize % 16) == i;
                    *led = if is_cur {
                        midi_mk4::PadLed::solid(midi_mk4::color_index(240, 240, 240))
                    } else if bit {
                        if f.recording && i == 0 {
                            midi_mk4::PadLed::pulse(midi_mk4::color_index(255, 60, 40))
                        } else {
                            midi_mk4::PadLed::solid(midi_mk4::color_index(255, 150, 30))
                        }
                    } else if i % 4 == 0 {
                        midi_mk4::PadLed::solid(midi_mk4::color_index(50, 60, 110))
                    } else {
                        midi_mk4::PadLed::off()
                    };
                }
                let _ = d.set_pad_leds(leds);
                return;
            }
            if mode != "looper" {
                return;
            }
            for t in 0..8 {
                leds[t] = match f.looper_states[t] {
                    LoopState::Empty => midi_mk4::PadLed::off(),
                    LoopState::Armed => midi_mk4::PadLed::flash(midi_mk4::color_index(255, 40, 40)),
                    LoopState::Recording | LoopState::Overdubbing => {
                        midi_mk4::PadLed::pulse(midi_mk4::color_index(255, 40, 40))
                    }
                    LoopState::Playing => {
                        midi_mk4::PadLed::solid(midi_mk4::color_index(40, 255, 80))
                    }
                    LoopState::Muted => {
                        midi_mk4::PadLed::solid(midi_mk4::color_index(255, 150, 30))
                    }
                };
                leds[t + 8] = match f.looper_states[t] {
                    LoopState::Playing => {
                        midi_mk4::PadLed::solid(midi_mk4::color_index(40, 255, 80))
                    }
                    LoopState::Muted => {
                        midi_mk4::PadLed::solid(midi_mk4::color_index(255, 150, 30))
                    }
                    _ => midi_mk4::PadLed::off(),
                };
            }
            let _ = d.set_pad_leds(leds);
        }
    }
}
