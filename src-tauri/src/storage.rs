//! WAV I/O (hound), project bundles (.llproj folder: project.json + samples/ + loops/).
//! Runs on storage/IPC threads only — never the audio thread.

use protocol::Project;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Load WAV -> stereo interleaved f32 resampled to `target_sr` (cubic Hermite).
pub fn load_wav(path: &Path, target_sr: f32) -> Result<Arc<Vec<f32>>, String> {
    let mut r = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = r.spec();
    let sr = spec.sample_rate as f32;
    let ch = spec.channels.max(1) as usize;
    let mut mono = Vec::new();
    match spec.sample_format {
        hound::SampleFormat::Float => mono.extend(
            r.samples::<f32>()
                .map(|s| s.map_err(|e| e.to_string()))
                .collect::<Result<Vec<_>, _>>()?,
        ),
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample.saturating_sub(1))) as f32;
            mono.extend(
                r.samples::<i32>()
                    .map(|s| s.map(|v| v as f32 / max).map_err(|e| e.to_string()))
                    .collect::<Result<Vec<_>, _>>()?,
            )
        }
    }
    let frames = mono.len() / ch;
    let mut stereo = Vec::with_capacity(frames * 2);
    let rch = if ch > 1 { 1 } else { 0 };
    for i in 0..frames {
        stereo.push(mono[i * ch]);
        stereo.push(mono[i * ch + rch]);
    }
    Ok(Arc::new(resample(&stereo, sr, target_sr)))
}

fn hermite(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * b)
        + (-a + c) * t
        + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
        + (-a + 3.0 * b - 3.0 * c + d) * t3)
}

pub fn resample(input: &[f32], from_sr: f32, to_sr: f32) -> Vec<f32> {
    if (from_sr - to_sr).abs() < 0.5 || input.is_empty() {
        return input.to_vec();
    }
    let in_frames = input.len() / 2;
    let out_frames = ((in_frames as f32) * to_sr / from_sr) as usize;
    let mut out = Vec::with_capacity(out_frames * 2);
    for i in 0..out_frames {
        let pos = i as f32 * from_sr / to_sr;
        let idx = pos.floor() as usize;
        let frac = pos - idx as f32;
        for c in 0..2 {
            let g = |k: isize| -> f32 {
                let j = (idx as isize + k).clamp(0, in_frames as isize - 1) as usize;
                input[j * 2 + c]
            };
            out.push(hermite(g(-1), g(0), g(1), g(2), frac).clamp(-1.5, 1.5));
        }
    }
    out
}

pub fn write_wav(path: &Path, data: &[f32], sample_rate: u32) -> Result<(), String> {
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    for s in data {
        let v = (s.clamp(-1.0, 1.0) * (i32::MAX as f32 / 512.0)) as i32; // 24-bit range scaled
        w.write_sample(v).map_err(|e| e.to_string())?;
    }
    w.finalize().map_err(|e| e.to_string())
}

/// min/max peak pairs (2*n values) for the waveform canvas — never ship raw audio over IPC.
pub fn peaks(data: &[f32], n: usize) -> Vec<f32> {
    let frames = data.len() / 2;
    if frames == 0 || n == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let start = i * frames / n;
        let end = ((i + 1) * frames / n).max(start + 1).min(frames);
        let (mut lo, mut hi) = (1f32, -1f32);
        for f in start..end {
            let v = data[f * 2].abs();
            lo = lo.min(v);
            hi = hi.max(v);
        }
        out.push(lo);
        out.push(hi);
    }
    out
}

pub fn save_project(
    dir: &Path,
    project: &Project,
    samples: &[(usize, Arc<Vec<f32>>, String)],
    sr: u32,
) -> Result<(), String> {
    std::fs::create_dir_all(dir.join("samples")).map_err(|e| e.to_string())?;
    let mut p = project.clone();
    for (pad, data, name) in samples {
        if data.is_empty() {
            continue;
        }
        let fname = if name.is_empty() {
            format!("pad{}.wav", pad + 1)
        } else {
            name.clone()
        };
        write_wav(&dir.join("samples").join(&fname), data, sr)?;
        if *pad < p.sample_names.len() {
            p.sample_names[*pad] = fname;
        }
    }
    let json = serde_json::to_string_pretty(&p).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("project.json"), json).map_err(|e| e.to_string())
}

pub fn load_project(dir: &Path) -> Result<(Project, PathBuf), String> {
    let f = if dir.is_dir() {
        dir.join("project.json")
    } else {
        dir.to_path_buf()
    };
    let text = std::fs::read_to_string(&f).map_err(|e| e.to_string())?;
    let p: Project = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok((
        p,
        f.parent()
            .map(|x| x.to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".")),
    ))
}
