//! Polyphonic modeling synth: band-limited PolyBLEP oscillators, 7-voice unison,
//! wavetable / FM / phase-distortion / additive models, TPT state-variable
//! filters, dual ADSR, two LFOs and stereo spread. Allocation-free per sample.

use protocol::{ParamArray, ParamId};

const MAX_UNISON: usize = 7;

const OSC1_WAVE: usize = ParamId::Osc1Wave as usize;
const OSC1_LEVEL: usize = ParamId::Osc1Level as usize;
const OSC2_WAVE: usize = ParamId::Osc2Wave as usize;
const OSC2_LEVEL: usize = ParamId::Osc2Level as usize;
const OSC2_DETUNE: usize = ParamId::Osc2DetuneCents as usize;
const SUB_LEVEL: usize = ParamId::SubLevel as usize;
const NOISE_LEVEL: usize = ParamId::NoiseLevel as usize;
const MASTER_TUNE: usize = ParamId::MasterTune as usize;
const GLIDE: usize = ParamId::Glide as usize;
const FILTER_CUTOFF: usize = ParamId::FilterCutoff as usize;
const FILTER_RES: usize = ParamId::FilterResonance as usize;
const FILTER_DRIVE: usize = ParamId::FilterDrive as usize;
const FILTER_MIX: usize = ParamId::FilterMix as usize;
const AMP_ATTACK: usize = ParamId::AmpAttack as usize;
const AMP_DECAY: usize = ParamId::AmpDecay as usize;
const AMP_SUSTAIN: usize = ParamId::AmpSustain as usize;
const AMP_RELEASE: usize = ParamId::AmpRelease as usize;
const MOD_ATTACK: usize = ParamId::ModAttack as usize;
const MOD_DECAY: usize = ParamId::ModDecay as usize;
const MOD_SUSTAIN: usize = ParamId::ModSustain as usize;
const MOD_RELEASE: usize = ParamId::ModRelease as usize;
const MOD_ENV_AMOUNT: usize = ParamId::ModEnvAmount as usize;
const LFO1_RATE: usize = ParamId::Lfo1Rate as usize;
const LFO1_AMOUNT: usize = ParamId::Lfo1Amount as usize;
const LFO2_RATE: usize = ParamId::Lfo2Rate as usize;
const LFO2_AMOUNT: usize = ParamId::Lfo2Amount as usize;
const SYNTH_ENGINE: usize = ParamId::SynthEngine as usize;
const UNISON_VOICES: usize = ParamId::UnisonVoices as usize;
const UNISON_DETUNE: usize = ParamId::UnisonDetune as usize;
const UNISON_WIDTH: usize = ParamId::UnisonWidth as usize;
const OSC1_PW: usize = ParamId::Osc1PulseWidth as usize;
const OSC1_SHAPE: usize = ParamId::Osc1Shape as usize;
const FM_AMOUNT: usize = ParamId::FmAmount as usize;
const FM_RATIO: usize = ParamId::FmRatio as usize;
const FILTER_TYPE: usize = ParamId::FilterType as usize;
const LFO1_PITCH: usize = ParamId::Lfo1Pitch as usize;
const LFO2_PITCH: usize = ParamId::Lfo2Pitch as usize;
const VEL_SENS: usize = ParamId::VelSens as usize;

const TABLE_LEN: usize = 2048;
const TABLE_LEVELS: usize = 8;
const TABLE_HARMONICS: [u32; TABLE_LEVELS] = [24, 16, 12, 8, 6, 4, 2, 1];

#[derive(Clone, Copy)]
struct Voice {
    active: bool,
    note: u8,
    vel: f32,
    age: u32,
    stage: u8, // 0 idle 1 attack 2 decay 3 sustain 4 release
    amp: f32,
    modenv: f32,
    ph1: [f32; MAX_UNISON],
    ph2: [f32; MAX_UNISON],
    subph: f32,
    fmph: f32,
    drift_ph: f32,
    freq: f32,
    freq_tgt: f32,
    pink: f32,
    svf: [[f32; 2]; 2], // two filter stages x (ic1, ic2), shared shape for L/R
    svf_r: [[f32; 2]; 2],
    rng: u32,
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
            ph1: [0.0; MAX_UNISON],
            ph2: [0.0; MAX_UNISON],
            subph: 0.0,
            fmph: 0.0,
            drift_ph: 0.0,
            freq: 440.0,
            freq_tgt: 440.0,
            pink: 0.0,
            svf: [[0.0; 2]; 2],
            svf_r: [[0.0; 2]; 2],
            rng: 0x2545_F491,
        }
    }
}

