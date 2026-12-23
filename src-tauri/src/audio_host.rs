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
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};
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
    Snapshot {
        buf: Box<Project>,
        reply: mpsc::Sender<Project>,
    },
    PadBuffer {
        pad: usize,
        reply: mpsc::Sender<Option<Arc<Vec<f32>>>>,
    },
    LooperData {
        track: usize,
        buf: Vec<f32>,
        reply: mpsc::Sender<Option<(Vec<f32>, f32)>>,
    },
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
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
        self.active.store(false, Ordering::Release);
        let mut b = lock(&self.buf);
        b.clear();
        // 120 s cap at up to 192 kHz stereo. `reserve` may allocate here only
        // (host/UI thread); the audio callback only appends within capacity.
        let frames = if sample_rate.is_finite() && sample_rate > 0.0 {
            (sample_rate as usize).min(192_000) * 2 * 120
        } else {
            0
        };
        let extra = frames.saturating_sub(b.capacity());
        b.reserve(extra);
        self.active.store(true, Ordering::Release);
    }
    pub fn stop_take(&self) -> Vec<f32> {
        self.active.store(false, Ordering::Release);
        std::mem::take(&mut *lock(&self.buf))
    }
    pub fn is_recording(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }
}

enum HostCtl {
    Start {
        settings: AudioSettings,
        telemetry: rtrb::Producer<TelemetryFrame>,
        reply: mpsc::Sender<Result<StartInfo, String>>,
    },
    Stop {
        reply: mpsc::Sender<()>,
    },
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
    stream_errors: Arc<AtomicU64>,
}

impl AudioHostHandle {
    pub fn spawn() -> Result<Arc<Self>, String> {
        let (ctl_tx, ctl_rx) = mpsc::channel::<HostCtl>();
        let recorder = Arc::new(MasterRecorder::new());
        let rec_host = recorder.clone();
        let stream_errors = Arc::new(AtomicU64::new(0));
        let errors_host = stream_errors.clone();
        std::thread::Builder::new()
            .name("audio-host".into())
            .spawn(move || host_thread(ctl_rx, rec_host, errors_host))
            .map_err(|e| format!("spawn audio-host thread: {e}"))?;
        Ok(Arc::new(Self {
            ctl_tx,
            inner: Mutex::new(HandleInner {
                fwd_tx: None,
                sample_rate: 48000.0,
                device_name: String::new(),
                buffer_size: 1024,
            }),
            recorder,
            stream_errors,
        }))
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
        let mut g = lock(&self.inner);
        g.fwd_tx = Some(info.fwd_tx);
        g.sample_rate = info.sample_rate;
        g.device_name = info.device_name;
        g.buffer_size = info.buffer_size;
        Ok(())
    }
    pub fn stop(&self) {
        let (reply, rx) = mpsc::channel();
        let stopped = self
            .ctl_tx
            .send(HostCtl::Stop { reply })
            .map_err(|_| "audio-host thread gone".to_string())
            .and_then(|_| {
                rx.recv_timeout(std::time::Duration::from_secs(2))
                    .map_err(|_| "audio-host stop timeout".to_string())
            });
        if let Err(e) = stopped {
            eprintln!("[audio] {e}");
        }
        lock(&self.inner).fwd_tx = None;
    }
    pub fn is_running(&self) -> bool {
        lock(&self.inner).fwd_tx.is_some()
    }
    pub fn sample_rate(&self) -> f32 {
        lock(&self.inner).sample_rate
    }
    pub fn buffer_size(&self) -> u32 {
        lock(&self.inner).buffer_size
    }
    pub fn device_name(&self) -> String {
        lock(&self.inner).device_name.clone()
    }
    pub fn stream_errors(&self) -> u64 {
        self.stream_errors.load(Ordering::Relaxed)
    }
    fn fwd(&self) -> Option<mpsc::Sender<EngineRequest>> {
        lock(&self.inner).fwd_tx.clone()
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
        // Preallocate the canonical project snapshot shape outside the audio
        // callback so filling it is allocation-free in the RT path.
        let mut buf = Project {
            params: Vec::with_capacity(protocol::PARAM_COUNT),
            ..Project::default()
        };
        buf.channel_sources.reserve(8);
        buf.channel_muted = Vec::with_capacity(8);
        buf.channel_solo = Vec::with_capacity(8);
        buf.sample_names = (0..16).map(|_| String::with_capacity(512)).collect();
        buf.pad_params = (0..16).map(|_| Vec::with_capacity(18)).collect();
        self.request(move |reply| EngineRequest::Snapshot {
            buf: Box::new(buf),
            reply,
        })
    }
    pub fn pad_buffer(&self, pad: usize) -> Result<Option<Arc<Vec<f32>>>, String> {
        self.request(|reply| EngineRequest::PadBuffer { pad, reply })
    }
    pub fn looper_track_data(&self, track: usize) -> Result<Option<(Vec<f32>, f32)>, String> {
        // Preallocate the maximum 4-bar loop at the current rate so the audio
        // callback can copy into it without allocating.
        let cap = ((16.0 * self.sample_rate()).max(0.0) as usize)
            .saturating_mul(2)
            .max(1024);
        let buf = Vec::with_capacity(cap);
        self.request(move |reply| EngineRequest::LooperData { track, buf, reply })
    }
    pub fn apply_project(&self, p: Project) {
        self.send_request(EngineRequest::ApplyProject(Box::new(p)));
    }
}

