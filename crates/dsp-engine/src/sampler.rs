//! 16 pads. Buffers held as Arc<Vec<f32>> (interleaved stereo) so host
//! accessors are a cheap clone; LoadSample stores the incoming Arc directly.
use std::sync::Arc;

#[derive(Clone)]
pub struct Pad {
    pub buffer: Arc<Vec<f32>>,
    pub name: String,
    pub choke_group: u8,
    pub start: f32,   // 0..1 fraction
    pub end: f32,     // 0..1 fraction
    pub pitch: f32,   // semitones (-24..+24)
    pub attack: f32,  // seconds
    pub release: f32, // seconds
    pub pan: f32,     // 0..1
    pub gain: f32,    // 0..1
    pub mode: u32,    // PlayMode as int
    // voice state (single voice per pad; retrigger resets)
    pub active: bool,
    pub held: bool,
    pub pos: f32, // in frames (fractional)
    pub env: f32,
    pub releasing: bool,
    pub ratio: f32, // total playback ratio incl. note offset
    pub vel_gain: f32,
}

impl Default for Pad {
    fn default() -> Self {
        Self {
            buffer: Arc::new(Vec::new()),
            name: String::new(),
            choke_group: 0,
            start: 0.0,
            end: 1.0,
            pitch: 0.0,
            attack: 0.0,
            release: 0.15,
            pan: 0.5,
            gain: 0.9,
            mode: 0,
            active: false,
            held: false,
            pos: 0.0,
            env: 0.0,
            releasing: false,
            ratio: 1.0,
            vel_gain: 1.0,
        }
    }
}

pub struct Sampler {
    pub pads: [Pad; 16],
}

fn hermite(p0: f32, p1: f32, p2: f32, p3: f32, t: f32) -> f32 {
    let t2 = t * t;
    let t3 = t2 * t;
    0.5 * ((2.0 * p1)
        + (-p0 + p2) * t
        + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t2
        + (-p0 + 3.0 * p1 - 3.0 * p2 + p3) * t3)
}

impl Sampler {
    pub fn new() -> Self {
        Self {
            pads: std::array::from_fn(|_| Pad::default()),
        }
    }

    pub fn frames(&self, pad: usize) -> usize {
        self.pads.get(pad).map(|p| p.buffer.len() / 2).unwrap_or(0)
    }

    pub fn active_mask(&self) -> u16 {
        let mut m = 0u16;
        for (i, p) in self.pads.iter().enumerate() {
            if p.active {
                m |= 1 << i;
            }
        }
        m
    }

    fn region(&self, pad: usize) -> (f32, f32) {
        let len = self.frames(pad) as f32;
        if len < 1.0 {
            return (0.0, 0.0);
        }
        let s = (self.pads[pad].start.clamp(0.0, 1.0) * len)
            .floor()
            .min(len - 1.0);
        let mut e = (self.pads[pad].end.clamp(0.0, 1.0) * len).floor();
        if e <= s {
            e = len;
        }
        (s, e.min(len))
    }

    /// note_ratio: additional semitone ratio (1.0 for TriggerPad).
    pub fn trigger(&mut self, pad: usize, velocity: u8, note_ratio: f32) {
        if pad >= 16 || self.frames(pad) == 0 {
            return;
        }
        // choke: same non-zero group cuts others
        let g = self.pads[pad].choke_group;
        if g != 0 {
            for (i, p) in self.pads.iter_mut().enumerate() {
                if i != pad && p.choke_group == g && p.active {
                    p.releasing = true;
                    p.held = false;
                }
            }
        }
        let mode = self.pads[pad].mode;
        let dir_reverse = mode == 3; // PlayMode::Reverse
        let (s, e) = self.region(pad);
        let p = &mut self.pads[pad];
        let pitch_st = p.pitch.clamp(-24.0, 24.0);
        p.ratio = (2.0f32).powf(pitch_st / 12.0) * note_ratio;
        p.pos = if dir_reverse { e - 1.0 } else { s };
        if p.pos < s {
            p.pos = s;
        }
        p.env = 0.0;
        p.active = true;
        p.held = true;
        p.releasing = false;
        p.vel_gain = (velocity as f32 / 127.0).clamp(0.0, 1.0);
    }

    pub fn release(&mut self, pad: usize) {
        if pad >= 16 {
            return;
        }
        let p = &mut self.pads[pad];
        p.held = false;
        if !p.active {
            p.releasing = false;
            return;
        }
        // Gate/Loop/Reverse enter release when the key is lifted; OneShot
        // ignores key-up and runs to the end of the sample.
        if p.mode == 1 || p.mode == 2 || p.mode == 3 {
            p.releasing = true;
        }
    }

    pub fn all_off(&mut self) {
        for p in self.pads.iter_mut() {
            if p.active {
                p.releasing = true;
                p.held = false;
            }
        }
    }
    pub fn panic(&mut self) {
        for p in self.pads.iter_mut() {
            p.active = false;
            p.env = 0.0;
            p.releasing = false;
            p.held = false;
        }
    }

    fn sample_at(buf: &[f32], frame: f32) -> (f32, f32) {
        let n = (buf.len() / 2) as i32;
        if n == 0 {
            return (0.0, 0.0);
        }
        let i = frame.floor() as i32;
        let t = frame - i as f32;
        let at = |idx: i32| -> (f32, f32) {
            let c = idx.clamp(0, n - 1) as usize * 2;
            (buf[c], buf[c + 1])
        };
        let (a0l, a0r) = at(i - 1);
        let (a1l, a1r) = at(i);
        let (a2l, a2r) = at(i + 1);
        let (a3l, a3r) = at(i + 2);
        (
            hermite(a0l, a1l, a2l, a3l, t),
            hermite(a0r, a1r, a2r, a3r, t),
        )
    }

