//! cpal host. Engine lives behind Arc<Mutex>: the forwarder thread applies
//! commands between blocks; the audio callback uses try_lock and outputs
//! silence rather than ever blocking on contention (hard-RT safe fallback).
//! Upgrade path: drain the rtrb command ring inside the callback and own the
//! engine there outright — snapshot/export then need a reply channel.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, StreamConfig};
use protocol::{AudioCommand, TelemetryFrame};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Instant;

#[derive(Clone)]
pub struct AudioSettings {
    pub device: Option<String>,
    pub sample_rate: u32,
    pub buffer_size: u32,
}
impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            device: None,
            sample_rate: 48000,
            buffer_size: 128,
        }
    }
}

pub struct MasterRecorder {
    pub active: AtomicBool,
    pub buf: Mutex<Vec<f32>>,
}
impl MasterRecorder {
    fn new() -> Self {
        Self {
            active: AtomicBool::new(false),
            buf: Mutex::new(Vec::new()),
        }
    }
    pub fn start(&self, sample_rate: f32) {
        let mut b = self.buf.lock().unwrap();
        b.clear();
        b.reserve((sample_rate as usize) * 2 * 120);
        self.active.store(true, Ordering::Relaxed);
    }
    pub fn stop_take(&self) -> Vec<f32> {
        self.active.store(false, Ordering::Relaxed);
        std::mem::take(&mut *self.buf.lock().unwrap())
    }
    pub fn is_recording(&self) -> bool {
        self.active.load(Ordering::Relaxed)
    }
}

pub struct AudioHost {
    pub cmd_tx: mpsc::Sender<AudioCommand>,
    pub engine: Arc<Mutex<dsp_engine::MasterEngine>>,
    pub recorder: Arc<MasterRecorder>,
    stream: Option<cpal::Stream>,
    pub sample_rate: f32,
    pub device_name: String,
    _fwd: std::thread::JoinHandle<()>,
}

pub fn list_output_devices() -> Vec<String> {
    let host = cpal::default_host();
    host.output_devices()
        .map(|d| d.name().unwrap_or_else(|_| "unknown".into()))
        .collect()
}

fn pick_device(want: &Option<String>) -> Option<cpal::Device> {
    let host = cpal::default_host();
    if let Some(w) = want {
        if let Ok(mut it) = host.output_devices() {
            if let Some(d) = it.find(|d| d.name().map(|n| &n == w).unwrap_or(false)) {
                return Some(d);
            }
        }
    }
    host.output_device().ok()
}

impl AudioHost {
    pub fn start(
        settings: AudioSettings,
        telemetry_tx: rtrb::Producer<TelemetryFrame>,
    ) -> Result<Self, String> {
        let device = pick_device(&settings.device).ok_or("no audio output device")?;
        let device_name = device.name().unwrap_or_else(|_| "default".into());
        let sr = settings.sample_rate.max(22050);
        let mut config: StreamConfig = device
            .default_output_config()
            .map_err(|e| e.to_string())?
            .with_sample_rate(sr)
            .config();
        config.buffer_size = cpal::BufferSize::Fixed(settings.buffer_size.max(32));
        let sample_rate = config.sample_rate.0 as f32;
        let channels = config.channels as usize;

        let engine = Arc::new(Mutex::new(dsp_engine::MasterEngine::new(sample_rate)));
        let (cmd_tx, cmd_rx) = mpsc::channel::<AudioCommand>();
        let eng_fwd = engine.clone();
        let fwd = std::thread::spawn(move || {
            while let Ok(cmd) = cmd_rx.recv() {
                if let Ok(mut e) = eng_fwd.lock() {
                    e.handle_command(&cmd);
                }
            }
        });

        let recorder = Arc::new(MasterRecorder::new());
        let rec_cb = recorder.clone();
        let eng_cb = engine.clone();
        let mut tel_tx = telemetry_tx;
        let mut scratch: Vec<f32> = vec![0.0; 8192]; // reused only on the non-stereo path; preallocated
        let stream = match config.sample_format {
            SampleFormat::F32 => device.build_output_stream(
                &config,
                move |data: &mut [f32], _info| {
                    let t0 = Instant::now();
                    let frames = data.len() / channels.max(1);
                    let processed = if let Ok(mut e) = eng_cb.try_lock() {
                        if channels == 2 {
                            e.process_block(data);
                        } else {
                            if scratch.len() < frames * 2 {
                                scratch.resize(frames * 2, 0.0);
                            }
                            e.process_block(&mut scratch[..frames * 2]);
                            for i in 0..frames {
                                for ch in 0..channels {
                                    data[i * channels + ch] = scratch[i * 2 + ch.min(1)];
                                }
                            }
                        }
                        let el = t0.elapsed().as_secs_f32();
                        let block_dur = frames as f32 / sample_rate.max(1.0);
                        e.set_cpu_load(if block_dur > 0.0 { el / block_dur } else { 0.0 });
                        let _ = tel_tx.push(e.telemetry());
                        true
                    } else {
                        false
                    };
                    if !processed {
                        data.fill(0.0);
                    }
                    if rec_cb.active.load(Ordering::Relaxed) {
                        if let Ok(mut b) = rec_cb.buf.try_lock() {
                            if channels == 2 {
                                b.extend_from_slice(data);
                            } else {
                                for i in 0..frames {
                                    b.push(data[i * channels]);
                                    b.push(data[i * channels + channels.min(1)]);
                                }
                            }
                        }
                    }
                },
                |e| eprintln!("[audio] stream error: {e}"),
                None,
            ),
            _ => return Err("non-f32 output format unsupported".into()),
        }
        .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self {
            cmd_tx,
            engine,
            recorder,
            stream: Some(stream),
            sample_rate,
            device_name,
            _fwd: fwd,
        })
    }
    pub fn stop(&mut self) {
        self.stream = None;
    }
}
