//! Audio host thread owning the cpal stream (cpal::Stream is not Send, so it
//! must never enter shared state). The DSP engine itself is owned by the
//! audio callback closure.
//!
//! Threading: UI/MIDI -> handle.fwd_tx (mpsc) -> forwarder thread (sole rtrb
//! producer) -> callback drains ring at block start, owns MasterEngine.
//! No locks in the RT path. Non-RT queries (snapshot/pad/looper export/project
//! apply) travel the same ring as EngineRequest with mpsc replies, answered
//! between blocks by the callback.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{BufferSize, SampleFormat, StreamConfig};
use protocol::{AudioCommand, Project, TelemetryFrame};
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

pub enum EngineRequest {
    Cmd(AudioCommand),
    ApplyProject(Box<Project>),
    Snapshot(mpsc::Sender<Project>),
    PadBuffer {
        pad: usize,
        reply: mpsc::Sender<Option<Arc<Vec<f32>>>>,
    },
    LooperData {
        track: usize,
        reply: mpsc::Sender<Option<(Vec<f32>, f32)>>,
    },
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

enum HostCtl {
    Start {
        settings: AudioSettings,
        telemetry: rtrb::Producer<TelemetryFrame>,
        reply: mpsc::Sender<Result<StartInfo, String>>,
    },
    Stop,
}
struct StartInfo {
    fwd_tx: mpsc::Sender<EngineRequest>,
    sample_rate: f32,
    device_name: String,
}

struct HandleInner {
    fwd_tx: Option<mpsc::Sender<EngineRequest>>,
    sample_rate: f32,
    device_name: String,
}

/// Send+Sync handle shared with Tauri state and MIDI mapping threads.
pub struct AudioHostHandle {
    ctl_tx: mpsc::Sender<HostCtl>,
    inner: Mutex<HandleInner>,
    pub recorder: Arc<MasterRecorder>,
}

impl AudioHostHandle {
    pub fn spawn() -> Arc<Self> {
        let (ctl_tx, ctl_rx) = mpsc::channel::<HostCtl>();
        let recorder = Arc::new(MasterRecorder::new());
        let rec_host = recorder.clone();
        std::thread::Builder::new()
            .name("audio-host".into())
            .spawn(move || host_thread(ctl_rx, rec_host))
            .expect("spawn audio-host thread");
        Arc::new(Self {
            ctl_tx,
            inner: Mutex::new(HandleInner {
                fwd_tx: None,
                sample_rate: 48000.0,
                device_name: String::new(),
            }),
            recorder,
        })
    }

