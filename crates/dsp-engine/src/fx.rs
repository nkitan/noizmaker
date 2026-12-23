//! Chorus (modulated delay), tempo-synced ping-pong delay, Freeverb-style reverb.
//! All buffers allocated at construction; tick() is allocation-free.
use protocol::ParamArray;

pub struct Fx {
    sr: f32,
    // chorus
    ch_l: Vec<f32>,
    ch_r: Vec<f32>,
    ch_wl: usize,
    ch_wr: usize,
    ch_ph: f32,
    // ping-pong delay
    dl_l: Vec<f32>,
    dl_r: Vec<f32>,
    dl_w: usize,
    dl_len: usize,
    // reverb: 8 combs + 4 allpasses per channel
    combs: [[Vec<f32>; 8]; 2],
    comb_idx: [[usize; 8]; 2],
    comb_state: [[f32; 8]; 2],
    aps: [[Vec<f32>; 4]; 2],
    ap_idx: [[usize; 4]; 2],
}

const COMB_BASE: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const AP_BASE: [usize; 4] = [556, 441, 341, 225];

impl Fx {
    pub fn new(sr: f32) -> Self {
        let scale = (sr / 44100.0).max(0.25);
        let combs: [[Vec<f32>; 8]; 2] = std::array::from_fn(|_| {
            std::array::from_fn(|i| vec![0.0; ((COMB_BASE[i] as f32 * scale) as usize).max(1)])
        });
        let aps: [[Vec<f32>; 4]; 2] = std::array::from_fn(|_| {
            std::array::from_fn(|i| vec![0.0; ((AP_BASE[i] as f32 * scale) as usize).max(1)])
        });
        let max_delay = ((sr * 4.0) as usize).max(256); // 4 s lines (min guard for tiny rates)
        Self {
            sr,
            ch_l: vec![0.0; 16384],
            ch_r: vec![0.0; 16384],
            ch_wl: 0,
            ch_wr: 0,
            ch_ph: 0.0,
            dl_l: vec![0.0; max_delay],
            dl_r: vec![0.0; max_delay],
            dl_w: 0,
            dl_len: max_delay,
            combs,
            comb_idx: [[0; 8]; 2],
            comb_state: [[0.0; 8]; 2],
            aps,
            ap_idx: [[0; 4]; 2],
        }
    }

    fn read_lin(buf: &[f32], pos: f32) -> f32 {
        if buf.is_empty() {
            return 0.0;
        }
        let n = buf.len() as f32;
        let p = pos.rem_euclid(n);
        let i = p.floor() as usize;
        let f = p - i as f32;
        let a = buf[i];
        let b = buf[(i + 1) % buf.len()];
        a + (b - a) * f
    }

    pub fn tick(&mut self, inp_l: f32, inp_r: f32, p: &ParamArray, bpm: f32) -> (f32, f32) {
        let sr = self.sr;
        // --- chorus: 15..25 ms modulated delay, slow LFO ---
        self.ch_ph = (self.ch_ph + 0.3 / sr).rem_euclid(1.0);
        let mod_l = 0.020 + 0.005 * (self.ch_ph * std::f32::consts::TAU).sin(); // 15..25ms
        let mod_r = 0.020 + 0.005 * ((self.ch_ph + 0.37) * std::f32::consts::TAU).sin();
        self.ch_l[self.ch_wl] = inp_l;
        self.ch_r[self.ch_wr] = inp_r;
        let cl = Self::read_lin(&self.ch_l, self.ch_wl as f32 - mod_l * sr);
        let cr = Self::read_lin(&self.ch_r, self.ch_wr as f32 - mod_r * sr);
        self.ch_wl = (self.ch_wl + 1) % self.ch_l.len();
        self.ch_wr = (self.ch_wr + 1) % self.ch_r.len();
        let cmix = p[26].clamp(0.0, 1.0) * 0.7;

        // --- ping-pong delay: param is beats (0.03..4), tempo synced ---
        let beats = p[27].clamp(0.03, 4.0);
        let spb = sr * 60.0 / bpm.max(20.0);
        let delay_samp = ((beats * spb) as usize).clamp(1, self.dl_len - 1);
        let fb = p[28].clamp(0.0, 0.95) * 0.85;
        let tap_l = self.dl_l[(self.dl_w + self.dl_len - delay_samp) % self.dl_len];
        let tap_r = self.dl_r[(self.dl_w + self.dl_len - delay_samp) % self.dl_len];
        self.dl_l[self.dl_w] = inp_l + fb * tap_r;
        self.dl_r[self.dl_w] = tap_l; // ping: left tap feeds right line
        self.dl_w = (self.dl_w + 1) % self.dl_len;
        let dmix = p[29].clamp(0.0, 1.0);

        // --- reverb: parallel combs -> series allpasses, per channel ---
        let size = p[30].clamp(0.0, 1.0);
        let rfb = 0.70 + 0.25 * size;
        let damp = 0.2 + 0.1 * (1.0 - size);
        let rv_l = self.reverb_chan(inp_l, 0, rfb, damp);
        let rv_r = self.reverb_chan(inp_r, 1, rfb, damp);
        let rmix = p[31].clamp(0.0, 1.0);

        let out_l =
            inp_l * (1.0 - 0.25 * cmix) + cl * cmix + tap_l * dmix * 0.8 + rv_l * rfb * rmix * 0.6;
        let out_r =
            inp_r * (1.0 - 0.25 * cmix) + cr * cmix + tap_r * dmix * 0.8 + rv_r * rfb * rmix * 0.6;
        (out_l, out_r)
    }