pub struct Synth {
    voices: [Voice; 16],
    age_counter: u32,
    lfo1_ph: f32,
    lfo2_ph: f32,
    rng: u32,
    wavetable: Box<[[f32; TABLE_LEN]; TABLE_LEVELS]>,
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

/// Band-limited naive waves with PolyBLEP correction. `pw` is pulse width (square).
fn osc(wave: u32, ph: f32, dt: f32, pw: f32) -> f32 {
    match wave % 5 {
        0 => (ph * std::f32::consts::TAU).sin(),
        1 => {
            let s = 2.0 * ph - 1.0;
            s - polyblep(ph, dt)
        }
        2 => {
            let w = pw.clamp(0.05, 0.95);
            let mut s = if ph < w { 1.0 } else { -1.0 };
            s += polyblep(ph, dt);
            s -= polyblep((ph - w).rem_euclid(1.0), dt);
            s
        }
        3 => {
            if ph < 0.25 {
                4.0 * ph
            } else if ph < 0.75 {
                2.0 - 4.0 * ph
            } else {
                -4.0 + 4.0 * ph
            }
        }
        _ => {
            // 4: phase-distorted saw-like wave (pulse + saw blend).
            let w = pw.clamp(0.05, 0.95);
            let s = 2.0 * ph - 1.0 - polyblep(ph, dt);
            let sq = if ph < w { 1.0 } else { -1.0 } + polyblep(ph, dt)
                - polyblep((ph - w).rem_euclid(1.0), dt);
            0.65 * s + 0.35 * sq
        }
    }
}

fn table_sample(table: &[f32; TABLE_LEN], ph: f32) -> f32 {
    let pos = ph.rem_euclid(1.0) * TABLE_LEN as f32;
    let i = pos.floor() as usize % TABLE_LEN;
    let frac = pos - pos.floor();
    let a = table[i];
    let b = table[(i + 1) % TABLE_LEN];
    a + (b - a) * frac
}

/// Band-limited mip tables: lower levels keep fewer harmonics so high notes
/// stay below Nyquist instead of aliasing.
fn build_wavetable() -> Box<[[f32; TABLE_LEN]; TABLE_LEVELS]> {
    let mut tables = Box::new([[0.0f32; TABLE_LEN]; TABLE_LEVELS]);
    let tau = std::f32::consts::TAU;
    for (level, harmonics) in TABLE_HARMONICS.iter().enumerate() {
        for (i, slot) in tables[level].iter_mut().enumerate() {
            let ph = i as f32 / TABLE_LEN as f32;
            let mut s = 0.0f32;
            for h in 1..=*harmonics {
                let amp = 1.0 / h as f32;
                let mut w = (ph * h as f32 * tau).sin() * amp;
                if h % 2 == 0 {
                    w *= 0.72;
                }
                s += w;
            }
            *slot = (s * 0.55).clamp(-1.0, 1.0);
        }
    }
    tables
}

#[inline]
fn table_level_for(freq: f32, sr: f32) -> usize {
    let limit = sr * 0.42;
    for (i, &h) in TABLE_HARMONICS.iter().enumerate() {
        if h as f32 * freq <= limit {
            return i;
        }
    }
    TABLE_LEVELS - 1
}

fn next_white(rng: &mut u32) -> f32 {
    let mut x = if *rng == 0 { 0x9E37_79B9 } else { *rng };
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    *rng = x;
    (x as i32 as f32) / 2_147_483_648.0
}

fn env_inc(v_secs: f32, sr: f32, min_t: f32) -> f32 {
    let t = v_secs.clamp(min_t, 10.0);
    1.0 / (t * sr).max(1.0)
}

/// Cytomic-style TPT SVF step. `state` = [ic1, ic2]. Returns (lp, bp, hp).
#[inline]
fn svf_step(state: &mut [f32; 2], input: f32, g: f32, k: f32) -> (f32, f32, f32) {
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
    let lp = v2;
    let bp = v1;
    let hp = input - k * v1 - v2;
    (lp, bp, hp)
}

#[inline]
fn filter_one(state: &mut [[f32; 2]; 2], input: f32, g: f32, k: f32, ftype: i32) -> f32 {
    match ftype {
        0 => svf_step(&mut state[0], input, g, k).0,
        1 => {
            let (lp1, _, _) = svf_step(&mut state[0], input, g, k * 0.7);
            svf_step(&mut state[1], lp1, g, k * 0.7).0
        }
        2 => svf_step(&mut state[0], input, g, k).2,
        3 => svf_step(&mut state[0], input, g, k).1,
        _ => {
            let (lp, _, hp) = svf_step(&mut state[0], input, g, k);
            lp + hp
        }
    }
}

impl Synth {
    pub fn new() -> Self {
        Self {
            voices: [Voice::default(); 16],
            age_counter: 0,
            lfo1_ph: 0.0,
            lfo2_ph: 0.0,
            rng: 0x2545_F491,
            wavetable: build_wavetable(),
            active_count: 0,
        }
    }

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

