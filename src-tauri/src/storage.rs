//! WAV I/O (hound), project bundles (.llproj folder: project.json + samples/ + loops/).
//! Runs on storage/IPC threads only — never the audio thread.

use protocol::Project;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

/// Load WAV -> stereo interleaved f32, sanitized and resampled to `target_sr`
/// with a band-limited Blackman-windowed sinc filter.
pub fn load_wav(path: &Path, target_sr: f32) -> Result<Arc<Vec<f32>>, String> {
    if !target_sr.is_finite() || target_sr <= 0.0 {
        return Err(format!("invalid target sample rate: {target_sr}"));
    }
    let mut r = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = r.spec();
    if spec.sample_rate == 0 {
        return Err("WAV has sample rate 0".into());
    }
    if spec.channels == 0 || spec.channels > 2 {
        return Err(format!(
            "unsupported WAV channel count {} (mono or stereo only)",
            spec.channels
        ));
    }
    if spec.bits_per_sample == 0 || spec.bits_per_sample > 32 {
        return Err(format!(
            "unsupported WAV bit depth {} (1..=32)",
            spec.bits_per_sample
        ));
    }
    let sr = spec.sample_rate as f32;
    let ch = spec.channels as usize;
    let mut mono = Vec::new();
    match spec.sample_format {
        hound::SampleFormat::Float => mono.extend(
            r.samples::<f32>()
                .map(|s| s.map_err(|e| e.to_string()))
                .collect::<Result<Vec<_>, _>>()?,
        ),
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample - 1)) as f32;
            mono.extend(
                r.samples::<i32>()
                    .map(|s| s.map(|v| v as f32 / max).map_err(|e| e.to_string()))
                    .collect::<Result<Vec<_>, _>>()?,
            )
        }
    }
    let frames = mono.len() / ch;
    if frames == 0 {
        return Err("WAV contains no audio frames".into());
    }
    let mut stereo = Vec::with_capacity(frames * 2);
    let rch = if ch > 1 { 1 } else { 0 };
    for i in 0..frames {
        stereo.push(mono[i * ch]);
        stereo.push(mono[i * ch + rch]);
    }
    for v in stereo.iter_mut() {
        *v = if v.is_finite() {
            v.clamp(-1.5, 1.5)
        } else {
            0.0
        };
    }
    Ok(Arc::new(resample(&stereo, sr, target_sr)))
}

pub fn resample(input: &[f32], from_sr: f32, to_sr: f32) -> Vec<f32> {
    let in_frames = input.len() / 2;
    if in_frames == 0 {
        return Vec::new();
    }
    if !from_sr.is_finite() || !to_sr.is_finite() || from_sr <= 0.0 || to_sr <= 0.0 {
        return input[..in_frames * 2].to_vec();
    }
    if (from_sr - to_sr).abs() < 0.5 {
        return input[..in_frames * 2].to_vec();
    }
    let out_frames =
        (((in_frames as f64) * (to_sr as f64) / (from_sr as f64)).floor() as usize).max(1);
    let ratio = from_sr as f64 / to_sr as f64;
    // Band-limit when downsampling to avoid aliasing; sinc cutoff scales with ratio.
    let cutoff = if to_sr < from_sr {
        (to_sr as f64 / from_sr as f64).min(1.0)
    } else {
        1.0
    };
    const HALF_TAPS: isize = 16;
    let pi = std::f64::consts::PI;
    let tau = std::f64::consts::TAU;
    let mut out = Vec::with_capacity(out_frames * 2);
    for i in 0..out_frames {
        let pos = i as f64 * ratio;
        let base = pos.floor() as isize;
        let frac = pos - base as f64;
        let mut sum_l = 0.0f64;
        let mut sum_r = 0.0f64;
        let mut wsum = 0.0f64;
        for k in -HALF_TAPS + 1..=HALF_TAPS {
            let x = k as f64 - frac;
            if x.abs() >= HALF_TAPS as f64 {
                continue;
            }
            let arg = x * cutoff;
            let sinc = if arg.abs() < 1e-12 {
                1.0
            } else {
                (pi * arg).sin() / (pi * arg)
            };
            let u = (x + HALF_TAPS as f64) / (2.0 * HALF_TAPS as f64);
            let win = 0.42 - 0.5 * (tau * u).cos() + 0.08 * (2.0 * tau * u).cos();
            let coeff = cutoff * sinc * win;
            let j = (base + k).clamp(0, in_frames as isize - 1) as usize;
            sum_l += input[j * 2] as f64 * coeff;
            sum_r += input[j * 2 + 1] as f64 * coeff;
            wsum += coeff;
        }
        if wsum.abs() > 1e-12 {
            sum_l /= wsum;
            sum_r /= wsum;
        }
        out.push((sum_l as f32).clamp(-1.5, 1.5));
        out.push((sum_r as f32).clamp(-1.5, 1.5));
    }
    out
}

