//! 16-voice synth: PolyBLEP oscs, per-voice Chamberlin SVF, dual ADSR, LFOs.
//! Param values are the engine's smoothed array indexed by ParamId discriminant.

#[derive(Clone, Copy)]
struct Voice {
    active: bool,
    note: u8,
    vel: f32,
    age: u32,
    stage: u8, // 0 idle 1 atk 2 dec 3 sus 4 rel
    amp: f32,
    modenv: f32,
    ph1: f32,
    ph2: f32,
    subph: f32,
    freq: f32,
    freq_tgt: f32,
    pink: f32,
    svf_low: f32,
    svf_band: f32,
}
impl Default for Voice {
    fn default() -> Self {
        Self {
            active: false,
            note: 0,
            vel: 0.0,
            age: 0,
            stage: 0,
            amp: 0.0,
            modenv: 0.0,
            ph1: 0.0,
            ph2: 0.0,
            subph: 0.0,
            freq: 440.0,
            freq_tgt: 440.0,
            pink: 0.0,
            svf_low: 0.0,
            svf_band: 0.0,
        }
    }
}

impl Synth {
    pub fn active_notes(&self) -> ([u8; 16], u8) {
        let mut out = [0u8; 16];
        let mut n = 0u8;
        for v in self.voices.iter() {
            if v.active && v.stage != 0 && v.stage != 4 && (n as usize) < 16 {
                out[n as usize] = v.note;
                n += 1;
            }
        }
        (out, n)
    }
}

pub struct Synth {
    voices: [Voice; 16],
    age_counter: u32,
    lfo1_ph: f32,
    lfo2_ph: f32,
    rng: u32,
    pub active_count: u32,
}

fn polyblep(t: f32, dt: f32) -> f32 {
    if dt <= 0.0 {
        return 0.0;
    }
    if t < dt {
        let x = t / dt;
        2.0 * x - x * x - 1.0
    } else if t > 1.0 - dt {
        let x = (t - 1.0) / dt;
        x * x + 2.0 * x + 1.0
    } else {
        0.0
    }
}

fn osc(wave: u32, ph: f32, dt: f32) -> f32 {
    match wave % 4 {
        0 => (ph * std::f32::consts::TAU).sin(),
        1 => {
            let s = 2.0 * ph - 1.0;
            s - polyblep(ph, dt)
        } // saw
        2 => {
            // square
            let s = if ph < 0.5 { 1.0 } else { -1.0 };
            s + polyblep(ph, dt) - polyblep((ph - 0.5).rem_euclid(1.0), dt)
        }
        _ => {
            // triangle: BLEP-free piecewise, continuous by construction
            if ph < 0.25 {
                4.0 * ph
            } else if ph < 0.75 {
                2.0 - 4.0 * ph
            } else {
                -4.0 + 4.0 * ph
            }
        }
    }
}

fn next_white(rng: &mut u32) -> f32 {
    // xorshift32, mapped to [-1,1)
    let mut x = if *rng == 0 { 0x9E3779B9 } else { *rng };
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *rng = x;
    (x as i32 as f32) / 2147483648.0
}

fn env_inc(v_secs: f32, sr: f32, min_t: f32, _decades_t: f32) -> f32 {
    // Param values are real seconds (UI/engine contract).
    let t = v_secs.clamp(min_t, 10.0);
    1.0 / (t * sr).max(1.0)
}

impl Synth {
    pub fn new() -> Self {
        Self {
            voices: [Voice::default(); 16],
            age_counter: 0,
            lfo1_ph: 0.0,
            lfo2_ph: 0.0,
            rng: 0x2545F491,
            active_count: 0,
        }
    }

    pub fn note_on(&mut self, note: u8, velocity: u8, p: &[f32; 45], sr: f32) {
        let sr = sr.max(1.0);
        // MasterTune is in semitones (-12..+12).
        let midi = note as f32 + p[7].clamp(-12.0, 12.0);
        let tgt = (440.0 * (2.0f32).powf((midi - 69.0) / 12.0)).clamp(10.0, sr * 0.45);
        // steal: prefer oldest released, else oldest overall; else free slot
        let mut idx: Option<usize> = None;
        let mut best_age = u32::MAX;
        let mut best_rel: Option<usize> = None;
        let mut best_rel_age = u32::MAX;
        for (i, v) in self.voices.iter().enumerate() {
            if !v.active {
                idx = Some(i);
                break;
            }
            if v.age < best_age {
                best_age = v.age;
                idx = Some(i);
            }
            if v.stage == 4 && v.age < best_rel_age {
                best_rel_age = v.age;
                best_rel = Some(i);
            }
        }
        let i = best_rel.or(idx).unwrap_or(0);
        self.age_counter = self.age_counter.wrapping_add(1).max(1);
        let glide = p[8].clamp(0.0, 1.0);
        let slot = &self.voices[i];
        let was_active = slot.active && slot.stage != 0;
        let was_held = was_active && slot.stage != 4;
        let old_freq = slot.freq;
        let v = &mut self.voices[i];
        v.active = true;
        v.note = note;
        v.vel = (velocity as f32 / 127.0).clamp(0.0, 1.0);
        v.age = self.age_counter;
        v.stage = 1;
        v.amp = 0.0;
        v.modenv = 0.0;
        v.freq_tgt = tgt;
        if glide < 0.02 || !was_held {
            v.freq = tgt;
        } else {
            v.freq = old_freq.max(1.0);
        }
        // Fresh phase/filter only when the slot was silent; retriggering a
        // held voice keeps its phase to avoid a click (the envelope resets).
        if !was_active {
            v.ph1 = 0.0;
            v.ph2 = 0.0;
            v.subph = 0.0;
            v.svf_low = 0.0;
            v.svf_band = 0.0;
        }
    }

