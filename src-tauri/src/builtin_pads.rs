//! Built-in factory pads: synthesized one-shots loaded into all 16 sampler
//! pads at engine start, so pads (UI + hardware) always make sound without a
//! sample file. User-loaded WAVs replace pads individually afterwards.
use protocol::AudioCommand;
use std::sync::Arc;

pub const PAD_NAMES: [&str; 16] = [
    "Kick", "Snare", "Hat", "Clap", "Perc 1", "Perc 2", "Tom", "Shaker", "FX 1", "FX 2", "Bass",
    "Lead", "Chord", "Noise", "Pluck", "Fill",
];

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

fn frames(dur: f32, sr: f32) -> usize {
    ((dur * sr) as usize).max(1)
}

/// Render one pad as interleaved stereo f32 at `sr`. Deterministic (seeded).
fn render(pad: usize, sr: f32) -> Vec<f32> {
    let mut rng = Rng(0x2545_F491 ^ (pad as u32).wrapping_mul(0x9E37_79B9).max(1));
    let tau = std::f32::consts::TAU;
    let mut lp = 0.0f32; // one-pole lowpass state for noise body
    let mut hp_prev = 0.0f32;
    let mut out: Vec<f32> = Vec::new();
    let mut push = |out: &mut Vec<f32>, l: f32, r: f32| {
        out.push(l);
        out.push(r);
    };
    match pad {
        0 => {
            // Kick: sine pitch drop 150->48 Hz, exp decay
            let n = frames(0.45, sr);
            let (mut ph, mut f) = (0.0f32, 150.0f32);
            for i in 0..n {
                let t = i as f32 / sr;
                f = 48.0 + 102.0 * (-t * 28.0).exp();
                ph += f / sr;
                let env = (-t * 9.0).exp();
                let click = if i < 40 {
                    (1.0 - i as f32 / 40.0) * 0.3
                } else {
                    0.0
                };
                let v = (ph * tau).sin() * env * 0.95 + click * rng.next();
                push(&mut out, v, v);
            }
        }
        1 => {
            // Snare: noise snap + 185 Hz body
            let n = frames(0.28, sr);
            let (mut ph, mut s) = (0.0f32, 0.0f32);
            for i in 0..n {
                let t = i as f32 / sr;
                ph += 185.0 / sr;
                let nz = rng.next();
                s = 0.55 * s + 0.45 * nz;
                let env = (-t * 16.0).exp();
                let v = (s * 0.8 + (ph * tau).sin() * 0.45) * env;
                push(&mut out, v, v * 0.98);
            }
        }
        2 => {
            // Closed hat: highpassed noise, 60 ms
            let n = frames(0.07, sr);
            let env_t = 55.0;
            for i in 0..n {
                let t = i as f32 / sr;
                let nz = rng.next();
                let hp = nz - hp_prev;
                hp_prev = nz;
                let v = hp * (-t * env_t).exp() * 0.5;
                push(&mut out, v, v);
            }
        }
        3 => {
            // Clap: 3 noise bursts + tail
            let n = frames(0.35, sr);
            let mut s = 0.0f32;
            for i in 0..n {
                let t = i as f32 / sr;
                let nz = rng.next();
                let burst = [0.0f32, 0.012, 0.024]
                    .iter()
                    .any(|&b| t >= b && t < b + 0.008) as i32 as f32;
                s = 0.4 * s + 0.6 * nz;
                let env = burst.max((-t * 11.0).exp() * (if t > 0.024 { 0.8 } else { 0.15 }));
                let v = s * env * 0.7;
                push(&mut out, v, v);
            }
        }
        4 => {
            // Perc 1: sine blip 820->420
            let n = frames(0.12, sr);
            let (mut ph, mut f) = (0.0f32, 820.0f32);
            for i in 0..n {
                let t = i as f32 / sr;
                f = 420.0 + 400.0 * (-t * 30.0).exp();
                ph += f / sr;
                let v = (ph * tau).sin() * (-t * 22.0).exp() * 0.7;
                push(&mut out, v, v);
            }
        }
        5 => {
            // Perc 2: short square-ish blip
            let n = frames(0.09, sr);
            let (mut ph, mut f) = (0.0f32, 1250.0f32);
            for i in 0..n {
                let t = i as f32 / sr;
                f = 700.0 + 550.0 * (-t * 35.0).exp();
                ph += f / sr;
                let sq = if (ph % 1.0) < 0.5 { 1.0 } else { -1.0 };
                let v = sq * (-t * 26.0).exp() * 0.35;
                push(&mut out, v, v);
            }
        }
        6 => {
            // Tom: sine 190->95
            let n = frames(0.35, sr);
            let (mut ph, mut f) = (0.0f32, 190.0f32);
            for i in 0..n {
                let t = i as f32 / sr;
                f = 95.0 + 95.0 * (-t * 12.0).exp();
                ph += f / sr;
                let v = (ph * tau).sin() * (-t * 7.0).exp() * 0.85;
                push(&mut out, v, v);
            }
        }
        7 => {
            // Shaker: bandpassed noise swells
            let n = frames(0.22, sr);
            let mut s = 0.0f32;
            for i in 0..n {
                let t = i as f32 / sr;
                let nz = rng.next();
                s = 0.75 * s + 0.25 * nz;
                let env = (t / 0.22).min(1.0) * (-t * 10.0).exp();
                let v = (nz - s) * env * 0.8;
                push(&mut out, v, v * 0.92);
            }
        }
        8 => {
            // FX 1: saw sweep up
            let n = frames(0.55, sr);
            let (mut ph, mut f) = (0.0f32, 180.0f32);
            for i in 0..n {
                let t = i as f32 / sr;
                f = 180.0 * (10.0f32).powf(t * 1.9);
                ph += f / sr;
                let saw = 2.0 * (ph % 1.0) - 1.0;
                let env = (-t * 2.2).exp() * (t * 30.0).min(1.0);
                let v = saw * env * 0.4;
                push(&mut out, v, v);
            }
        }
        9 => {
            // FX 2: sine sweep down with vibrato-ish wobble
            let n = frames(0.55, sr);
            let (mut ph, mut f) = (0.0f32, 3200.0f32);
            for i in 0..n {
                let t = i as f32 / sr;
                f = 3200.0 * (1.0 / 16.0f32).powf(t / 0.55);
                ph += f / sr;
                let v = (ph * tau).sin() * (-t * 3.0).exp() * (t * 40.0).min(1.0) * 0.55;
                push(&mut out, v, v);
            }
        }
        10 => {
            // Bass: A1 saw through one-pole lowpass
            let n = frames(0.5, sr);
            let (mut ph, mut s) = (0.0f32, 0.0f32);
            for i in 0..n {
                let t = i as f32 / sr;
                ph += 55.0 / sr;
                let saw = 2.0 * (ph % 1.0) - 1.0;
                s = 0.82 * s + 0.18 * saw;
                let v = s * (-t * 4.5).exp() * 0.9;
                push(&mut out, v, v);
            }
        }
        11 => {
            // Lead: A4 saw pluck
            let n = frames(0.4, sr);
            let (mut ph, mut s) = (0.0f32, 0.0f32);
            for i in 0..n {
                let t = i as f32 / sr;
                ph += 440.0 / sr;
                let saw = 2.0 * (ph % 1.0) - 1.0;
                s = 0.6 * s + 0.4 * saw;
                let v = s * (-t * 5.5).exp() * 0.6;
                push(&mut out, v, v);
            }
        }
        12 => {
            // Chord: C4+E4+G4 soft sines
            let n = frames(0.8, sr);
            let freqs = [261.63f32, 329.63, 392.0];
            let mut phs = [0.0f32; 3];
            for i in 0..n {
                let t = i as f32 / sr;
                let mut v = 0.0f32;
                for (k, &fr) in freqs.iter().enumerate() {
                    phs[k] += fr / sr;
                    v += (phs[k] * tau).sin() * 0.22;
                }
                let env = (t * 8.0).min(1.0) * (-t * 2.0).exp();
                let v = v * env;
                push(&mut out, v, v * 0.97);
            }
        }
        13 => {
            // Noise burst
            let n = frames(0.3, sr);
            for i in 0..n {
                let t = i as f32 / sr;
                let v = rng.next() * (-t * 6.0).exp() * 0.55;
                push(&mut out, v, v);
            }
        }
        14 => {
            // Pluck: E5 triangle-ish
            let n = frames(0.25, sr);
            let mut ph = 0.0f32;
            for i in 0..n {
                let t = i as f32 / sr;
                ph += 659.25 / sr;
                let x = ph % 1.0;
                let tri = if x < 0.5 {
                    4.0 * x - 1.0
                } else {
                    3.0 - 4.0 * x
                };
                let v = tri * (-t * 10.0).exp() * 0.55;
                push(&mut out, v, v);
            }
        }
        _ => {
            // Fill: accelerating noise + tone ticks
            let n = frames(0.6, sr);
            let mut tick = 0usize;
            let mut s = 0.0f32;
            for i in 0..n {
                let t = i as f32 / sr;
                let nz = rng.next();
                s = 0.5 * s + 0.5 * nz;
                let rate = 6.0 + t * 40.0; // hits/sec accelerates
                let idx = (t * rate) as usize;
                let hit = if idx != tick {
                    tick = idx;
                    1.0
                } else {
                    0.4
                };
                let tone = ((t * 30.0).fract()).sin() * 0.3;
                let env = (t * 6.0).min(1.0) * (-((t - 0.45).max(0.0)) * 8.0).exp();
                let v = (s * 0.7 * hit + tone) * env * 0.6;
                push(&mut out, v, v);
            }
        }
    }
    let _ = lp;
    out
}