pub fn write_wav(path: &Path, data: &[f32], sample_rate: u32) -> Result<(), String> {
    if sample_rate == 0 {
        return Err("cannot write WAV with sample rate 0".into());
    }
    if data.is_empty() {
        return Err("no audio data to write".into());
    }
    if !data.len().is_multiple_of(2) {
        return Err(format!(
            "stereo audio data has odd sample count ({})",
            data.len()
        ));
    }
    if let Some(p) = path.parent() {
        std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    // 32-bit IEEE float PCM: bit-transparent relative to the engine's f32
    // master bus (no integer quantization/dither step).
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    for s in data {
        let v = if s.is_finite() { *s } else { 0.0 };
        w.write_sample(v).map_err(|e| e.to_string())?;
    }
    w.finalize().map_err(|e| e.to_string())
}

/// min/max peak pairs (2*n values) for the waveform canvas — never ship raw audio over IPC.
pub fn peaks(data: &[f32], n: usize) -> Vec<f32> {
    let frames = data.len() / 2;
    if frames == 0 || n == 0 || n > 4096 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(n * 2);
    for i in 0..n {
        let start = i * frames / n;
        let end = ((i + 1) * frames / n).max(start + 1).min(frames);
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for f in start..end {
            for &v in &data[f * 2..f * 2 + 2] {
                if v.is_finite() {
                    lo = lo.min(v);
                    hi = hi.max(v);
                }
            }
        }
        if !lo.is_finite() || !hi.is_finite() {
            lo = 0.0;
            hi = 0.0;
        }
        out.push(lo);
        out.push(hi);
    }
    out
}

/// A sample name from a project file must be a single plain filename inside samples/.
fn validate_sample_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Ok(());
    }
    if name.contains('/') || name.contains('\\') || name.contains('\0') {
        return Err(format!("unsafe sample filename {name:?}"));
    }
    let mut comps = Path::new(name).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => Ok(()),
        _ => Err(format!("unsafe sample filename {name:?}")),
    }
}