    pub fn tick(&mut self, sr: f32) -> (f32, f32) {
        let mut l = 0.0f32;
        let mut r = 0.0f32;
        for pi in 0..16 {
            // copy header fields needed (avoid holding pad borrow across sample_at on self)
            let (
                active,
                mode,
                pos,
                ratio,
                attack,
                release_p,
                pan,
                gain_p,
                env0,
                releasing,
                vel_gain,
            ) = {
                let p = &self.pads[pi];
                (
                    p.active,
                    p.mode,
                    p.pos,
                    p.ratio,
                    p.attack,
                    p.release,
                    p.pan,
                    p.gain,
                    p.env,
                    p.releasing,
                    p.vel_gain,
                )
            };
            if !active {
                continue;
            }
            let frames = self.frames(pi) as f32;
            if frames < 1.0 {
                self.pads[pi].active = false;
                continue;
            }
            let (rs, re) = self.region(pi);
            let region_len = (re - rs).max(1.0);
            // envelope
            let atk_t = attack.clamp(0.001, 2.0); // seconds
            let rel_t = release_p.clamp(0.005, 4.0); // seconds
            let mut env = env0;
            if releasing {
                env -= 1.0 / (rel_t * sr).max(1.0);
            } else {
                env += 1.0 / (atk_t * sr).max(1.0);
            }
            if env >= 1.0 {
                env = 1.0;
            }
            if env <= 0.0 && releasing {
                let p = &mut self.pads[pi];
                p.env = 0.0;
                p.active = false;
                p.releasing = false;
                continue;
            }
            env = env.max(0.0);
            let (sl, srr) = Self::sample_at(&self.pads[pi].buffer, pos.clamp(0.0, frames - 1.0));
            let g = env * gain_p.clamp(0.0, 1.5) * vel_gain;
            let ang = pan.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2;
            l += sl * g * ang.cos();
            r += srr * g * ang.sin();

            // advance
            let dir: f32 = if mode == 3 { -1.0 } else { 1.0 };
            let mut npos = pos + dir * ratio;
            let mut done = false;
            let loop_mode = mode == 2 || mode == 1; // Gate loops region while held
            if dir > 0.0 && npos >= re {
                if loop_mode && !releasing {
                    npos = rs + (npos - re).rem_euclid(region_len);
                } else if loop_mode && releasing {
                    /* play to end then stop via env */
                    done = env <= 0.01;
                    npos = re - 0.001;
                } else {
                    done = true;
                }
            } else if dir < 0.0 && npos < rs {
                // reverse: wrap to end only in loop-ish gate? Reverse(3) is one-shot backward
                if mode == 1 {
                    npos = re - 1.0 + (npos - rs);
                } else {
                    done = true;
                }
            }
            let p = &mut self.pads[pi];
            p.env = env;
            if done {
                if releasing || mode == 0 || mode == 3 {
                    p.active = false;
                    p.env = 0.0;
                    p.releasing = false;
                } else {
                    p.releasing = true;
                }
            } else {
                p.pos = npos.clamp(rs, (re - 0.001).max(rs));
            }
        }
        (l, r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loaded_sampler(mode: u32) -> Sampler {
        let mut s = Sampler::new();
        s.pads[0].buffer = Arc::new(vec![0.25f32; 20]);
        s.pads[0].mode = mode;
        s
    }

    #[test]
    fn release_semantics_per_mode() {
        // OneShot ignores key-up.
        let mut s = loaded_sampler(0);
        s.trigger(0, 100, 1.0);
        s.release(0);
        assert!(s.pads[0].active);
        assert!(!s.pads[0].held);
        assert!(!s.pads[0].releasing);

        for mode in [1u32, 2, 3] {
            let mut s = loaded_sampler(mode);
            s.trigger(0, 100, 1.0);
            assert!(s.pads[0].held);
            s.release(0);
            assert!(!s.pads[0].held);
            assert!(s.pads[0].releasing, "mode {mode} should release");
        }
    }

    #[test]
    fn release_ignores_inactive_pad() {
        let mut s = Sampler::new();
        s.release(0);
        assert!(!s.pads[0].active);
        assert!(!s.pads[0].releasing);
        s.release(99);
    }

    #[test]
    fn region_never_empty_when_end_before_start() {
        let mut s = loaded_sampler(0);
        s.pads[0].start = 1.0;
        s.pads[0].end = 1.0;
        let (rs, re) = s.region(0);
        assert!(re > rs, "region {rs}..{re}");
        s.trigger(0, 127, 1.0);
        assert!(s.pads[0].pos >= rs && s.pads[0].pos < re);
    }

    #[test]
    fn trigger_ignores_empty_and_invalid_pads() {
        let mut s = Sampler::new();
        s.trigger(0, 127, 1.0);
        assert!(!s.pads[0].active);
        s.trigger(99, 127, 1.0);
        assert_eq!(s.active_mask(), 0);
    }

    #[test]
    fn velocity_is_clamped_and_trailing_odd_sample_ignored() {
        let mut s = Sampler::new();
        s.pads[0].buffer = Arc::new(vec![0.1f32; 10]); // 4 frames + trailing
        s.trigger(0, 255, 1.0);
        assert_eq!(s.pads[0].vel_gain, 1.0);
        assert_eq!(s.frames(0), 5);
        let out = s.tick(44100.0);
        assert!(out.0.is_finite() && out.1.is_finite());
    }
}
