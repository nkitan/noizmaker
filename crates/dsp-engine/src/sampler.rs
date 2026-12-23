//! 16-pad sampler. Buffers held as Arc<Vec<f32>> (interleaved stereo) so host
//! accessors are a cheap clone; LoadSample stores the incoming Arc directly.
//! Per-pad ADSR, TPT filter, loop/ping-pong/reverse modes, loop crossfade,
//! choke groups, fine tuning and velocity sensitivity. Allocation-free tick.
use std::sync::Arc;

#[derive(Clone)]
pub struct Pad {
    pub buffer: Arc<Vec<f32>>,
    pub name: Arc<str>,
    pub choke_group: u8,
    pub start: f32,   // 0..1 fraction
    pub end: f32,     // 0..1 fraction
    pub pitch: f32,   // semitones (-24..+24)
    pub attack: f32,  // seconds
    pub decay: f32,   // seconds
    pub sustain: f32, // 0..1
    pub release: f32, // seconds
    pub pan: f32,     // 0..1
    pub gain: f32,    // 0..1
    pub mode: u32,    // PlayMode as int (0..=4)
    pub loop_start: f32,
    pub loop_end: f32,
    pub crossfade: f32,
    pub fine_cents: f32,
    pub vel_sens: f32,
    pub filter_cutoff: f32,
    pub filter_reso: f32,
    // voice state (single voice per pad; retrigger resets)
    pub active: bool,
    pub held: bool,
    pub pos: f32, // in frames (fractional)
    pub env: f32,
    pub releasing: bool,
    pub stage: u8, // 0 idle 1 attack 2 decay 3 sustain 4 release
    pub dir: f32,  // +1 forward, -1 backward (reverse / ping-pong)
    pub ratio: f32,
    pub vel_gain: f32,
    pub svf: [[f32; 2]; 2],
}