pub fn save_project(
    dir: &Path,
    project: &Project,
    samples: &[(usize, Arc<Vec<f32>>, String)],
    sr: u32,
) -> Result<(), String> {
    let samples_dir = dir.join("samples");
    std::fs::create_dir_all(&samples_dir).map_err(|e| e.to_string())?;
    let mut p = project.clone();
    for (pad, data, name) in samples {
        if data.is_empty() {
            continue;
        }
        let fname = if name.is_empty() {
            format!("pad{}.wav", pad.saturating_add(1))
        } else {
            validate_sample_name(name)?;
            name.clone()
        };
        let target = samples_dir.join(&fname);
        if target.parent() != Some(samples_dir.as_path()) {
            return Err(format!("unsafe sample filename {fname:?}"));
        }
        write_wav(&target, data, sr)?;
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
    for name in &p.sample_names {
        validate_sample_name(name)?;
    }
    Ok((
        p,
        f.parent()
            .map(|x| x.to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".")),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "noizmaker-storage-{}-{}-{}",
            std::process::id(),
            tag,
            n
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn write_raw_wav(path: &Path, spec: hound::WavSpec, samples: &[f32]) {
        let mut w = hound::WavWriter::create(path, spec).expect("wav writer");
        for &s in samples {
            w.write_sample(s).expect("write sample");
        }
        w.finalize().expect("finalize");
    }

    #[test]
    fn resample_always_emits_at_least_one_frame_and_handles_invalid_rates() {
        let input = vec![0.25f32; 4];
        let out = resample(&input, 48000.0, 1.0);
        assert_eq!(out.len(), 2);
        assert_eq!(resample(&[], 48000.0, 48000.0), Vec::<f32>::new());
        assert_eq!(resample(&input, 0.0, 48000.0), input);
        assert_eq!(resample(&input, 48000.0, f32::NAN), input);
        // Odd trailing sample is dropped from the resampled result.
        let odd = vec![0.1f32, 0.2, 0.3];
        assert_eq!(resample(&odd, 48000.0, 48000.0), vec![0.1, 0.2]);
    }

    #[test]
    fn load_wav_resamples_and_duplicates_mono_to_stereo() {
        let dir = temp_dir("mono");
        let path = dir.join("mono.wav");
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 24000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&path, spec).expect("wav writer");
        for _ in 0..100 {
            w.write_sample(16384i16).expect("sample");
        }
        w.finalize().expect("finalize");
        let data = load_wav(&path, 48000.0).expect("load");
        assert_eq!(data.len(), 400);
        assert!((data[0] - data[1]).abs() < 1e-6);
        assert!((data[0] - 0.5).abs() < 0.05);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn load_wav_rejects_unsupported_channel_counts_and_empty_files() {
        let dir = temp_dir("reject");
        let four = dir.join("four.wav");
        let spec = hound::WavSpec {
            channels: 4,
            sample_rate: 48000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&four, spec).expect("wav writer");
        for _ in 0..16 {
            w.write_sample(0i16).expect("sample");
        }
        w.finalize().expect("finalize");
        let err = load_wav(&four, 48000.0).expect_err("4 channels rejected");
        assert!(err.contains("channel"));

        let empty = dir.join("empty.wav");
        write_raw_wav(
            &empty,
            hound::WavSpec {
                channels: 2,
                sample_rate: 48000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
            &[],
        );
        assert!(load_wav(&empty, 48000.0).is_err());
        assert!(load_wav(&four, 0.0).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn wav_float_roundtrip_is_bit_transparent() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("tone.wav");
        let input = vec![1.0123f32, -0.98765, 0.5, -0.5, 0.0, 0.254321];
        write_wav(&path, &input, 48000).expect("write");
        let data = load_wav(&path, 48000.0).expect("load");
        assert_eq!(data.len(), input.len());
        for (got, want) in data.iter().zip(input.iter()) {
            assert!((got - want).abs() < 1e-7, "got {got}, want {want}");
        }
        assert!(write_wav(&path, &[0.1, 0.2, 0.3], 48000).is_err());
        assert!(write_wav(&path, &[], 48000).is_err());
        assert!(write_wav(&path, &[0.1, 0.2], 0).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn peaks_are_signed_stereo_min_max() {
        let data = [0.25f32, -0.75, -0.5, 0.5, 0.1, -0.2, 0.9, -0.9];
        let p = peaks(&data, 2);
        assert_eq!(p.len(), 4);
        assert!(p[0] <= -0.75 && p[1] >= 0.5);
        assert!(p[2] <= -0.9 && p[3] >= 0.9);
        assert!(peaks(&data, 0).is_empty());
        assert!(peaks(&data, 5000).is_empty());
    }

    #[test]
    fn save_project_rejects_path_traversal_and_load_validates_names() {
        let dir = temp_dir("project");
        let mut project = Project::default();
        project.sample_names[0] = "../escape.wav".into();
        let samples = vec![(
            0usize,
            Arc::new(vec![0.5f32; 4]),
            "../escape.wav".to_string(),
        )];
        let err = save_project(&dir, &project, &samples, 48000).expect_err("traversal rejected");
        assert!(err.contains("unsafe"));
        assert!(!dir.join("..").join("escape.wav").exists());

        let bad = dir.join("project.json");
        std::fs::write(&bad, serde_json::to_string(&project).expect("json")).expect("write");
        let err = load_project(&dir).expect_err("unsafe name rejected");
        assert!(err.contains("unsafe"));

        let mut ok = Project::default();
        ok.sample_names[0] = "pad1.wav".into();
        save_project(&dir, &ok, &samples[..0], 48000).expect("save empty");
        let (loaded, base) = load_project(&dir).expect("load");
        assert_eq!(base, dir);
        assert_eq!(loaded.sample_names[0], "pad1.wav");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn save_project_uses_default_name_and_skips_empty_samples() {
        let dir = temp_dir("defaultname");
        let project = Project {
            sample_names: vec![String::new(); 16],
            ..Project::default()
        };
        let samples = vec![
            (0usize, Arc::new(vec![0.25f32; 4]), String::new()),
            (15usize, Arc::new(Vec::new()), String::new()),
        ];
        save_project(&dir, &project, &samples, 48000).expect("save");
        assert!(dir.join("samples").join("pad1.wav").is_file());
        assert!(!dir.join("samples").join("pad16.wav").exists());
        let (loaded, _) = load_project(&dir).expect("load");
        assert_eq!(loaded.sample_names[0], "pad1.wav");
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn resampler_band_limits_and_preserves_level() {
        // 48k -> 96k upsampling a 1 kHz sine preserves amplitude and doubles length.
        let sr = 48000.0f32;
        let frames = 4800usize;
        let mut input = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let v = (i as f32 * 2.0 * std::f32::consts::PI * 1000.0 / sr).sin() * 0.5;
            input.push(v);
            input.push(v);
        }
        let up = resample(&input, 48000.0, 96000.0);
        assert_eq!(up.len() / 2, frames * 2);
        let mid_rms = |data: &[f32]| -> f32 {
            let n = data.len() / 2;
            let start = n / 4;
            let end = n * 3 / 4;
            let mut sum = 0.0f64;
            for i in start..end {
                let v = data[i * 2] as f64;
                sum += v * v;
            }
            (sum / (end - start) as f64).sqrt() as f32
        };
        let orig = mid_rms(&input);
        let res = mid_rms(&up);
        assert!((orig - 0.3535).abs() < 0.01);
        assert!((res - orig).abs() < 0.03, "orig {orig}, resampled {res}");

        // 96k -> 48k a 30 kHz tone (above new Nyquist) is strongly attenuated.
        let sr_hi = 96000.0f32;
        let frames_hi = 9600usize;
        let mut hi = Vec::with_capacity(frames_hi * 2);
        for i in 0..frames_hi {
            let v = (i as f32 * 2.0 * std::f32::consts::PI * 30000.0 / sr_hi).sin() * 0.5;
            hi.push(v);
            hi.push(v);
        }
        let down = resample(&hi, 96000.0, 48000.0);
        assert_eq!(down.len() / 2, frames_hi / 2);
        let rms = mid_rms(&down);
        assert!(rms < 0.05, "aliased high tone survived: rms {rms}");
    }
}