    pub fn note_off(&mut self, note: u8) {
        for v in self.voices.iter_mut() {
            if v.active && v.note == note && v.stage != 4 && v.stage != 0 {
                v.stage = 4;
            }
        }
    }

    pub fn all_off(&mut self) {
        for v in self.voices.iter_mut() {
            if v.active && v.stage != 0 && v.stage != 4 {
                v.stage = 4;
            }
        }
    }
    pub fn panic(&mut self) {
        for v in self.voices.iter_mut() {
            v.active = false;
            v.stage = 0;
            v.amp = 0.0;
            v.modenv = 0.0;
        }
        self.active_count = 0;
    }

    /// Render one sample. `p` = smoothed params. Returns stereo before pan.
    pub fn tick(&mut self, p: &[f32; 45], sr: f32) -> f32 {
        let sr = sr.max(1.0);
        // LFO rates are Hz (0.05..20).
        let r1 = p[22].clamp(0.05, 20.0);
        let r2 = p[24].clamp(0.05, 20.0);
        self.lfo1_ph = (self.lfo1_ph + r1 / sr).rem_euclid(1.0);
        self.lfo2_ph = (self.lfo2_ph + r2 / sr).rem_euclid(1.0);
        let lfo1 = (self.lfo1_ph * std::f32::consts::TAU).sin();
        let lfo2 = (self.lfo2_ph * std::f32::consts::TAU).sin();

        let base_cut = 20.0 * (900.0f32).powf(p[9].clamp(0.0, 1.0));
        let res = p[10].clamp(0.0, 1.0);
        let qinv = 1.43 * (0.04f32).powf(res); // Chamberlin damping 1/Q
        let mix = p[12].clamp(0.0, 1.0);
        let drive = 1.0 + p[11].clamp(0.0, 1.0) * 3.0;
        let det_cents = p[4].clamp(-100.0, 100.0); // Osc2DetuneCents in cents
        let det_ratio = (2.0f32).powf(det_cents / 1200.0);
        let glide_v = p[8].clamp(0.0, 1.0);
        let glide_sec = glide_v * glide_v * 1.0;
        let glide_coef = if glide_sec > 0.001 {
            1.0 - (-1.0 / (glide_sec * sr)).exp()
        } else {
            1.0
        };

        let atk = env_inc(p[13], sr, 0.001, 2000.0);
        let dec = env_inc(p[14], sr, 0.001, 2000.0);
        let sus = p[15].clamp(0.0, 1.0);
        let rel = env_inc(p[16], sr, 0.005, 1000.0);
        let matk = env_inc(p[17], sr, 0.001, 2000.0);
        let mdec = env_inc(p[18], sr, 0.001, 2000.0);
        let msus = p[19].clamp(0.0, 1.0);
        let mrel = env_inc(p[20], sr, 0.005, 1000.0);

        let w1 = p[0].round() as i32;
        let w2 = p[2].round() as i32;
        let mut count = 0u32;
        let mut sum = 0.0f32;
        for vi in 0..16 {
            // split borrow: take voice copy-ish via index access inline
            let v = &mut self.voices[vi];
            if !v.active || v.stage == 0 {
                continue;
            }
            count += 1;
            // envelopes
            match v.stage {
                1 => {
                    v.amp += atk;
                    v.modenv += matk;
                    if v.amp >= 1.0 {
                        v.amp = 1.0;
                        v.stage = 2;
                    }
                    if v.modenv >= 1.0 {
                        v.modenv = 1.0;
                    }
                }
                2 => {
                    // linear decay toward sustain
                    v.amp = (v.amp - dec).max(sus);
                    v.modenv = (v.modenv - mdec).max(msus);
                    if v.amp <= sus + 1e-6 {
                        v.stage = 3;
                    }
                }
                3 => {
                    v.amp = sus;
                    v.modenv = msus;
                }
                4 => {
                    v.amp -= rel;
                    v.modenv -= mrel;
                    if v.amp <= 0.0 && v.modenv <= 0.0 {
                        v.active = false;
                        v.stage = 0;
                        v.amp = 0.0;
                        v.modenv = 0.0;
                        continue;
                    }
                    v.amp = v.amp.max(0.0);
                    v.modenv = v.modenv.max(0.0);
                }
                _ => continue,
            }
            if !v.active {
                continue;
            }
            v.freq += (v.freq_tgt - v.freq) * glide_coef;
            let f1 = v.freq;
            let f2 = (f1 * det_ratio).min(sr * 0.45);
            let dt1 = (f1 / sr).min(0.5);
            let dt2 = (f2 / sr).min(0.5);
            let mut s = osc(w1 as u32, v.ph1, dt1) * p[1].clamp(0.0, 1.5);
            s += osc(w2 as u32, v.ph2, dt2) * p[3].clamp(0.0, 1.5);
            s += (v.subph * std::f32::consts::TAU).sin() * p[5].clamp(0.0, 1.5);
            // noise: white + one-pole pink approx
            let mut rng = self.rng;
            let white = next_white(&mut rng);
            self.rng = rng;
            v.pink = 0.98 * v.pink + 0.02 * white;
            s += (white * 0.5 + v.pink * 2.0) * p[6].clamp(0.0, 1.5);
            v.ph1 = (v.ph1 + f1 / sr).rem_euclid(1.0);
            v.ph2 = (v.ph2 + f2 / sr).rem_euclid(1.0);
            v.subph = (v.subph + (f1 * 0.5) / sr).rem_euclid(1.0);

            // filter cutoff: base * modenv (up to +6 oct) * LFOs (up to +-3 oct each scaled)
            let oct = v.modenv * p[21].clamp(0.0, 1.0) * 6.0
                + lfo1 * p[23].clamp(0.0, 1.0) * 3.0
                + lfo2 * p[25].clamp(0.0, 1.0) * 3.0;
            let fc = (base_cut * (2.0f32).powf(oct)).clamp(20.0, sr * 0.45);
            let f = (2.0 * std::f32::consts::PI * fc / sr).sin().clamp(0.0, 1.9);
            let inp = s * drive * 0.5;
            // Chamberlin SVF
            v.svf_low += f * v.svf_band;
            let high = inp - v.svf_low - qinv * v.svf_band;
            v.svf_band += f * high;
            v.svf_low = v.svf_low.clamp(-4.0, 4.0);
            v.svf_band = v.svf_band.clamp(-4.0, 4.0);
            let lp = v.svf_low;
            let filtered = inp * (1.0 - mix) + lp * mix;
            sum += filtered * v.amp * v.vel;
        }
        self.active_count = count;
        sum * 0.5
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> [f32; 45] {
        let mut p = [0.0f32; 45];
        p[1] = 0.8;
        p[10] = 0.3;
        p[13] = 0.01;
        p[14] = 0.2;
        p[15] = 0.7;
        p[16] = 0.1;
        p[1] = 0.8;
        p
    }

    #[test]
    fn active_notes_track_held_keys_only() {
        let mut s = Synth::new();
        let p = params();
        s.note_on(60, 100, &p, 44100.0);
        s.note_on(67, 100, &p, 44100.0);
        let (notes, n) = s.active_notes();
        assert_eq!(n, 2);
        assert_eq!(&notes[..2], &[60, 67]);
        s.note_off(60);
        let (notes, n) = s.active_notes();
        assert_eq!(n, 1);
        assert_eq!(notes[0], 67);
        s.all_off();
        assert_eq!(s.active_notes().1, 0);
    }

    #[test]
    fn retrigger_glides_from_old_frequency_and_keeps_phase() {
        let mut s = Synth::new();
        let mut p = params();
        p[8] = 1.0;
        // Fill all 16 slots so the next note steals the oldest held voice (slot 0).
        for i in 0..16 {
            s.note_on(36 + i, 100, &p, 44100.0);
        }
        let first_freq = s.voices[0].freq;
        for _ in 0..128 {
            s.tick(&p, 44100.0);
        }
        let phase = s.voices[0].ph1;
        assert!(phase > 0.0);
        s.note_on(72, 100, &p, 44100.0);
        let v = s.voices[0];
        assert_eq!(v.note, 72);
        assert!(v.freq_tgt > first_freq * 1.9);
        assert!(
            (v.freq - first_freq).abs() < 1e-3,
            "glide starts from old freq"
        );
        assert!((v.ph1 - phase).abs() < 1e-6, "retrigger keeps phase");
    }

    #[test]
    fn free_slot_snaps_to_target_even_with_glide() {
        let mut s = Synth::new();
        let mut p = params();
        p[8] = 1.0;
        s.note_on(60, 100, &p, 44100.0);
        let v = s.voices[0];
        assert!((v.freq - v.freq_tgt).abs() < 1e-3);
        assert_eq!(v.ph1, 0.0);
    }

    #[test]
    fn inactive_notes_do_not_change_on_all_off() {
        let mut s = Synth::new();
        s.voices[3].active = false;
        s.voices[3].stage = 3;
        s.all_off();
        assert_eq!(s.voices[3].stage, 3);
    }
}