    pub fn note_on(&mut self, note: u8, velocity: u8, p: &ParamArray, sr: f32) {
        let sr = sr.max(1.0);
        let midi = note as f32 + p[MASTER_TUNE].clamp(-12.0, 12.0);
        let tgt = (440.0 * (2.0f32).powf((midi - 69.0) / 12.0)).clamp(10.0, sr * 0.45);
        // Steal oldest released voice first, then oldest held, then free slot.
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
        let glide = p[GLIDE].clamp(0.0, 1.0);
        let seed = 0x9E37_79B9u32 ^ (note as u32).wrapping_mul(0x85EB_CA6B) ^ (self.rng & 0xFFFF);
        let slot = &self.voices[i];
        let was_active = slot.active && slot.stage != 0;
        let was_released = slot.stage == 4;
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
        v.rng = if seed == 0 { 0x2545_F491 } else { seed };
        v.fmph = 0.0;
        if glide < 0.02 || !was_active || was_released {
            v.freq = tgt;
        } else {
            v.freq = old_freq.max(1.0);
        }
        // Retriggering a held voice keeps its phases to avoid clicks; a fresh
        // slot starts from silence and reset phases/filter state.
        if !was_active {
            v.ph1 = [0.0; MAX_UNISON];
            v.ph2 = [0.0; MAX_UNISON];
            v.subph = 0.0;
            v.pink = 0.0;
            v.drift_ph = 0.0;
            v.svf = [[0.0; 2]; 2];
            v.svf_r = [[0.0; 2]; 2];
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

    /// Render one stereo sample (pre synth-pan/level). `p` = smoothed params.
    pub fn tick(&mut self, p: &ParamArray, sr: f32) -> (f32, f32) {
        let sr = sr.max(1.0);
        let r1 = p[LFO1_RATE].clamp(0.05, 20.0);
        let r2 = p[LFO2_RATE].clamp(0.05, 20.0);
        self.lfo1_ph = (self.lfo1_ph + r1 / sr).rem_euclid(1.0);
        self.lfo2_ph = (self.lfo2_ph + r2 / sr).rem_euclid(1.0);
        let lfo1 = (self.lfo1_ph * std::f32::consts::TAU).sin();
        let lfo2 = (self.lfo2_ph * std::f32::consts::TAU).sin();

        let base_cut = 20.0 * (900.0f32).powf(p[FILTER_CUTOFF].clamp(0.0, 1.0));
        let res = p[FILTER_RES].clamp(0.0, 1.0);
        let q = 0.5 + res * res * 24.0;
        let k = 1.0 / q.max(0.25);
        let ftype = p[FILTER_TYPE].round() as i32 % 5;
        let fmix = p[FILTER_MIX].clamp(0.0, 1.0);
        let drive = p[FILTER_DRIVE].clamp(0.0, 1.0);
        let det_cents = p[OSC2_DETUNE].clamp(-100.0, 100.0);
        let det_ratio = (2.0f32).powf(det_cents / 1200.0);
        let glide_v = p[GLIDE].clamp(0.0, 1.0);
        let glide_sec = glide_v * glide_v * 1.0;
        let glide_coef = if glide_sec > 0.001 {
            1.0 - (-1.0 / (glide_sec * sr)).exp()
        } else {
            1.0
        };

        let atk = env_inc(p[AMP_ATTACK], sr, 0.001);
        let dec = env_inc(p[AMP_DECAY], sr, 0.001);
        let sus = p[AMP_SUSTAIN].clamp(0.0, 1.0);
        let rel = env_inc(p[AMP_RELEASE], sr, 0.005);
        let matk = env_inc(p[MOD_ATTACK], sr, 0.001);
        let mdec = env_inc(p[MOD_DECAY], sr, 0.001);
        let msus = p[MOD_SUSTAIN].clamp(0.0, 1.0);
        let mrel = env_inc(p[MOD_RELEASE], sr, 0.005);
        let mod_amt = p[MOD_ENV_AMOUNT].clamp(0.0, 1.0);

        let model = (p[SYNTH_ENGINE].round() as i32).clamp(0, 9);
        let w1 = p[OSC1_WAVE].round().max(0.0) as u32;
        let w2 = p[OSC2_WAVE].round().max(0.0) as u32;
        let pw = p[OSC1_PW].clamp(0.05, 0.95);
        let shape = p[OSC1_SHAPE].clamp(0.0, 1.0);
        let fm_amt = match model {
            4 => p[FM_AMOUNT].clamp(0.0, 1.0).max(0.18),
            9 => p[FM_AMOUNT].clamp(0.0, 1.0).max(0.10),
            6 => p[FM_AMOUNT].clamp(0.0, 1.0).max(0.06),
            _ => p[FM_AMOUNT].clamp(0.0, 1.0),
        };
        let fm_ratio = p[FM_RATIO].clamp(0.25, 8.0);
        let unison_param = p[UNISON_VOICES].round().clamp(1.0, MAX_UNISON as f32) as usize;
        let unison = match model {
            2 => unison_param.max(5),
            9 => unison_param.max(3),
            _ => unison_param,
        };
        let detune_cents =
            p[UNISON_DETUNE].clamp(0.0, 1.0) * 40.0 * if model == 2 { 1.6 } else { 1.0 };
        let width = p[UNISON_WIDTH].clamp(0.0, 1.0) * if model == 2 { 1.0 } else { 0.9 };
        let l1_amt = p[LFO1_AMOUNT].clamp(0.0, 1.0);
        let l2_amt = p[LFO2_AMOUNT].clamp(0.0, 1.0);
        let l1_pitch = p[LFO1_PITCH].clamp(0.0, 1.0) * 0.5; // ±0.5 semitone? scale to 2 st
        let l2_pitch = p[LFO2_PITCH].clamp(0.0, 1.0) * 0.5;
        let vel_sens = p[VEL_SENS].clamp(0.0, 1.0);
        let drive_gain = 1.0 + drive * 4.0;

        let mut count = 0u32;
        let mut out_l = 0.0f32;
        let mut out_r = 0.0f32;
        let tables = &*self.wavetable;
        let rng = &mut self.rng;

        for v in self.voices.iter_mut() {
            if !v.active || v.stage == 0 {
                continue;
            }
            count += 1;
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
            v.freq += (v.freq_tgt - v.freq) * glide_coef;
            // Slow analog drift (Diva/Analog Lab/Modular models).
            v.drift_ph = (v.drift_ph + 0.31 / sr).rem_euclid(1.0);
            let drift_cents = if matches!(model, 7..=9) {
                (v.drift_ph * std::f32::consts::TAU).sin() * (2.0 + 4.0 * shape)
            } else {
                0.0
            };
            let pitch_mod = lfo1 * l1_amt * l1_pitch * 2.0 + lfo2 * l2_amt * l2_pitch * 2.0;
            let f1 =
                (v.freq * (2.0f32).powf((drift_cents + pitch_mod) / 1200.0)).clamp(1.0, sr * 0.45);
            let f2 = (f1 * det_ratio).clamp(1.0, sr * 0.45);
            let lvl1 = p[OSC1_LEVEL].clamp(0.0, 1.5);
            let lvl2 = p[OSC2_LEVEL].clamp(0.0, 1.5);
            let lvl_sub = p[SUB_LEVEL].clamp(0.0, 1.5) * if model == 8 { 1.35 } else { 1.0 };
            let lvl_noise = p[NOISE_LEVEL].clamp(0.0, 1.5);

            v.fmph = (v.fmph + (f1 * fm_ratio / sr).min(0.49)).rem_euclid(1.0);
            let fm_wave = (v.fmph * std::f32::consts::TAU).sin();
            // Phase distortion warp for model 6 / 9.
            let pd_amt = if model == 6 {
                0.35 + 0.45 * shape
            } else if model == 9 {
                0.25 * shape
            } else {
                0.0
            };

            let mut l = 0.0f32;
            let mut r = 0.0f32;
            let unison_scale = 1.0 / (unison as f32).sqrt();
            for u in 0..unison {
                let u_pos = if unison > 1 {
                    (u as f32 / (unison - 1) as f32) * 2.0 - 1.0
                } else {
                    0.0
                };
                let det = (2.0f32).powf(u_pos * detune_cents / 1200.0);
                let fu1 = (f1 * det).clamp(1.0, sr * 0.45);
                let fu2 = (f2 * det).clamp(1.0, sr * 0.45);
                let du1 = (fu1 / sr).min(0.49);
                let du2 = (fu2 / sr).min(0.49);

                let table = &tables[table_level_for(fu1.max(fu2), sr)];
                let mut pha1 = (v.ph1[u] + fm_amt * 0.18 * fm_wave).rem_euclid(1.0);
                let pha2 = v.ph2[u];
                if pd_amt > 0.0 {
                    pha1 = (pha1 + pd_amt * 0.5 * (pha1 * std::f32::consts::TAU).sin())
                        .rem_euclid(1.0);
                }

                let s1 = match model {
                    1 | 3 => {
                        // Wavetable / spectral model: morph table with sine by shape.
                        let t = table_sample(table, pha1);
                        let sine = (pha1 * std::f32::consts::TAU).sin();
                        t * (0.55 + 0.45 * shape) + sine * (0.55 - 0.45 * shape)
                    }
                    5 => {
                        // Additive / granular-inspired: harmonic stack shaped by shape.
                        let tau = std::f32::consts::TAU;
                        let mut s = (pha1 * tau).sin();
                        s += (pha1 * 2.0 * tau).sin() * (0.15 + 0.35 * shape);
                        s += (pha1 * 3.0 * tau).sin() * 0.22 * (0.2 + shape);
                        s += (pha1 * 5.0 * tau).sin() * 0.12 * shape;
                        s * 0.6
                    }
                    _ => osc(w1, pha1, du1, pw),
                };
                let s2 = match model {
                    1 | 3 => table_sample(table, pha2) * 0.7,
                    _ => osc(w2, pha2, du2, 0.5),
                };
                let s = s1 * lvl1 + s2 * lvl2;

                let pan = 0.5 + 0.5 * u_pos * width; // 0..1
                let ang = pan * std::f32::consts::FRAC_PI_2;
                l += s * ang.cos() * unison_scale;
                r += s * ang.sin() * unison_scale;
                v.ph1[u] = (v.ph1[u] + fu1 / sr).rem_euclid(1.0);
                v.ph2[u] = (v.ph2[u] + fu2 / sr).rem_euclid(1.0);
            }
            // Sub oscillator (mono centre).
            let sub = (v.subph * std::f32::consts::TAU).sin() * lvl_sub;
            l += sub;
            r += sub;
            v.subph = (v.subph + (f1 * 0.5) / sr).rem_euclid(1.0);
            // Noise with pink tilt (mono centre).
            let white = next_white(rng);
            v.pink = 0.98 * v.pink + 0.02 * white;
            let nz = (white * 0.5 + v.pink * 2.0) * lvl_noise;
            l += nz;
            r += nz;

            // Pre-filter soft drive.
            if drive > 0.0 {
                let norm = drive_gain * 0.5;
                l = (l * drive_gain).tanh() * (1.0 / norm.max(0.5));
                r = (r * drive_gain).tanh() * (1.0 / norm.max(0.5));
            }

            let oct = v.modenv * mod_amt * 6.0 + lfo1 * l1_amt * 3.0 + lfo2 * l2_amt * 3.0;
            let fc = (base_cut * (2.0f32).powf(oct)).clamp(20.0, sr * 0.45);
            let g = (std::f32::consts::PI * fc / sr).tan().clamp(0.0001, 18.0);
            let fl = filter_one(&mut v.svf, l, g, k, ftype);
            let fr = filter_one(&mut v.svf_r, r, g, k, ftype);
            let outl = l * (1.0 - fmix) + fl * fmix;
            let outr = r * (1.0 - fmix) + fr * fmix;

            let vel_gain = (1.0 - vel_sens) + vel_sens * v.vel;
            let gain = v.amp * vel_gain * 0.45;
            if outl.is_finite() {
                out_l += outl * gain;
            }
            if outr.is_finite() {
                out_r += outr * gain;
            }
        }
        self.active_count = count;
        (out_l.clamp(-8.0, 8.0), out_r.clamp(-8.0, 8.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol::ParamArray;

    fn params() -> ParamArray {
        let mut p = [0.0f32; protocol::PARAM_COUNT];
        p[OSC1_LEVEL] = 0.8;
        p[FILTER_CUTOFF] = 0.7;
        p[FILTER_RES] = 0.3;
        p[FILTER_MIX] = 1.0;
        p[AMP_ATTACK] = 0.01;
        p[AMP_DECAY] = 0.2;
        p[AMP_SUSTAIN] = 0.7;
        p[AMP_RELEASE] = 0.1;
        p[UNISON_VOICES] = 1.0;
        p[OSC1_PW] = 0.5;
        p[OSC1_SHAPE] = 0.5;
        p[FM_RATIO] = 2.0;
        p[VEL_SENS] = 0.8;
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
        p[GLIDE] = 1.0;
        for i in 0..16 {
            s.note_on(36 + i, 100, &p, 44100.0);
        }
        let first_freq = s.voices[0].freq;
        for _ in 0..128 {
            s.tick(&p, 44100.0);
        }
        let phase = s.voices[0].ph1[0];
        assert!(phase > 0.0);
        s.note_on(72, 100, &p, 44100.0);
        let v = s.voices[0];
        assert_eq!(v.note, 72);
        assert!(v.freq_tgt > first_freq * 1.9);
        assert!(
            (v.freq - first_freq).abs() < 1e-3,
            "glide starts from old freq"
        );
        assert!((v.ph1[0] - phase).abs() < 1e-6, "retrigger keeps phase");
    }

    #[test]
    fn free_slot_snaps_to_target_even_with_glide() {
        let mut s = Synth::new();
        let mut p = params();
        p[GLIDE] = 1.0;
        s.note_on(60, 100, &p, 44100.0);
        let v = s.voices[0];
        assert!((v.freq - v.freq_tgt).abs() < 1e-3);
        assert_eq!(v.ph1[0], 0.0);
    }

    #[test]
    fn inactive_notes_do_not_change_on_all_off() {
        let mut s = Synth::new();
        s.voices[3].active = false;
        s.voices[3].stage = 3;
        s.all_off();
        assert_eq!(s.voices[3].stage, 3);
    }

    #[test]
    fn all_models_and_filter_types_finite_and_audible() {
        for model in 0..=9 {
            for ftype in 0..=4 {
                let mut s = Synth::new();
                let mut p = params();
                p[SYNTH_ENGINE] = model as f32;
                p[FILTER_TYPE] = ftype as f32;
                p[UNISON_VOICES] = 3.0;
                p[UNISON_DETUNE] = 0.5;
                p[FM_AMOUNT] = 0.4;
                p[OSC1_WAVE] = (model % 5) as f32;
                s.note_on(60, 120, &p, 44100.0);
                let mut peak = 0.0f32;
                for _ in 0..256 {
                    let (l, r) = s.tick(&p, 44100.0);
                    assert!(l.is_finite() && r.is_finite());
                    peak = peak.max(l.abs()).max(r.abs());
                }
                assert!(peak > 0.001, "model {model} ftype {ftype} silent");
            }
        }
    }
}