impl Default for Pad {
    fn default() -> Self {
        Self {
            buffer: Arc::new(Vec::new()),
            name: Arc::from(""),
            choke_group: 0,
            start: 0.0,
            end: 1.0,
            pitch: 0.0,
            attack: 0.0,
            decay: 0.1,
            sustain: 1.0,
            release: 0.15,
            pan: 0.5,
            gain: 0.9,
            mode: 0,
            loop_start: 0.0,
            loop_end: 1.0,
            crossfade: 0.05,
            fine_cents: 0.0,
            vel_sens: 1.0,
            filter_cutoff: 1.0,
            filter_reso: 0.0,
            active: false,
            held: false,
            pos: 0.0,
            env: 0.0,
            releasing: false,
            stage: 0,
            dir: 1.0,
            ratio: 1.0,
            vel_gain: 1.0,
            svf: [[0.0; 2]; 2],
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

#[inline]
fn svf_step(state: &mut [f32; 2], input: f32, g: f32, k: f32) -> (f32, f32) {
    let a1 = 1.0 / (1.0 + g * (g + k));
    let a2 = g * a1;
    let a3 = g * a2;
    let v3 = input - state[1];
    let v1 = a1 * state[0] + a2 * v3;
    let v2 = state[1] + a2 * state[0] + a3 * v3;
    state[0] = 2.0 * v1 - state[0];
    state[1] = 2.0 * v2 - state[1];
    if !state[0].is_finite() {
        state[0] = 0.0;
    }
    if !state[1].is_finite() {
        state[1] = 0.0;
    }
    (v2, v1)
}

fn sample_at_raw(buf: &[f32], frame: f32) -> (f32, f32) {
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
        let p = &self.pads[pad];
        let s = (p.start.clamp(0.0, 1.0) * len).floor().min(len - 1.0);
        let mut e = (p.end.clamp(0.0, 1.0) * len).floor();
        if e <= s {
            e = len;
        }
        (s, e.min(len))
    }

    fn loop_region(&self, pad: usize, rs: f32, re: f32) -> (f32, f32) {
        let len = self.frames(pad) as f32;
        if len < 1.0 {
            return (0.0, 0.0);
        }
        let p = &self.pads[pad];
        let ls = (p.loop_start.clamp(0.0, 1.0) * len)
            .floor()
            .clamp(rs, re - 1.0);
        let mut le = (p.loop_end.clamp(0.0, 1.0) * len).floor().clamp(rs, re);
        if le <= ls + 1.0 {
            le = re;
        }
        (ls, le)
    }

    /// note_ratio: additional semitone ratio (1.0 for TriggerPad).
    pub fn trigger(&mut self, pad: usize, velocity: u8, note_ratio: f32) {
        if pad >= 16 || self.frames(pad) == 0 {
            return;
        }
        // Choke: same non-zero group cuts other pads immediately.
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
        let (s, e) = self.region(pad);
        let p = &mut self.pads[pad];
        let pitch_st = p.pitch.clamp(-24.0, 24.0) + p.fine_cents.clamp(-100.0, 100.0) / 100.0;
        p.ratio = (2.0f32).powf(pitch_st / 12.0) * note_ratio.max(0.01);
        let reverse = mode == 3;
        p.dir = if reverse { -1.0 } else { 1.0 };
        p.pos = if reverse { (e - 1.0).max(s) } else { s };
        p.env = 0.0;
        p.stage = 1;
        p.active = true;
        p.held = true;
        p.releasing = false;
        let vel = (velocity.min(127) as f32 / 127.0).clamp(0.0, 1.0);
        let sens = p.vel_sens.clamp(0.0, 1.0);
        p.vel_gain = (1.0 - sens) + sens * vel;
        p.svf = [[0.0; 2]; 2];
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
        // OneShot (0) ignores key-up; Gate/Loop/Reverse/PingPong enter release.
        if p.mode != 0 {
            p.releasing = true;
            p.stage = 4;
        }
    }

    pub fn all_off(&mut self) {
        for p in self.pads.iter_mut() {
            if p.active {
                p.releasing = true;
                p.held = false;
                p.stage = 4;
            }
        }
    }
    pub fn panic(&mut self) {
        for p in self.pads.iter_mut() {
            p.active = false;
            p.env = 0.0;
            p.releasing = false;
            p.held = false;
            p.stage = 0;
            p.svf = [[0.0; 2]; 2];
        }
    }

    fn sample_at(buf: &[f32], frame: f32) -> (f32, f32) {
        sample_at_raw(buf, frame)
    }

    pub fn tick(&mut self, sr: f32) -> (f32, f32) {
        let sr = sr.max(1.0);
        let mut l = 0.0f32;
        let mut r = 0.0f32;
        for pi in 0..16 {
            if !self.pads[pi].active {
                continue;
            }
            let frames = self.frames(pi) as f32;
            if frames < 1.0 {
                let p = &mut self.pads[pi];
                p.active = false;
                p.stage = 0;
                continue;
            }
            let (
                mode,
                pos,
                ratio,
                attack,
                decay,
                sustain,
                release_t,
                pan,
                gain_p,
                mut env,
                releasing,
                vel_gain,
                dir,
                loop_start,
                loop_end,
                crossfade,
                fcut,
                freso,
            ) = {
                let p = &self.pads[pi];
                (
                    p.mode,
                    p.pos,
                    p.ratio,
                    p.attack,
                    p.decay,
                    p.sustain,
                    p.release,
                    p.pan,
                    p.gain,
                    p.env,
                    p.releasing,
                    p.vel_gain,
                    p.dir,
                    p.loop_start,
                    p.loop_end,
                    p.crossfade,
                    p.filter_cutoff,
                    p.filter_reso,
                )
            };
            let (rs, re) = self.region(pi);
            let (ls, le) = self.loop_region(pi, rs, re);

            // ADSR envelope (linear ramps, click-free with short minimum attack/release).
            if releasing {
                env -= 1.0 / (release_t.clamp(0.005, 8.0) * sr).max(1.0);
            } else {
                let p = &mut self.pads[pi];
                match p.stage {
                    1 => {
                        env += 1.0 / (attack.clamp(0.001, 4.0) * sr).max(1.0);
                        if env >= 1.0 {
                            env = 1.0;
                            p.stage = 2;
                        }
                    }
                    2 => {
                        env -= 1.0 / (decay.clamp(0.001, 8.0) * sr).max(1.0);
                        let sus = sustain.clamp(0.0, 1.0);
                        if env <= sus {
                            env = sus;
                            p.stage = 3;
                        }
                    }
                    3 => env = sustain.clamp(0.0, 1.0),
                    _ => {}
                }
            }
            if env <= 0.0 && releasing {
                let p = &mut self.pads[pi];
                p.env = 0.0;
                p.active = false;
                p.releasing = false;
                p.stage = 0;
                continue;
            }
            env = env.clamp(0.0, 1.0);

            // Interpolated sample read with optional loop crossfade.
            let frame = pos.clamp(rs, (re - 1.0).max(rs));
            let (mut sl, mut srr) = Self::sample_at(&self.pads[pi].buffer, frame);
            let looping_now = matches!(mode, 1 | 2 | 4) && !releasing;
            if looping_now && crossfade > 0.001 {
                let xf = (crossfade.clamp(0.0, 0.5) * (le - ls)).max(1.0);
                if frame >= le - xf && frame < le {
                    let t = (frame - (le - xf)) / xf;
                    let src = (ls + xf * t + (frame - (le - xf)) * 0.0).clamp(ls, le - 1.0);
                    let (bl, br) = Self::sample_at(&self.pads[pi].buffer, src);
                    sl = sl * (1.0 - t) + bl * t;
                    srr = srr * (1.0 - t) + br * t;
                }
            }

            // Per-pad TPT low-pass filter.
            let mut fl = sl;
            let mut fr = srr;
            let bypass = fcut >= 0.999 && freso <= 0.001;
            if !bypass {
                let fc = (20.0 * 1000.0f32.powf(fcut.clamp(0.0, 1.0))).clamp(20.0, sr * 0.45);
                let g = (std::f32::consts::PI * fc / sr).tan().clamp(0.0001, 18.0);
                let q = 0.5 + freso.clamp(0.0, 1.0) * freso.clamp(0.0, 1.0) * 20.0;
                let k = 1.0 / q.max(0.25);
                let p = &mut self.pads[pi];
                fl = svf_step(&mut p.svf[0], sl, g, k).0;
                fr = svf_step(&mut p.svf[1], srr, g, k).0;
            }

            let g = env * gain_p.clamp(0.0, 1.5) * vel_gain;
            let ang = pan.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2;
            l += fl * g * ang.cos();
            r += fr * g * ang.sin();

            // Advance playhead.
            let mut dir = dir;
            let step = dir * ratio;
            let mut npos = pos + step;
            let mut done = false;
            match mode {
                0 => {
                    // One-shot: play region to end, ignore key-up envelope
                    // until release? One-shot still fades on release via env only if triggered? release() leaves releasing false.
                    if npos >= re {
                        done = true;
                    }
                }
                1 | 2 => {
                    // Gate / Loop: forward loop inside loop region while held.
                    if npos >= le {
                        if !releasing {
                            let over = npos - le;
                            let xf = (crossfade.clamp(0.0, 0.5) * (le - ls)).max(0.0);
                            npos = (ls + xf + over).min(le - 0.001).max(ls);
                        } else {
                            // Release tail: continue to end of outer region, then stop.
                            if npos >= re {
                                done = true;
                            }
                        }
                    } else if npos < ls {
                        npos = ls;
                    }
                }
                3 => {
                    // Reverse one-shot.
                    if npos < rs {
                        done = true;
                    }
                }
                4 => {
                    // Ping-pong between loop boundaries.
                    if npos >= le {
                        npos = (le - (npos - le)).clamp(ls, le - 0.001);
                        dir = -1.0;
                    } else if npos <= ls {
                        npos = (ls + (ls - npos)).clamp(ls, le - 0.001);
                        dir = 1.0;
                    }
                }
                _ => {
                    if npos >= re {
                        done = true;
                    }
                }
            }
            let p = &mut self.pads[pi];
            p.env = env;
            p.dir = dir;
            if done {
                if mode == 0 && !releasing {
                    // One-shot natural end.
                    p.active = false;
                    p.env = 0.0;
                    p.releasing = false;
                    p.stage = 0;
                } else {
                    p.active = false;
                    p.env = 0.0;
                    p.releasing = false;
                    p.stage = 0;
                }
            } else {
                p.pos = npos.clamp(rs, (re - 0.001).max(rs));
            }
            let _ = (loop_start, loop_end);
        }
        let _ = sr;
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
        let mut s = loaded_sampler(0);
        s.trigger(0, 100, 1.0);
        s.release(0);
        assert!(s.pads[0].active);
        assert!(!s.pads[0].held);
        assert!(!s.pads[0].releasing);

        for mode in [1u32, 2, 3, 4] {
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

    #[test]
    fn envelope_decay_sustain_and_pingpong_are_finite() {
        let mut s = loaded_sampler(4);
        s.pads[0].buffer = Arc::new(vec![0.2f32; 400]);
        s.pads[0].attack = 0.001;
        s.pads[0].decay = 0.01;
        s.pads[0].sustain = 0.5;
        s.pads[0].release = 0.01;
        s.pads[0].loop_start = 0.2;
        s.pads[0].loop_end = 0.6;
        s.pads[0].crossfade = 0.2;
        s.pads[0].filter_cutoff = 0.4;
        s.pads[0].filter_reso = 0.5;
        s.trigger(0, 100, 1.0);
        for _ in 0..500 {
            let (l, r) = s.tick(1000.0);
            assert!(l.is_finite() && r.is_finite());
        }
        s.release(0);
        for _ in 0..1000 {
            let (l, r) = s.tick(1000.0);
            assert!(l.is_finite() && r.is_finite());
        }
        assert!(!s.pads[0].active);
    }
}
