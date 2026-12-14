#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_host;
mod ipc;
mod storage;

use tauri::{Emitter, Manager};

fn main() {
    let (tel_tx, tel_rx) = rtrb::RingBuffer::<protocol::TelemetryFrame>::new(256).split();
    let host = audio_host::AudioHost::start(audio_host::AudioSettings::default(), tel_tx)
        .expect("audio host start failed — check output device");

    let state = ipc::AppState {
        host: std::sync::Mutex::new(Some(host)),
        midi: std::sync::Mutex::new(None),
        midi_mode: std::sync::Mutex::new("looper".into()),
        sample_names: std::sync::Mutex::new(vec![String::new(); 16]),
        settings: std::sync::Mutex::new(audio_host::AudioSettings::default()),
        telemetry_rx: std::sync::Mutex::new(Some(tel_rx)),
    };

    tauri::Builder::default()
        .manage(state)
        .setup(|app| {
            // Telemetry pump: drain ring (owned by state) -> "telemetry" events @ ~60Hz.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let st = handle.state::<ipc::AppState>();
                loop {
                    let mut frames = Vec::new();
                    {
                        let mut rxg = st.telemetry_rx.lock().unwrap();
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
                    std::thread::sleep(std::time::Duration::from_millis(16));
                }
            });
            // Auto-connect Launchkey if present at launch (hot-plug handled by UI retry).
            let handle2 = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(300));
                let st = handle2.state::<ipc::AppState>();
                if let Ok(mut g) = st.midi.lock() {
                    if g.is_none() {
                        let host_tx = st
                            .host
                            .lock()
                            .ok()
                            .and_then(|h| h.as_ref().map(|x| x.cmd_tx.clone()));
                        if let Some(htx) = host_tx {
                            let (mtx, mrx) = std::sync::mpsc::channel();
                            std::thread::spawn(move || {
                                while let Ok(c) = mrx.recv() {
                                    let _ = htx.send(c);
                                }
                            });
                            if let Ok(d) = midi_mk4::Launchkey::connect(mtx) {
                                *g = Some(d);
                            }
                        }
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
        ])
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { .. } = event {
                let st = window.state::<ipc::AppState>();
                if let Ok(mut g) = st.midi.lock() {
                    if let Some(mut d) = g.take() {
                        d.shutdown();
                    }
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// Mirror engine state onto the 16 pads (Looper mode: tracks; Sampler: pad loaded/trig;
/// Sequencer handled by driver internally). Solid=playing green, flash=armed red,
/// pulse=recording red, dim amber=muted — channels 1/2/3 per MK4 spec.
fn sync_hardware_leds(state: &ipc::AppState, f: &protocol::TelemetryFrame) {
    use protocol::LoopState;
    let mode = state.midi_mode.lock().unwrap().clone();
    if mode != "looper" {
        return;
    }
    if let Ok(mut g) = state.midi.lock() {
        if let Some(d) = g.as_mut() {
            let mut leds = [midi_mk4::PadLed::off(); 16];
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