fn host_thread(
    ctl_rx: mpsc::Receiver<HostCtl>,
    recorder: Arc<MasterRecorder>,
    errors: Arc<AtomicU64>,
) {
    // Held purely for drop timing: stream lives here until Stop/restart.
    let mut _live: Option<cpal::Stream> = None;
    while let Ok(msg) = ctl_rx.recv() {
        match msg {
            HostCtl::Stop { reply } => {
                _live = None;
                let _ = reply.send(());
            }
            HostCtl::Start {
                settings,
                telemetry,
                reply,
            } => {
                _live = None;
                let out = build_stream(settings, telemetry, recorder.clone(), errors.clone());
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

fn pick_buffer_size(want: u32, floor: u32, min: u32, max: u32) -> u32 {
    let lower = min.max(32);
    let upper = max.max(lower);
    want.max(floor).max(lower).min(upper)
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
        let (rmin, rmax) = (r.min_sample_rate().0, r.max_sample_rate().0);
        let (mn, mx) = (rmin.min(rmax), rmin.max(rmax));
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
        cfg.sample_rate = cpal::SampleRate(want_sr.max(1));
        cfg.buffer_size = if want_buf == 0 {
            BufferSize::Default
        } else {
            BufferSize::Fixed(want_buf.clamp(64, 8192))
        };
        return Ok((cfg, fmt));
    };
    let format = range.sample_format();
    let (rmin, rmax) = (range.min_sample_rate().0, range.max_sample_rate().0);
    let (lo_sr, hi_sr) = (rmin.min(rmax), rmin.max(rmax));
    let sr = want_sr.clamp(lo_sr, hi_sr);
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
            BufferSize::Fixed(pick_buffer_size(want_buf, floor, *min, *max))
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
    errors: Arc<AtomicU64>,
) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + cpal::FromSample<f32> + Copy + Default,
{
    let channels = config.channels as usize;
    if channels == 0 {
        return Err("output config has 0 channels".into());
    }
    if config.sample_rate.0 == 0 {
        return Err("output config has sample rate 0".into());
    }
    let sample_rate = config.sample_rate.0 as f32;
    let mut scratch: Vec<f32> = vec![0.0; 65536];
    let mut err_count: u32 = 0;
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _info| {
                let t0 = Instant::now();
                // Bounded work per callback: a burst of UI/MIDI traffic cannot
                // starve the render loop; remaining requests drain next block.
                for _ in 0..256 {
                    let Ok(req) = ring_rx.pop() else {
                        break;
                    };
                    match req {
                        EngineRequest::Cmd(cmd) => engine.handle_command(&cmd),
                        EngineRequest::ApplyProject(p) => engine.apply_project(&p),
                        EngineRequest::Snapshot { mut buf, reply } => {
                            engine.fill_snapshot(&mut buf);
                            let _ = reply.send(*buf);
                        }
                        EngineRequest::PadBuffer { pad, reply } => {
                            let _ = reply.send(engine.pad_buffer(pad));
                        }
                        EngineRequest::LooperData {
                            track,
                            mut buf,
                            reply,
                        } => {
                            let res = engine
                                .looper_track_into(track, &mut buf)
                                .map(|sr| (buf, sr));
                            let _ = reply.send(res);
                        }
                    }
                }
                let total_frames = data.len() / channels;
                if total_frames == 0 {
                    return;
                }
                // Process in scratch-sized chunks so oversized device buffers
                // are rendered completely instead of silently dropped.
                let max_frames = (scratch.len() / 2).max(1);
                let mut offset = 0usize;
                let mut rendered = 0usize;
                while offset < total_frames {
                    let frames = (total_frames - offset).min(max_frames);
                    let buf = &mut scratch[..frames * 2];
                    engine.process_block(buf);
                    if recorder.active.load(Ordering::Acquire) {
                        if let Ok(mut b) = recorder.buf.try_lock() {
                            let space = b.capacity().saturating_sub(b.len());
                            let n = buf.len().min(space);
                            if n > 0 {
                                b.extend_from_slice(&buf[..n]);
                            }
                        }
                    }
                    for i in 0..frames {
                        let out_i = (offset + i) * channels;
                        for ch in 0..channels {
                            data[out_i + ch] = T::from_sample(buf[i * 2 + ch.min(1)]);
                        }
                    }
                    rendered += frames;
                    offset += frames;
                }
                for x in &mut data[total_frames * channels..] {
                    *x = T::default();
                }
                let el = t0.elapsed().as_secs_f32();
                let block_dur = rendered as f32 / sample_rate.max(1.0);
                engine.set_cpu_load(if block_dur > 0.0 { el / block_dur } else { 0.0 });
                let _ = tel_tx.push(engine.telemetry());
            },
            move |e| {
                err_count += 1;
                let total = errors.fetch_add(1, Ordering::Relaxed) + 1;
                if err_count <= 3 || total.is_power_of_two() {
                    eprintln!("[audio] stream error ({total}): {e}");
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
    errors: Arc<AtomicU64>,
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
    let engine = dsp_engine::MasterEngine::new(sample_rate);
    let stream = match format {
        SampleFormat::F32 => build_typed::<f32>(
            &device,
            &config,
            engine,
            ring_rx,
            tel_tx,
            recorder,
            errors.clone(),
        ),
        SampleFormat::F64 => build_typed::<f64>(
            &device,
            &config,
            engine,
            ring_rx,
            tel_tx,
            recorder,
            errors.clone(),
        ),
        SampleFormat::I16 => build_typed::<i16>(
            &device,
            &config,
            engine,
            ring_rx,
            tel_tx,
            recorder,
            errors.clone(),
        ),
        SampleFormat::I32 => build_typed::<i32>(
            &device,
            &config,
            engine,
            ring_rx,
            tel_tx,
            recorder,
            errors.clone(),
        ),
        SampleFormat::I64 => build_typed::<i64>(
            &device,
            &config,
            engine,
            ring_rx,
            tel_tx,
            recorder,
            errors.clone(),
        ),
        SampleFormat::U8 => build_typed::<u8>(
            &device,
            &config,
            engine,
            ring_rx,
            tel_tx,
            recorder,
            errors.clone(),
        ),
        SampleFormat::U16 => build_typed::<u16>(
            &device,
            &config,
            engine,
            ring_rx,
            tel_tx,
            recorder,
            errors.clone(),
        ),
        SampleFormat::U32 => build_typed::<u32>(
            &device,
            &config,
            engine,
            ring_rx,
            tel_tx,
            recorder,
            errors.clone(),
        ),
        SampleFormat::U64 => build_typed::<u64>(
            &device,
            &config,
            engine,
            ring_rx,
            tel_tx,
            recorder,
            errors.clone(),
        ),
        SampleFormat::I8 => build_typed::<i8>(
            &device,
            &config,
            engine,
            ring_rx,
            tel_tx,
            recorder,
            errors.clone(),
        ),
        _ => return Err(format!("unsupported output format {format:?}")),
    }?;
    stream.play().map_err(|e| e.to_string())?;
    let (fwd_tx, fwd_rx) = mpsc::channel::<EngineRequest>();
    std::thread::Builder::new()
        .name("engine-forwarder".into())
        .spawn(move || {
            let mut ring_tx = ring_tx;
            while let Ok(mut pending) = fwd_rx.recv() {
                // Never drop the forwarder or a request when the ring is
                // transiently full: keep the request and retry with a bounded
                // spin/backoff until the audio callback frees space.
                let mut spins = 0u32;
                loop {
                    match ring_tx.push(pending) {
                        Ok(()) => break,
                        Err(rtrb::PushError::Full(req)) => {
                            pending = req;
                            spins = spins.wrapping_add(1);
                            if spins.is_multiple_of(256) {
                                std::thread::sleep(std::time::Duration::from_micros(200));
                            } else {
                                std::thread::yield_now();
                            }
                        }
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_buffer_size_handles_degenerate_ranges() {
        assert_eq!(pick_buffer_size(128, 1024, 256, 2048), 1024);
        assert_eq!(pick_buffer_size(4096, 512, 256, 2048), 2048);
        assert_eq!(pick_buffer_size(64, 32, 0, 0), 32);
        assert_eq!(pick_buffer_size(64, 32, 128, 64), 128);
        assert_eq!(pick_buffer_size(64, 32, 1024, 512), 1024);
    }

    #[test]
    fn recorder_start_stop_and_poison_recovery() {
        let rec = MasterRecorder::new();
        rec.start(48000.0);
        assert!(rec.is_recording());
        *lock(&rec.buf) = vec![0.25, -0.25];
        let _ = std::panic::catch_unwind(|| {
            let _guard = rec.buf.lock().unwrap();
            panic!("poison");
        });
        let taken = rec.stop_take();
        assert_eq!(taken, vec![0.25, -0.25]);
        assert!(!rec.is_recording());
        rec.start(f32::NAN);
        assert!(rec.is_recording());
        rec.stop_take();
    }
}