    pub fn start(
        &self,
        settings: AudioSettings,
        telemetry: rtrb::Producer<TelemetryFrame>,
    ) -> Result<(), String> {
        self.stop();
        let (reply, rx) = mpsc::channel();
        self.ctl_tx
            .send(HostCtl::Start {
                settings,
                telemetry,
                reply,
            })
            .map_err(|_| "audio-host thread gone".to_string())?;
        let info = rx
            .recv()
            .map_err(|_| "audio-host died during start".to_string())??;
        let mut g = self.inner.lock().unwrap();
        g.fwd_tx = Some(info.fwd_tx);
        g.sample_rate = info.sample_rate;
        g.device_name = info.device_name;
        Ok(())
    }
    pub fn stop(&self) {
        let _ = self.ctl_tx.send(HostCtl::Stop);
        // give the host thread a moment to drop the stream before restart
        std::thread::sleep(std::time::Duration::from_millis(30));
        if let Ok(mut g) = self.inner.lock() {
            g.fwd_tx = None;
        }
    }
    pub fn is_running(&self) -> bool {
        self.inner
            .lock()
            .map(|g| g.fwd_tx.is_some())
            .unwrap_or(false)
    }
    pub fn sample_rate(&self) -> f32 {
        self.inner.lock().map(|g| g.sample_rate).unwrap_or(48000.0)
    }
    pub fn device_name(&self) -> String {
        self.inner
            .lock()
            .map(|g| g.device_name.clone())
            .unwrap_or_default()
    }
    fn fwd(&self) -> Option<mpsc::Sender<EngineRequest>> {
        self.inner.lock().ok().and_then(|g| g.fwd_tx.clone())
    }
    pub fn send_cmd(&self, cmd: AudioCommand) {
        if let Some(tx) = self.fwd() {
            let _ = tx.send(EngineRequest::Cmd(cmd));
        }
    }
    pub fn send_request(&self, req: EngineRequest) {
        if let Some(tx) = self.fwd() {
            let _ = tx.send(req);
        }
    }
    pub fn request<T>(
        &self,
        make: impl FnOnce(mpsc::Sender<T>) -> EngineRequest,
    ) -> Result<T, String> {
        let (tx, rx) = mpsc::channel::<T>();
        self.fwd()
            .ok_or("audio not running")?
            .send(make(tx))
            .map_err(|_| "audio thread gone".to_string())?;
        rx.recv_timeout(std::time::Duration::from_secs(5))
            .map_err(|_| "audio thread timeout".to_string())
    }
    pub fn snapshot_project(&self) -> Result<Project, String> {
        self.request(EngineRequest::Snapshot)
    }
    pub fn pad_buffer(&self, pad: usize) -> Result<Option<Arc<Vec<f32>>>, String> {
        self.request(|reply| EngineRequest::PadBuffer { pad, reply })
    }
    pub fn looper_track_data(&self, track: usize) -> Result<Option<(Vec<f32>, f32)>, String> {
        self.request(|reply| EngineRequest::LooperData { track, reply })
    }
    pub fn apply_project(&self, p: Project) {
        self.send_request(EngineRequest::ApplyProject(Box::new(p)));
    }
}

fn host_thread(ctl_rx: mpsc::Receiver<HostCtl>, recorder: Arc<MasterRecorder>) {
    // Held purely for drop timing: stream lives here until Stop/restart.
    let mut _live: Option<cpal::Stream> = None;
    while let Ok(msg) = ctl_rx.recv() {
        match msg {
            HostCtl::Stop => {
                _live = None;
            }
            HostCtl::Start {
                settings,
                telemetry,
                reply,
            } => {
                _live = None;
                let out = build_stream(settings, telemetry, recorder.clone(), &reply);
                match out {
                    Ok((stream, info)) => {
                        _live = Some(stream);
                        let _ = reply.send(Ok(info));
                    }
                    Err(e) => {
                        let _ = reply.send(Err(e));
                    }
                }
            }
        }
    }
}

fn build_stream(
    settings: AudioSettings,
    mut tel_tx: rtrb::Producer<TelemetryFrame>,
    recorder: Arc<MasterRecorder>,
    _fwd_reply: &mpsc::Sender<Result<StartInfo, String>>,
) -> Result<(cpal::Stream, StartInfo), String> {
    let device = pick_device(&settings.device).ok_or("no audio output device")?;
    let device_name = device.name().unwrap_or_else(|_| "default".into());
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let channels = supported.channels();
    let format = supported.sample_format();
    if format != SampleFormat::F32 {
        return Err(format!("unsupported output format {format:?} (need f32)"));
    }
    let config = StreamConfig {
        channels,
        sample_rate: cpal::SampleRate(settings.sample_rate.max(22050)),
        buffer_size: BufferSize::Fixed(settings.buffer_size.max(32)),
    };
    let sample_rate = config.sample_rate.0 as f32;
    let channels = channels as usize;

    let (ring_tx, mut ring_rx) = rtrb::RingBuffer::<EngineRequest>::new(8192);
    let (fwd_tx, fwd_rx) = mpsc::channel::<EngineRequest>();
    std::thread::Builder::new()
        .name("engine-forwarder".into())
        .spawn(move || {
            let mut ring_tx = ring_tx;
            while let Ok(req) = fwd_rx.recv() {
                if ring_tx.push(req).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;

    let rec_cb = recorder.clone();
    let mut engine = dsp_engine::MasterEngine::new(sample_rate);
    let mut scratch: Vec<f32> = vec![0.0; 65536];
    let stream = device
        .build_output_stream(
            &config,
            move |data: &mut [f32], _info| {
                let t0 = Instant::now();
                while let Ok(req) = ring_rx.pop() {
                    match req {
                        EngineRequest::Cmd(cmd) => engine.handle_command(&cmd),
                        EngineRequest::ApplyProject(p) => engine.apply_project(&p),
                        EngineRequest::Snapshot(reply) => {
                            let _ = reply.send(engine.snapshot_project());
                        }
                        EngineRequest::PadBuffer { pad, reply } => {
                            let _ = reply.send(engine.pad_buffer(pad));
                        }
                        EngineRequest::LooperData { track, reply } => {
                            let _ = reply.send(engine.looper_track_data(track));
                        }
                    }
                }
                let frames = data.len() / channels.max(1);
                if channels == 2 {
                    engine.process_block(data);
                } else if scratch.len() >= frames * 2 {
                    engine.process_block(&mut scratch[..frames * 2]);
                    for i in 0..frames {
                        for ch in 0..channels {
                            data[i * channels + ch] = scratch[i * 2 + ch.min(1)];
                        }
                    }
                } else {
                    data.fill(0.0);
                }
                let el = t0.elapsed().as_secs_f32();
                let block_dur = frames as f32 / sample_rate.max(1.0);
                engine.set_cpu_load(if block_dur > 0.0 { el / block_dur } else { 0.0 });
                let _ = tel_tx.push(engine.telemetry());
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
        )
        .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((
        stream,
        StartInfo {
            fwd_tx,
            sample_rate,
            device_name,
        },
    ))
}

pub fn list_output_devices() -> Vec<String> {
    let host = cpal::default_host();
    match host.output_devices() {
        Ok(it) => it
            .map(|d| d.name().unwrap_or_else(|_| "unknown".into()))
            .collect(),
        Err(_) => Vec::new(),
    }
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
    host.default_output_device()
}
