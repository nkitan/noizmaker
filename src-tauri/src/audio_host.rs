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
    buffer_size: u32,
}

struct HandleInner {
    fwd_tx: Option<mpsc::Sender<EngineRequest>>,
    sample_rate: f32,
    device_name: String,
    buffer_size: u32,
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
                buffer_size: 1024,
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
        g.buffer_size = info.buffer_size;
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
    pub fn buffer_size(&self) -> u32 {
        self.inner.lock().map(|g| g.buffer_size).unwrap_or(1024)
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

fn negotiate(
    device: &cpal::Device,
    want_sr: u32,
    want_buf: u32,
    device_name: &str,
) -> Result<(StreamConfig, SampleFormat), String> {
    let want_sr = want_sr.max(22050);
    let mut best: Option<(i64, cpal::SupportedStreamConfigRange)> = None;
    for r in device
        .supported_output_configs()
        .map_err(|e| e.to_string())?
    {
        let (mn, mx) = (r.min_sample_rate().0, r.max_sample_rate().0);
        let rate_diff = if want_sr < mn {
            (mn - want_sr) as i64
        } else if want_sr > mx {
            (want_sr - mx) as i64
        } else {
            0
        };
        let fmt_pen: i64 = match r.sample_format() {
            SampleFormat::F32 => 0,
            SampleFormat::F64 => 1,
            SampleFormat::I32 | SampleFormat::U32 => 2,
            SampleFormat::I16 | SampleFormat::U16 => 3,
            _ => 4,
        };
        let ch_pen: i64 = if r.channels() >= 2 { 0 } else { 1000 };
        let score = rate_diff * 10 + fmt_pen + ch_pen;
        if best.as_ref().map(|(bs, _)| score < *bs).unwrap_or(true) {
            best = Some((score, r));
        }
    }
    let Some((_, range)) = best else {
        // Fallback: device default config, honoring requested rate/buffer loosely.
        let d = device.default_output_config().map_err(|e| e.to_string())?;
        let fmt = d.sample_format();
        let mut cfg = d.config();
        cfg.sample_rate = cpal::SampleRate(want_sr);
        cfg.buffer_size = BufferSize::Fixed(want_buf.max(256));
        return Ok((cfg, fmt));
    };
    let format = range.sample_format();
    let sr = want_sr.clamp(range.min_sample_rate().0, range.max_sample_rate().0);
    let buffer = match range.buffer_size() {
        cpal::SupportedBufferSize::Range { min, max } => {
            // Linux ALSA (incl. PipeWire's plugin) busy-polls/xruns with tiny
            // fixed buffers; enforce a sane floor there. ASIO/other hosts keep
            // the requested size.
            let floor = if cfg!(target_os = "linux") {
                if device_name == "default" {
                    1024
                } else {
                    512
                }
            } else {
                32
            };
            let buf = want_buf.max(floor).clamp((*min).max(32), (*max).max(*min));
            BufferSize::Fixed(buf)
        }
        cpal::SupportedBufferSize::Unknown => BufferSize::Default,
    };
    let mut cfg = range.with_sample_rate(cpal::SampleRate(sr)).config();
    cfg.buffer_size = buffer;
    Ok((cfg, format))
}

fn build_typed<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    mut engine: dsp_engine::MasterEngine,
    mut ring_rx: rtrb::Consumer<EngineRequest>,
    mut tel_tx: rtrb::Producer<TelemetryFrame>,
    recorder: Arc<MasterRecorder>,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + cpal::FromSample<f32> + Copy + Default,
{
    let channels = config.channels as usize;
    let sample_rate = config.sample_rate.0 as f32;
    let mut scratch: Vec<f32> = vec![0.0; 65536];
    let mut err_count: u32 = 0;
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _info| {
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
                if scratch.len() < frames * 2 {
                    data.fill(T::default());
                    return;
                }
                engine.process_block(&mut scratch[..frames * 2]);
                let el = t0.elapsed().as_secs_f32();
                let block_dur = frames as f32 / sample_rate.max(1.0);
                engine.set_cpu_load(if block_dur > 0.0 { el / block_dur } else { 0.0 });
                let _ = tel_tx.push(engine.telemetry());
                if recorder.active.load(Ordering::Relaxed) {
                    if let Ok(mut b) = recorder.buf.try_lock() {
                        b.extend_from_slice(&scratch[..frames * 2]);
                    }
                }
                for i in 0..frames {
                    for ch in 0..channels {
                        data[i * channels + ch] = T::from_sample(scratch[i * 2 + ch.min(1)]);
                    }
                }
            },
            move |e| {
                err_count += 1;
                if err_count <= 3 {
                    eprintln!("[audio] stream error: {e}");
                }
            },
            None,
        )
        .map_err(|e| e.to_string())
}

fn build_stream(
    settings: AudioSettings,
    tel_tx: rtrb::Producer<TelemetryFrame>,
    recorder: Arc<MasterRecorder>,
    _fwd_reply: &mpsc::Sender<Result<StartInfo, String>>,
) -> Result<(cpal::Stream, StartInfo), String> {
    let device = pick_device(&settings.device).ok_or("no audio output device")?;
    let device_name = device.name().unwrap_or_else(|_| "default".into());
    let (config, format) = negotiate(
        &device,
        settings.sample_rate,
        settings.buffer_size,
        &device_name,
    )?;
    let sample_rate = config.sample_rate.0 as f32;

    let (ring_tx, ring_rx) = rtrb::RingBuffer::<EngineRequest>::new(8192);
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

    let engine = dsp_engine::MasterEngine::new(sample_rate);
    let stream = match format {
        SampleFormat::F32 => {
            build_typed::<f32>(&device, &config, engine, ring_rx, tel_tx, recorder)
        }
        SampleFormat::F64 => {
            build_typed::<f64>(&device, &config, engine, ring_rx, tel_tx, recorder)
        }
        SampleFormat::I16 => {
            build_typed::<i16>(&device, &config, engine, ring_rx, tel_tx, recorder)
        }
        SampleFormat::I32 => {
            build_typed::<i32>(&device, &config, engine, ring_rx, tel_tx, recorder)
        }
        SampleFormat::I64 => {
            build_typed::<i64>(&device, &config, engine, ring_rx, tel_tx, recorder)
        }
        SampleFormat::U8 => build_typed::<u8>(&device, &config, engine, ring_rx, tel_tx, recorder),
        SampleFormat::U16 => {
            build_typed::<u16>(&device, &config, engine, ring_rx, tel_tx, recorder)
        }
        SampleFormat::U32 => {
            build_typed::<u32>(&device, &config, engine, ring_rx, tel_tx, recorder)
        }
        SampleFormat::U64 => {
            build_typed::<u64>(&device, &config, engine, ring_rx, tel_tx, recorder)
        }
        SampleFormat::I8 => build_typed::<i8>(&device, &config, engine, ring_rx, tel_tx, recorder),
        _ => return Err(format!("unsupported output format {format:?}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    let buffer_size = match config.buffer_size {
        BufferSize::Fixed(n) => n,
        BufferSize::Default => 0,
    };
    Ok((
        stream,
        StartInfo {
            fwd_tx,
            sample_rate,
            device_name,
            buffer_size,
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
    // Prefer ALSA "default" (PipeWire/PulseAudio plugin) over a raw hw
    // device: hw devices are exclusive and busy-poll under cpal.
    if let Ok(mut it) = host.output_devices() {
        if let Some(d) = it.find(|d| d.name().map(|n| n == "default").unwrap_or(false)) {
            return Some(d);
        }
    }
    host.default_output_device()
}