/// Load factory one-shots into every pad at the engine's current sample
/// rate; returns pad names to record in host state.
pub fn load_builtin_pads(host: &crate::audio_host::AudioHostHandle, names: &mut Vec<String>) {
    let sr = host.sample_rate();
    if sr <= 0.0 || !host.is_running() {
        return;
    }
    for pad in 0..16 {
        let data = Arc::new(render(pad, sr));
        host.send_cmd(AudioCommand::LoadSample {
            pad,
            data,
            name: PAD_NAMES[pad].to_string(),
            choke_group: 0,
        });
        if pad < names.len() {
            names[pad] = PAD_NAMES[pad].to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_pads_render_non_silent() {
        for pad in 0..16 {
            let b = render(pad, 48000.0);
            assert!(b.len() >= 2, "pad {pad} empty");
            assert!(b.iter().any(|&v| v.abs() > 0.01), "pad {pad} silent");
            assert!(b.iter().all(|v| v.is_finite()), "pad {pad} non-finite");
        }
    }
    #[test]
    fn pads_sound_through_engine() {
        use protocol::AudioCommand;
        let mut e = dsp_engine::MasterEngine::new(48000.0);
        for pad in 0..16 {
            e.handle_command(&AudioCommand::LoadSample {
                pad,
                data: Arc::new(render(pad, 48000.0)),
                name: PAD_NAMES[pad].into(),
                choke_group: 0,
            });
            e.handle_command(&AudioCommand::TriggerPad { pad, velocity: 110 });
            let mut buf = vec![0f32; 512 * 2];
            let mut peak = 0.0f32;
            for _ in 0..24 {
                e.process_block(&mut buf);
                for &v in &buf {
                    peak = peak.max(v.abs());
                }
            }
            assert!(
                peak > 0.02,
                "pad {pad} produced no audible output through engine (peak={peak})"
            );
            e.handle_command(&AudioCommand::ReleasePad { pad });
        }
    }
    #[test]
    fn deterministic_and_rate_scaled() {
        let a = render(0, 44100.0);
        let b = render(0, 44100.0);
        assert_eq!(a, b);
        let c = render(0, 48000.0);
        assert!(c.len() > a.len());
    }
}