    fn reverb_chan(&mut self, input: f32, ch: usize, fb: f32, damp: f32) -> f32 {
        let mut sum = 0.0f32;
        for i in 0..8 {
            let idx = self.comb_idx[ch][i];
            let out = self.combs[ch][i][idx];
            let filt = out * (1.0 - damp) + self.comb_state[ch][i] * damp;
            self.comb_state[ch][i] = filt;
            self.combs[ch][i][idx] = input + filt * fb;
            self.comb_idx[ch][i] = (idx + 1) % self.combs[ch][i].len();
            sum += out;
        }
        let mut v = sum * 0.125;
        for i in 0..4 {
            let idx = self.ap_idx[ch][i];
            let bufout = self.aps[ch][i][idx];
            let nv = v + bufout * 0.5;
            self.aps[ch][i][idx] = nv;
            self.ap_idx[ch][i] = (idx + 1) % self.aps[ch][i].len();
            v = bufout - nv;
        }
        v
    }
}

pub fn soft_limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.9 {
        x
    } else {
        x.signum() * (0.9 + 0.1 * (1.0 - (-(a - 0.9) / 0.1).exp()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiny_sample_rate_does_not_panic() {
        let mut fx = Fx::new(0.1);
        let p = [0.0f32; protocol::PARAM_COUNT];
        let out = fx.tick(0.5, 0.5, &p, 120.0);
        assert!(out.0.is_finite() && out.1.is_finite());
    }

    #[test]
    fn read_lin_handles_empty_buffer() {
        assert_eq!(Fx::read_lin(&[], 3.0), 0.0);
    }

    #[test]
    fn reverb_stays_stereo_separate() {
        let mut fx = Fx::new(44100.0);
        let mut p = [0.0f32; protocol::PARAM_COUNT];
        p[30] = 0.5; // size
        p[31] = 1.0; // reverb mix
        let first = fx.tick(1.0, 0.0, &p, 120.0);
        assert!(first.0.is_finite() && first.1.is_finite());
        let mut saw_l_tail = false;
        for _ in 0..2000 {
            let (l, r) = fx.tick(0.0, 0.0, &p, 120.0);
            if l.abs() > 1e-4 {
                saw_l_tail = true;
            }
            assert!(r.abs() < 1e-6, "right channel leaked left reverb: {r}");
        }
        assert!(saw_l_tail, "left reverb produced no tail");
    }

    #[test]
    fn soft_limit_is_bounded_and_preserves_small_signals() {
        assert_eq!(soft_limit(0.5), 0.5);
        assert!(soft_limit(1.0).abs() <= 1.01);
        let last = soft_limit(1e6);
        assert!(last.is_finite() && (last - 1.0).abs() < 0.001);
        assert!(soft_limit(f32::NAN).is_nan());
    }
}
