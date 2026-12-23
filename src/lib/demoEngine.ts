import { clamp, midiFreq } from "./utils";

export type Telemetry = {
  playing: boolean; bpm: number; bar: number; beat: number; step16: number;
  rmsL: number; rmsR: number; peakL: number; peakR: number; cpu: number; voices: number;
  looperStates: string[]; looperPhase: number[]; currentStep: number; resamplingPad: number; selectedPad: number; songStep?: number;
  // Hardware/UI mirroring (present in desktop telemetry; absent in demo)
  params?: number[]; activeNotes?: number[]; padActiveMask?: number; padLoaded?: boolean[];
  seqChannel?: number; seqPattern?: number; seqSteps?: number[];
  recording?: boolean; channelMuted?: number; channelSolo?: number;
};
export type SeqLike = {
  enabled: boolean; length: number; bpm: number; swing: number; playing: boolean;
  channels: Array<{ source: string; steps: Array<{ active: boolean; velocity: number; note: number; probability?: number; ratchet?: number; gate?: number; accent?: boolean; micro_shift?: number }> }>;
  channelMuted?: boolean[]; channelSolo?: boolean[];
};
type Voice = { nodes: AudioNode[]; gain: GainNode; key: string; osc?: OscillatorNode[] };

const WAVES: OscillatorType[] = ["sine", "sawtooth", "square", "triangle", "sawtooth"];
const FILTER_TYPES: BiquadFilterType[] = ["lowpass", "lowpass", "highpass", "bandpass", "notch"];
const PAD_NAMES = ["Kick", "Snare", "Hat", "Clap", "Perc 1", "Perc 2", "Tom", "Shaker", "FX 1", "FX 2", "Bass", "Lead", "Chord", "Noise", "Pluck", "Fill"];

function peaksFromBuffer(buf: AudioBuffer, n = 160): number[][] {
  const buckets = Math.max(1, Math.floor(n));
  const channels = Array.from({ length: Math.max(1, buf.numberOfChannels) }, (_, c) => buf.getChannelData(c));
  const frames = channels[0]?.length ?? 0;
  if (frames === 0) return [];
  const out: number[][] = [];
  for (let i = 0; i < buckets; i++) {
    const start = Math.floor(i * frames / buckets);
    const end = Math.max(start + 1, Math.floor((i + 1) * frames / buckets));
    let mn = 0, mx = 0;
    for (const ch of channels) {
      for (let j = start; j < end && j < frames; j++) {
        const v = ch[j];
        if (!Number.isFinite(v)) continue;
        if (v < mn) mn = v;
        if (v > mx) mx = v;
      }
    }
    out.push([mn, mx]);
  }
  return out;
}
export function fakePeaks(seed = 1): number[][] {
  return Array.from({ length: 160 }, (_, i) => { const v = Math.abs(Math.sin(i * .22 + seed) * Math.cos(i * .05)) * .85; return [-v, v]; });
}

class LooperTrack {
  state = "empty"; phase = 0; recorder: MediaRecorder | null = null; chunks: Blob[] = []; mutedFrom = "playing";
  audio: HTMLAudioElement | null = null; url = ""; prevUrl = ""; startAt = 0; timer: number | undefined;
  gen = 0; stopping = false;
  constructor(public idx: number) {}
}

export class DemoEngine {
  ctx: AudioContext | null = null;
  master!: GainNode; analyser!: AnalyserNode; tap!: MediaStreamAudioDestinationNode;
  synthBus!: GainNode; filter!: BiquadFilterNode; drive!: WaveShaperNode;
  delay!: DelayNode; delayFb!: GainNode; delayMix!: GainNode;
  reverb!: ConvolverNode; reverbMix!: GainNode; chorus!: DelayNode; chorusMix!: GainNode; chorusLfo!: OscillatorNode;
  params: Record<string, number> = {};
  voices = new Map<string, Voice>();
  padBuf: Array<AudioBuffer | null> = Array(16).fill(null);
  padSrc = new Map<number, AudioBufferSourceNode>();
  padGain = new Map<number, GainNode>();
  reversedPads = new Map<number, AudioBuffer>();
  padNames = [...PAD_NAMES]; padLoaded = Array.from({ length: 16 }, (_, i) => i < 4);
  onTelemetry: ((t: Telemetry) => void) | null = null;
  onPadPeaks: ((pad: number, peaks: number[][], name: string) => void) | null = null;
  getSeq: (() => SeqLike | null) | null = null;
  playing = false; bpm = 120; swing = 0;
  schedTimer: number | undefined; teleTimer: number | undefined;
  nextStepTime = 0; nextStep = 0; barCount = 0; playGen = 0;
  loopers: LooperTrack[] = Array.from({ length: 8 }, (_, i) => new LooperTrack(i));
  resamplingPad = -1; selectedPad = 0; startedAt = 0;
  resample: { pad: number; recorder: MediaRecorder; chunks: Blob[]; timer?: number; unlimited: boolean } | null = null;
  masterRecorder: MediaRecorder | null = null; masterChunks: Blob[] = [];
  audioSettings = { deviceId: "default", deviceName: "System Default", sampleRate: 48000, bufferSize: 256, inputDevice: "default" };

  ensure() {
    if (this.ctx) { if (this.ctx.state === "suspended") void this.ctx.resume(); return this.ctx; }
    const AC = window.AudioContext || (window as unknown as { webkitAudioContext: typeof AudioContext }).webkitAudioContext;
    const ctx = new AC(); this.ctx = ctx;
    this.master = ctx.createGain(); this.master.gain.value = this.params.master_gain ?? .8;
    this.analyser = ctx.createAnalyser(); this.analyser.fftSize = 512;
    this.tap = ctx.createMediaStreamDestination();
    this.master.connect(this.analyser); this.analyser.connect(ctx.destination); this.master.connect(this.tap);
    // synth chain
    this.synthBus = ctx.createGain();
    this.filter = ctx.createBiquadFilter(); this.filter.type = "lowpass";
    this.drive = ctx.createWaveShaper();
    const curve = new Float32Array(256); for (let i = 0; i < 256; i++) { const x = i / 128 - 1; curve[i] = Math.tanh(2 * x); } this.drive.curve = curve;
    this.synthBus.connect(this.filter); this.filter.connect(this.drive);
    const out = ctx.createGain(); this.drive.connect(out); out.connect(this.master);
    // delay
    this.delay = ctx.createDelay(2); this.delayFb = ctx.createGain(); this.delayMix = ctx.createGain();
    out.connect(this.delay); this.delay.connect(this.delayFb); this.delayFb.connect(this.delay); this.delay.connect(this.delayMix); this.delayMix.connect(this.master);
    // reverb (generated impulse)
    this.reverb = ctx.createConvolver(); this.reverb.buffer = this.impulse(1.8, 2.2); this.reverbMix = ctx.createGain();
    out.connect(this.reverb); this.reverb.connect(this.reverbMix); this.reverbMix.connect(this.master);
    // chorus-ish modulated short delay
    this.chorus = ctx.createDelay(.1); this.chorus.delayTime.value = .018; this.chorusMix = ctx.createGain();
    this.chorusLfo = ctx.createOscillator(); this.chorusLfo.frequency.value = 1.4;
    const lg = ctx.createGain(); lg.gain.value = .004; this.chorusLfo.connect(lg); lg.connect(this.chorus.delayTime); this.chorusLfo.start();
    out.connect(this.chorus); this.chorus.connect(this.chorusMix); this.chorusMix.connect(this.master);
    this.applyAllParams();
    return ctx;
  }
  impulse(dur: number, decay: number) {
    const ctx = this.ctx!; const len = Math.floor(ctx.sampleRate * dur); const buf = ctx.createBuffer(2, len, ctx.sampleRate);
    for (let c = 0; c < 2; c++) { const d = buf.getChannelData(c); for (let i = 0; i < len; i++) d[i] = (Math.random() * 2 - 1) * Math.pow(1 - i / len, decay); }
    return buf;
  }
  cutoffHz() { const v = clamp(this.params.filter_cutoff ?? .7, 0, 1); return 60 * Math.pow(2, v * 8.2); }
  applyParam(p: string, v: number) {
    if (!Number.isFinite(v)) return;
    if (p === "tempo" && v <= 0) return;
    const val = p === "swing" ? clamp(v, 0, 1)
      : p === "master_gain" ? clamp(v, 0, 1)
      : p === "delay_time_beats" ? clamp(v, 0, 8)
      : p === "delay_mix" || p === "reverb_mix" || p === "chorus_mix" ? clamp(v, 0, 1)
      : p === "delay_feedback" ? clamp(v, 0, .95)
      : p === "filter_drive" ? clamp(v, 0, 1)
      : p === "reverb_size" ? clamp(v, 0, 1)
      : v;
    this.params[p] = val; if (!this.ctx) return; const t = this.ctx.currentTime;
    if (p === "filter_cutoff" || p === "filter_resonance") {
      this.filter.frequency.setTargetAtTime(this.cutoffHz(), t, .02);
      this.filter.Q.setTargetAtTime(clamp((this.params.filter_resonance ?? .3) * 14, .5, 18), t, .02);
    } else if (p === "filter_type") {
      this.filter.type = FILTER_TYPES[clamp(Math.round(val), 0, 4)];
    } else if (p === "filter_drive") { this.drive.curve = this.driveCurve(val); }
    else if (p === "delay_mix") this.delayMix.gain.setTargetAtTime(val * .7, t, .03);
    else if (p === "delay_feedback") this.delayFb.gain.setTargetAtTime(val * .85, t, .03);
    else if (p === "delay_time_beats") this.delay.delayTime.setTargetAtTime(Math.max(.02, val * 60 / (this.bpm > 0 ? this.bpm : 120)), t, .03);
    else if (p === "reverb_mix") this.reverbMix.gain.setTargetAtTime(val * .6, t, .03);
    else if (p === "reverb_size" && this.reverb) this.reverb.buffer = this.impulse(.4 + val * 3, 2);
    else if (p === "chorus_mix") this.chorusMix.gain.setTargetAtTime(val * .55, t, .03);
    else if (p === "master_gain") this.master.gain.setTargetAtTime(val, t, .02);
    else if (p === "tempo") {
      this.bpm = clamp(val, 20, 300);
      if (this.delay) this.delay.delayTime.setTargetAtTime(Math.max(.02, (this.params.delay_time_beats ?? .75) * 60 / this.bpm), t, .03);
    } else if (p === "swing") this.swing = val;
  }
  driveCurve(v: number) { const c = new Float32Array(256); const k = 1 + v * 24; for (let i = 0; i < 256; i++) { const x = i / 128 - 1; c[i] = Math.tanh(k * x) / Math.tanh(k || 1); } return c; }
  applyAllParams() { for (const [k, v] of Object.entries(this.params)) this.applyParam(k, v); }
  setParam(p: string, v: number) { this.applyParam(p, v); }

  noiseBuffer() {
    const ctx = this.ensure(); const len = ctx.sampleRate; const b = ctx.createBuffer(1, len, ctx.sampleRate); const d = b.getChannelData(0);
    for (let i = 0; i < len; i++) d[i] = Math.random() * 2 - 1; return b;
  }
  noteOn(note: number, vel = 100) {
    if (!Number.isFinite(note)) return;
    note = clamp(Math.round(note), 0, 127);
    vel = clamp(Number.isFinite(vel) ? vel : 100, 0, 127);
    const ctx = this.ensure(); const key = `${note}`; this.noteOff(note, true);
    const t = ctx.currentTime;
    const model = clamp(Math.round(this.params.synth_engine ?? 0), 0, 9);
    const pitchMod = this.params.lfo1_pitch ? Math.sin(t * (this.params.lfo1_rate ?? 2) * Math.PI * 2) * (this.params.lfo1_pitch ?? 0) * 0.5 : 0;
    const freq = midiFreq(note + (this.params.master_tune ?? 0) + pitchMod);
    const g = ctx.createGain(); const pan = ctx.createStereoPanner(); pan.pan.value = this.params.synth_pan ?? 0;
    g.connect(pan); pan.connect(this.synthBus);
    const velNorm = vel / 127;
    const velSens = clamp(this.params.vel_sens ?? .8, 0, 1);
    const velGain = (1 - velSens) + velSens * velNorm;
    const lv = clamp((this.params.synth_level ?? .8), 0, 1) * velGain;
    const a = Math.max(.002, this.params.amp_attack ?? .01), dec = Math.max(.01, this.params.amp_decay ?? .2);
    const sus = clamp(this.params.amp_sustain ?? .7, 0, 1);
    g.gain.setValueAtTime(0, t); g.gain.linearRampToValueAtTime(lv * ((this.params.osc1_level ?? .8) + (this.params.osc2_level ?? .4) + (this.params.sub_level ?? 0) + (this.params.noise_level ?? 0)) * .5, t + a);
    g.gain.linearRampToValueAtTime(Math.max(.0001, lv * sus * .5), t + a + dec);
    // mod env -> filter
    const modAmt = (this.params.mod_env_amount ?? .3) * 6000;
    try { this.filter.frequency.cancelScheduledValues(t); this.filter.frequency.setValueAtTime(Math.min(16000, this.cutoffHz() + modAmt), t);
      this.filter.frequency.exponentialRampToValueAtTime(Math.max(80, this.cutoffHz()), t + Math.max(.02, a + dec)); } catch { /* noop */ }
    const oscs: OscillatorNode[] = []; const nodes: AudioNode[] = [g, pan];
    const unisonRaw = Math.round(this.params.unison_voices ?? 1);
    const unison = model === 2 ? Math.max(5, clamp(unisonRaw, 1, 7)) : clamp(unisonRaw, 1, 7);
    const detuneCents = (this.params.unison_detune ?? .15) * 40 * (model === 2 ? 1.6 : 1);
    const width = clamp(this.params.unison_width ?? .6, 0, 1);
    const uniGain = 1 / Math.sqrt(unison);
    const mk = (wave: number, det: number, level: number, mult = 1, panPos = 0) => {
      if (level <= .001 || (unison > 1 && panPos !== 0 && width === 0)) return;
      const o = ctx.createOscillator();
      const mappedWave = model === 1 || model === 3 ? 3 : clamp(Math.round(wave), 0, 4);
      o.type = WAVES[mappedWave] ?? "sawtooth";
      o.frequency.value = freq * mult;
      o.detune.value = det;
      const og = ctx.createGain(); og.gain.value = level * uniGain;
      o.connect(og); og.connect(g); o.start(t); oscs.push(o); nodes.push(o, og);
      // stereo spread via a per-oscillator panner when unison is used
      if (unison > 1 && width > 0) {
        try {
          og.disconnect(); const p2 = ctx.createStereoPanner(); p2.pan.value = panPos * width * .85;
          og.connect(p2); p2.connect(g); nodes.push(p2);
        } catch { og.connect(g); }
      }
    };
    for (let u = 0; u < unison; u++) {
      const pos = unison > 1 ? (u / (unison - 1)) * 2 - 1 : 0;
      const det = pos * detuneCents;
      mk(this.params.osc1_wave ?? 0, det + (this.params.osc2_detune_cents ?? 0) * 0, this.params.osc1_level ?? .8, 1, pos);
      mk(this.params.osc2_wave ?? 1, det + (this.params.osc2_detune_cents ?? 0), this.params.osc2_level ?? .4, 1, pos);
      mk(0, det, this.params.sub_level ?? 0, .5, pos);
    }
    // FM: a modulation oscillator routed into each carrier's frequency.
    const fmAmt = clamp(this.params.fm_amount ?? 0, 0, 1) + (model === 4 ? .18 : model === 9 ? .1 : model === 6 ? .06 : 0);
    if (fmAmt > .01) {
      const modOsc = ctx.createOscillator(); modOsc.type = "sine";
      modOsc.frequency.value = freq * clamp(this.params.fm_ratio ?? 2, .25, 8);
      const modGain = ctx.createGain(); modGain.gain.value = freq * fmAmt * 0.5;
      modOsc.connect(modGain);
      oscs.slice(0, Math.max(1, unison)).forEach(o => { try { modGain.connect(o.frequency); } catch { /* noop */ } });
      modOsc.start(t); oscs.push(modOsc); nodes.push(modOsc, modGain);
    }
    if ((this.params.noise_level ?? 0) > .001) { const s = ctx.createBufferSource(); s.buffer = this.noiseBuffer(); s.loop = true;
      const ng = ctx.createGain(); ng.gain.value = this.params.noise_level; s.connect(ng); ng.connect(g); s.start(t); nodes.push(s as unknown as AudioNode, ng); (oscs as unknown[]).push(s); }
    this.voices.set(key, { nodes, gain: g, key, osc: oscs });
  }
  noteOff(note: number, instant = false) {
    if (!Number.isFinite(note)) return;
    note = clamp(Math.round(note), 0, 127);
    const v = this.voices.get(`${note}`); if (!v || !this.ctx) return; const t = this.ctx.currentTime; const rel = instant ? .005 : Math.max(.02, this.params.amp_release ?? .3);
    try { v.gain.gain.cancelScheduledValues(t); v.gain.gain.setTargetAtTime(0, t, rel / 4); } catch { /* noop */ }
    const oscs = v.osc || [];
    const stopDelay = instant ? 10 : rel * 1000 + 120;
    window.setTimeout(() => { oscs.forEach(o => { try { o.stop(); } catch { /* noop */ } }); }, stopDelay);
    this.voices.delete(`${note}`);
  }
  allNotesOff(instant = false) {
    [...this.voices.keys()].forEach(k => this.noteOff(Number(k), instant));
    if (this.resample?.unlimited) this.finishResample(true);
  }

  triggerPad(pad: number, vel = 100) {
    if (!Number.isInteger(pad) || pad < 0 || pad >= 16) return;
    const ctx = this.ensure(); const t = ctx.currentTime;
    const velocity = clamp(Number.isFinite(vel) ? vel : 100, 0, 127);
    this.releasePad(pad, true);
    if (this.padBuf[pad]) {
      const src = ctx.createBufferSource();
      const mode = Math.round(this.params.sample_mode ?? 0);
      if (mode === 3) {
        let rev = this.reversedPads.get(pad);
        if (!rev) {
          const orig = this.padBuf[pad]; const rb = ctx.createBuffer(orig.numberOfChannels, orig.length, orig.sampleRate);
          for (let c = 0; c < orig.numberOfChannels; c++) { const a = orig.getChannelData(c); const b = rb.getChannelData(c); for (let i = 0; i < a.length; i++) b[i] = a[a.length - 1 - i]; }
          rev = rb; this.reversedPads.set(pad, rev);
        }
        src.buffer = rev;
      } else src.buffer = this.padBuf[pad];
      const pitch = (this.params.sample_pitch ?? 0) + (this.params.sample_fine_cents ?? 0) / 100;
      src.playbackRate.value = Math.pow(2, pitch / 12);
      const velSens = clamp(this.params.sample_vel_sens ?? 1, 0, 1);
      const velGain = (1 - velSens) + velSens * velocity / 127;
      const peak = clamp((this.params.sample_gain ?? .9) * velGain, 0, 1.2);
      const a = Math.max(.002, this.params.sample_attack ?? 0), d = Math.max(.002, this.params.sample_decay ?? .1);
      const sus = clamp(this.params.sample_sustain ?? 1, 0, 1);
      const g = ctx.createGain(); const pan = ctx.createStereoPanner(); pan.pan.value = this.params.sample_pan ?? 0;
      g.gain.setValueAtTime(0, t); g.gain.linearRampToValueAtTime(peak, t + a);
      g.gain.linearRampToValueAtTime(Math.max(.0001, peak * sus), t + a + d);
      let tail: AudioNode = src;
      const fcut = clamp(this.params.sample_filter_cutoff ?? 1, 0, 1);
      const freso = clamp(this.params.sample_filter_reso ?? 0, 0, 1);
      if (fcut < .999 || freso > .001) {
        const bq = ctx.createBiquadFilter(); bq.type = "lowpass";
        bq.frequency.value = clamp(20 * Math.pow(1000, fcut), 20, ctx.sampleRate * .45);
        bq.Q.value = 0.5 + freso * freso * 20;
        src.connect(bq); tail = bq;
      }
      tail.connect(g); g.connect(pan); pan.connect(this.master);
      const buf = src.buffer;
      const startFrac = clamp(this.params.sample_start ?? 0, 0, .98);
      const endFrac = clamp(this.params.sample_end ?? 1, .02, 1);
      const loopStart = clamp(this.params.sample_loop_start ?? 0, 0, .98);
      const loopEnd = clamp(this.params.sample_loop_end ?? 1, .02, 1);
      src.start(t, startFrac * buf.duration, Math.max(.01, (endFrac - startFrac) * buf.duration));
      if (mode === 1 || mode === 2 || mode === 4) {
        src.loop = true;
        src.loopStart = loopStart * buf.duration;
        src.loopEnd = Math.max(loopStart * buf.duration + .01, loopEnd * buf.duration);
      }
      this.padSrc.set(pad, src); this.padGain.set(pad, g);
      src.onended = () => { if (this.padSrc.get(pad) === src) { this.padSrc.delete(pad); this.padGain.delete(pad); } };
      return;
    }
    // synthesized fallback per pad class
    const g = ctx.createGain(); g.connect(this.master); const v = velocity / 127;
    if (pad === 0) { // kick
      const o = ctx.createOscillator(); o.type = "sine"; o.frequency.setValueAtTime(150, t); o.frequency.exponentialRampToValueAtTime(42, t + .12);
      g.gain.setValueAtTime(v, t); g.gain.exponentialRampToValueAtTime(.001, t + .28); o.connect(g); o.start(t); o.stop(t + .3);
    } else if (pad === 2 || pad === 7) { // hat / shaker
      const s = ctx.createBufferSource(); s.buffer = this.noiseBuffer(); const f = ctx.createBiquadFilter(); f.type = "highpass"; f.frequency.value = 7000;
      g.gain.setValueAtTime(v * .7, t); g.gain.exponentialRampToValueAtTime(.001, t + (pad === 2 ? .06 : .18));
      s.connect(f); f.connect(g); s.start(t); s.stop(t + .25);
    } else if (pad === 1 || pad === 3) { // snare/clap
      const s = ctx.createBufferSource(); s.buffer = this.noiseBuffer(); const f = ctx.createBiquadFilter(); f.type = "bandpass"; f.frequency.value = 1800;
      g.gain.setValueAtTime(v * .9, t); g.gain.exponentialRampToValueAtTime(.001, t + .18); s.connect(f); f.connect(g); s.start(t); s.stop(t + .25);
      const o = ctx.createOscillator(); o.frequency.value = 190; const og = ctx.createGain(); og.gain.setValueAtTime(v * .5, t); og.gain.exponentialRampToValueAtTime(.001, t + .08); o.connect(og); og.connect(this.master); o.start(t); o.stop(t + .1);
    } else { // tone/pluck, pentatonic-ish by pad
      const semis = [0, 3, 5, 7, 10, 12, 15, 17, 19, 22, 24, 27, 29, 31, 34, 36]; const fr = 220 * Math.pow(2, semis[pad % 16] / 12);
      const o = ctx.createOscillator(); o.type = pad % 3 === 0 ? "triangle" : "sawtooth"; o.frequency.value = fr;
      const f = ctx.createBiquadFilter(); f.type = "lowpass"; f.frequency.setValueAtTime(3000, t); f.frequency.exponentialRampToValueAtTime(400, t + .3);
      g.gain.setValueAtTime(v * .55, t); g.gain.exponentialRampToValueAtTime(.001, t + .4); o.connect(f); f.connect(g); o.start(t); o.stop(t + .45);
    }
  }
  releasePad(pad: number, instant = false) {
    if (!Number.isInteger(pad) || pad < 0 || pad >= 16) return;
    const s = this.padSrc.get(pad); if (!s) return;
    const mode = Math.round(this.params.sample_mode ?? 0);
    const g = this.padGain.get(pad);
    if (mode === 0 && !instant) return; // one-shot ignores key-up
    const t = this.ctx!.currentTime;
    if (g) {
      const rel = instant ? .01 : Math.max(.005, this.params.sample_release ?? .1);
      try { g.gain.cancelScheduledValues(t); g.gain.setTargetAtTime(0, t, rel / 3); } catch { /* noop */ }
      try { s.stop(t + rel + .03); } catch { /* noop */ }
    } else {
      try { instant ? s.stop() : s.stop(this.ctx!.currentTime + .05); } catch { /* noop */ }
    }
    this.padSrc.delete(pad); this.padGain.delete(pad);
  }
  async decodeFile(file: File) {
    const ctx = this.ensure(); const ab = await file.arrayBuffer(); const buf = await ctx.decodeAudioData(ab.slice(0)); return buf;
  }
  setPadBuffer(pad: number, buf: AudioBuffer, name: string) {
    if (!Number.isInteger(pad) || pad < 0 || pad >= 16) return;
    this.padBuf[pad] = buf; this.padNames[pad] = name.replace(/\.[^.]+$/, "") || PAD_NAMES[pad]; this.padLoaded[pad] = true;
    this.onPadPeaks?.(pad, peaksFromBuffer(buf), this.padNames[pad]);
  }
  clearPad(pad: number) {
    if (!Number.isInteger(pad) || pad < 0 || pad >= 16) return;
    this.releasePad(pad, true);
    this.padBuf[pad] = null;
    this.reversedPads.delete(pad);
    this.padNames[pad] = PAD_NAMES[pad];
    this.padLoaded[pad] = false;
    if (this.resample?.pad === pad) this.finishResample(false);
  }
  markPadLoaded(pad: number, name: string) {
    if (!Number.isInteger(pad) || pad < 0 || pad >= 16) return;
    this.padLoaded[pad] = true;
    this.padNames[pad] = name.replace(/\.[^.]+$/, "") || PAD_NAMES[pad];
  }

  setPlaying(p: boolean) {
    this.ensure();
    this.playing = p;
    this.playGen++;
    window.clearInterval(this.schedTimer); this.schedTimer = undefined;
    if (p) {
      this.nextStep = 0; this.nextStepTime = this.ctx!.currentTime + .06; this.startedAt = performance.now();
      this.schedTimer = window.setInterval(() => this.schedule(), 25);
      this.startTelemetry();
      this.emitTelemetry();
    } else {
      this.allNotesOff();
      this.emitTelemetry();
    }
  }
  schedule() {
    if (!this.ctx) return;
    const bpm = this.bpm > 0 ? this.bpm : 120; const spb = 60 / bpm / 4; // 16th
    while (this.nextStepTime < this.ctx.currentTime + .14) {
      const step = this.nextStep % 64; const swingT = (step % 2 === 1) ? this.nextStepTime + this.swing * spb * .8 : this.nextStepTime;
      const delayMs = Math.max(0, (swingT - this.ctx.currentTime) * 1000);
      const gen = this.playGen;
      if (this.playing) {
        window.setTimeout(() => {
          if (!this.playing || gen !== this.playGen) return;
          const seq = this.getSeq?.();
          const len = clamp(seq?.length || 16, 1, 64);
          if (seq?.enabled && step < len) {
            const anySolo = seq.channelSolo?.some(Boolean) ?? false;
            seq.channels.forEach((ch, ci) => {
              const st = ch.steps[step]; if (!st?.active) return;
              if (seq.channelMuted?.[ci]) return;
              if (anySolo && !seq.channelSolo?.[ci]) return;
              const prob = typeof st.probability === "number" ? st.probability : 1;
              if (prob < 1 && (prob <= 0 || Math.random() > prob)) return;
              const ratchet = clamp(Math.round(st.ratchet ?? 1), 1, 4);
              const gate = clamp(st.gate ?? 1, 0.1, 2);
              const vel = clamp(Math.round((st.velocity || 100) + (st.accent ? 24 : 0)), 0, 127);
              const note = clamp(Math.round(st.note || 60), 0, 127);
              for (let r = 0; r < ratchet; r++) {
                const subDelay = delayMs + (r * spb * 1000) / ratchet;
                const hitLen = Math.max(15, (spb * 1000 * 0.9 * gate) / ratchet);
                window.setTimeout(() => {
                  if (!this.playing || gen !== this.playGen) return;
                  if (ch.source === "synth") {
                    this.noteOn(note, vel);
                    window.setTimeout(() => { if (gen === this.playGen) this.noteOff(note); }, hitLen);
                  } else {
                    const m = /^pad:(\d+)$/.exec(ch.source);
                    this.triggerPad(m ? Number(m[1]) : ci, vel);
                    window.setTimeout(() => { const p = m ? Number(m[1]) : ci; this.releasePad(p); }, hitLen);
                  }
                }, subDelay);
              }
            });
            this.emitTelemetry(step);
          } else {
            this.emitTelemetry(step < len ? step : -1);
          }
        }, delayMs);
      }
      if (step === 63) this.barCount++;
      this.nextStep++; this.nextStepTime += spb;
    }
  }
  curStep16() {
    if (!this.playing || this.nextStep === 0) return -1;
    const seq = this.getSeq?.();
    const len = seq?.enabled ? clamp(seq.length || 16, 1, 64) : 64;
    const step = ((this.nextStep - 1) % 64 + 64) % 64;
    return seq?.enabled && step >= len ? -1 : step;
  }
  emitTelemetry(forcedStep?: number) {
    if (!this.onTelemetry) return; const seq = this.getSeq?.();
    let rmsL = 0, rmsR = 0, peakL = 0, peakR = 0;
    if (this.ctx && this.analyser) { const d = new Float32Array(this.analyser.fftSize); this.analyser.getFloatTimeDomainData(d);
      let sum = 0; for (const v of d) { sum += v * v; const a = Math.abs(v); if (a > peakL) peakL = a; } rmsL = Math.sqrt(sum / d.length); rmsR = rmsL * .94; peakR = peakL * .9; }
    const step16 = forcedStep ?? this.curStep16(); const len = seq ? clamp(seq.length || 16, 1, 64) : 16;
    const eff = step16 < 0 ? 0 : step16 % Math.max(1, len);
    // looper phases advance with transport
    const barDurMs = 240000 / (this.bpm > 0 ? this.bpm : 120);
    this.loopers.forEach(l => {
      const active = l.state === "playing" || l.state === "overdubbing" || l.state === "recording" || (l.state === "muted" && (l.mutedFrom === "recording" || l.mutedFrom === "overdubbing"));
      if (active) l.phase = this.playing ? ((performance.now() - l.startAt) / barDurMs) % 1 : l.phase;
    });
    const activeNotes = [...this.voices.keys()].map(Number).filter(n => Number.isFinite(n));
    let padActiveMask = 0;
    this.padSrc.forEach((_, pad) => { if (pad >= 0 && pad < 16) padActiveMask |= (1 << pad); });
    this.onTelemetry({
      playing: this.playing, bpm: this.bpm, bar: this.barCount + 1, beat: Math.floor(Math.max(0, eff) / 4) % 4,
      step16: Math.max(0, step16), songStep: Math.max(0, step16), rmsL, rmsR, peakL, peakR,
      cpu: this.playing ? .12 + Math.min(.3, this.voices.size * .015) : .02, voices: this.voices.size + this.padSrc.size,
      looperStates: this.loopers.map(l => l.state), looperPhase: this.loopers.map(l => l.phase),
      currentStep: seq?.enabled && this.playing && step16 >= 0 ? step16 : -1, resamplingPad: this.resamplingPad, selectedPad: this.selectedPad,
      activeNotes, padActiveMask, padLoaded: [...this.padLoaded] });
  }
  startTelemetry() { if (!this.teleTimer) { this.ensure(); this.teleTimer = window.setInterval(() => this.emitTelemetry(), 33); } }

  // ---- looper demo (MediaRecorder on tap) ----
  looperAction(track: number, action: string) {
    this.ensure();
    if (!Number.isInteger(track) || track < 0 || track >= 8) return;
    const l = this.loopers[track];
    const bpm = this.bpm > 0 ? this.bpm : 120;
    const barSec = 240 / bpm;
    const clearTimer = () => { if (l.timer !== undefined) { window.clearTimeout(l.timer); l.timer = undefined; } };
    const cancelRecorder = () => {
      const rec = l.recorder; l.recorder = null;
      if (rec) {
        rec.ondataavailable = null;
        rec.onstop = null;
        if (rec.state !== "inactive") { try { rec.stop(); } catch { /* noop */ } }
      }
      l.chunks = [];
    };
    const startRecorder = () => {
      const chunks: Blob[] = [];
      l.chunks = chunks;
      try {
        const rec = new MediaRecorder(this.tap.stream);
        rec.ondataavailable = e => { if (e.data.size) chunks.push(e.data); };
        rec.start(200);
        return rec;
      } catch {
        return null;
      }
    };
    const isRecording = () => l.state === "recording" || (l.state === "muted" && l.mutedFrom === "recording");
    const isOverdubbing = () => l.state === "overdubbing" || (l.state === "muted" && l.mutedFrom === "overdubbing");

    if (action === "armRecord" || action === "record") {
      clearTimer();
      l.gen++;
      l.stopping = false;
      cancelRecorder();
      l.audio?.pause();
      if (l.url) URL.revokeObjectURL(l.url);
      if (l.prevUrl) URL.revokeObjectURL(l.prevUrl);
      l.url = ""; l.prevUrl = ""; l.audio = null; l.phase = 0; l.mutedFrom = "playing";
      l.state = "recording";
      l.startAt = performance.now();
      const rec = startRecorder();
      if (!rec) { l.state = "empty"; this.emitTelemetry(); return; }
      l.recorder = rec;
      l.timer = window.setTimeout(() => this.finishLooperRecord(track), barSec * 1000);
    } else if (action === "play") {
      if (isRecording()) { this.finishLooperRecord(track); return; }
      if (isOverdubbing()) { this.finishLooperOverdub(track, true); return; }
      if (!l.url) { l.state = "empty"; this.emitTelemetry(); return; }
      if (!l.audio) { l.audio = new Audio(l.url); l.audio.loop = true; }
      l.audio.muted = false;
      void l.audio.play().catch(() => undefined);
      l.state = "playing";
      l.startAt = performance.now() - l.phase * barSec * 1000;
    } else if (action === "overdub") {
      if (!l.url) { this.looperAction(track, "armRecord"); return; }
      if (isOverdubbing()) { this.finishLooperOverdub(track, true); return; }
      if (isRecording()) { this.finishLooperRecord(track); return; }
      clearTimer();
      l.gen++;
      l.stopping = false;
      cancelRecorder();
      if (!l.audio) { l.audio = new Audio(l.url); l.audio.loop = true; }
      l.audio.muted = false;
      void l.audio.play().catch(() => undefined);
      l.state = "overdubbing"; l.mutedFrom = "playing";
      l.startAt = performance.now() - l.phase * barSec * 1000;
      const rec = startRecorder();
      if (!rec) { l.state = l.url ? "playing" : "empty"; this.emitTelemetry(); return; }
      l.recorder = rec;
      l.timer = window.setTimeout(() => this.finishLooperOverdub(track, true), barSec * 1000);
    } else if (action === "mute") {
      if (l.state === "playing" || l.state === "overdubbing" || l.state === "recording") {
        l.mutedFrom = l.state; l.state = "muted";
        if (l.audio) l.audio.muted = true;
      }
    } else if (action === "unmute") {
      if (l.state === "muted") {
        l.state = l.mutedFrom;
        if (l.state === "playing" || l.state === "overdubbing") {
          if (l.audio) { l.audio.muted = false; void l.audio.play().catch(() => undefined); }
        }
      }
    } else if (action === "stop") {
      clearTimer();
      if (isRecording()) {
        if (l.stopping) return;
        l.stopping = true;
        const gen = ++l.gen;
        const rec = l.recorder; l.recorder = null;
        const done = () => {
          if (gen !== l.gen) return;
          l.stopping = false;
          const ok = this.applyLooperBlob(l, false);
          l.phase = 0; l.mutedFrom = "playing";
          l.state = ok ? "muted" : "empty";
          if (ok && l.audio) { l.audio.muted = true; l.audio.pause(); }
          this.emitTelemetry();
        };
        if (rec && rec.state !== "inactive") { rec.onstop = done; try { rec.stop(); } catch { done(); } } else done();
      } else if (isOverdubbing()) {
        this.finishLooperOverdub(track, false); return;
      } else {
        l.audio?.pause();
        l.phase = 0;
        if (l.url) { l.state = "muted"; l.mutedFrom = "playing"; if (l.audio) l.audio.muted = true; }
        else l.state = "empty";
      }
    } else if (action === "clear") {
      clearTimer();
      l.gen++;
      l.stopping = false;
      cancelRecorder();
      l.audio?.pause(); l.audio = null;
      if (l.url) URL.revokeObjectURL(l.url);
      if (l.prevUrl) URL.revokeObjectURL(l.prevUrl);
      l.url = ""; l.prevUrl = ""; l.state = "empty"; l.phase = 0; l.mutedFrom = "playing";
    } else if (action === "undo") {
      if (l.prevUrl) {
        const oldUrl = l.url; const prev = l.prevUrl;
        l.prevUrl = oldUrl; l.url = prev;
        const wasMuted = l.state === "muted";
        const wasActive = l.state === "playing" || l.state === "overdubbing";
        if (!l.audio) { l.audio = new Audio(l.url); l.audio.loop = true; }
        else { l.audio.pause(); l.audio.src = l.url; }
        l.phase = 0; l.startAt = performance.now(); l.mutedFrom = "playing";
        if (wasMuted) {
          l.state = "muted"; l.audio.muted = true; l.audio.pause();
        } else {
          l.state = "playing"; l.audio.muted = false;
          if (wasActive || l.state === "playing") void l.audio.play().catch(() => undefined);
        }
      }
    } else if (action === "export") {
      if (l.url) { const a = document.createElement("a"); a.href = l.url; a.download = `loop-${track + 1}.webm`; a.click(); }
    }
    this.emitTelemetry();
  }
  applyLooperBlob(l: LooperTrack, isOverdub = false): boolean {
    if (!l.chunks.length) return false;
    const blob = new Blob(l.chunks, { type: l.chunks[0].type || "audio/webm" });
    const url = URL.createObjectURL(blob);
    const oldUrl = l.url;
    if (isOverdub) {
      if (l.prevUrl) URL.revokeObjectURL(l.prevUrl);
      l.prevUrl = oldUrl;
    } else {
      if (l.prevUrl) URL.revokeObjectURL(l.prevUrl);
      if (oldUrl) URL.revokeObjectURL(oldUrl);
      l.prevUrl = "";
    }
    l.url = url;
    if (!l.audio) { l.audio = new Audio(url); l.audio.loop = true; }
    else l.audio.src = url;
    l.audio.muted = false;
    return true;
  }
  finishLooperRecord(track: number) {
    const l = this.loopers[track]; if (!l) return;
    const wasMuted = l.state === "muted" && l.mutedFrom === "recording";
    if (!(l.state === "recording" || wasMuted) || l.stopping) return;
    l.stopping = true;
    const gen = l.gen;
    if (l.timer !== undefined) { window.clearTimeout(l.timer); l.timer = undefined; }
    const rec = l.recorder; l.recorder = null;
    const done = () => {
      if (gen !== l.gen) return;
      l.stopping = false;
      const ok = this.applyLooperBlob(l, false);
      l.phase = 0; l.startAt = performance.now(); l.mutedFrom = "playing";
      if (!ok) l.state = "empty";
      else if (wasMuted) { l.state = "muted"; if (l.audio) { l.audio.muted = true; l.audio.pause(); } }
      else { l.state = "playing"; if (l.audio) { l.audio.muted = false; void l.audio.play().catch(() => undefined); } }
      this.emitTelemetry();
    };
    if (rec && rec.state !== "inactive") { rec.onstop = done; try { rec.stop(); } catch { done(); } } else done();
  }
  finishLooperOverdub(track: number, playAfter: boolean) {
    const l = this.loopers[track]; if (!l) return;
    const wasMuted = l.state === "muted" && l.mutedFrom === "overdubbing";
    if (!(l.state === "overdubbing" || wasMuted) || l.stopping) return;
    l.stopping = true;
    const gen = l.gen;
    if (l.timer !== undefined) { window.clearTimeout(l.timer); l.timer = undefined; }
    const rec = l.recorder; l.recorder = null;
    const done = () => {
      if (gen !== l.gen) return;
      l.stopping = false;
      const ok = this.applyLooperBlob(l, true);
      l.phase = 0; l.startAt = performance.now(); l.mutedFrom = "playing";
      if (!l.url) { l.state = "empty"; this.emitTelemetry(); return; }
      if (!ok) {
        l.state = wasMuted ? "muted" : (playAfter ? "playing" : "muted");
        if (l.audio) {
          l.audio.muted = l.state === "muted";
          if (l.state === "playing") void l.audio.play().catch(() => undefined);
        }
      } else if (wasMuted || !playAfter) {
        l.state = "muted";
        if (l.audio) { l.audio.muted = true; l.audio.pause(); }
      } else {
        l.state = "playing";
        if (l.audio) { l.audio.muted = false; l.audio.currentTime = 0; void l.audio.play().catch(() => undefined); }
      }
      this.emitTelemetry();
    };
    if (rec && rec.state !== "inactive") { rec.onstop = done; try { rec.stop(); } catch { done(); } } else done();
  }
  exportMaster(path: string): boolean {
    this.ensure();
    if (this.masterRecorder && this.masterRecorder.state !== "inactive") {
      const rec = this.masterRecorder; const chunks = this.masterChunks;
      const filename = (path.split(/[\\/]/).pop() || "master").replace(/\.[^.]+$/, "") + ".webm";
      rec.onstop = () => {
        this.masterRecorder = null; this.masterChunks = [];
        if (!chunks.length) return;
        const blob = new Blob(chunks, { type: chunks[0].type || "audio/webm" });
        const url = URL.createObjectURL(blob);
        const a = document.createElement("a"); a.href = url; a.download = filename; a.click();
        window.setTimeout(() => URL.revokeObjectURL(url), 1000);
      };
      try { rec.stop(); } catch { rec.onstop = null; this.masterRecorder = null; this.masterChunks = []; }
      return false;
    }
    const chunks: Blob[] = [];
    try {
      const rec = new MediaRecorder(this.tap.stream);
      rec.ondataavailable = e => { if (e.data.size) chunks.push(e.data); };
      rec.start(200);
      this.masterRecorder = rec; this.masterChunks = chunks;
      return true;
    } catch {
      this.masterRecorder = null; this.masterChunks = [];
      return false;
    }
  }
  finishResample(apply: boolean) {
    const res = this.resample;
    if (!res) return;
    this.resample = null; this.resamplingPad = -1;
    if (res.timer !== undefined) { window.clearTimeout(res.timer); res.timer = undefined; }
    if (res.recorder.state !== "inactive") {
      res.recorder.onstop = apply ? () => { void this.applyResample(res); } : null;
      try { res.recorder.stop(); } catch { if (apply) void this.applyResample(res); }
    } else if (apply) {
      void this.applyResample(res);
    }
    this.emitTelemetry();
  }
  async applyResample(res: { pad: number; chunks: Blob[] }) {
    if (!res.chunks.length) return;
    try {
      const blob = new Blob(res.chunks, { type: res.chunks[0].type || "audio/webm" });
      const f = new File([blob], `resample-${res.pad + 1}.webm`);
      const buf = await this.decodeFile(f);
      this.setPadBuffer(res.pad, buf, `Resample ${res.pad + 1}`);
    } catch { /* decode unsupported */ }
    this.emitTelemetry();
  }
  armResample(pad: number, bars: number) {
    if (!Number.isInteger(pad) || pad < 0 || pad >= 16) return;
    this.ensure();
    if (this.resample) this.finishResample(false);
    const bpm = this.bpm > 0 ? this.bpm : 120;
    const barSec = 240 / bpm;
    const unlimited = !Number.isFinite(bars) || bars <= 0;
    this.resamplingPad = pad;
    let rec: MediaRecorder;
    try { rec = new MediaRecorder(this.tap.stream); } catch { this.resamplingPad = -1; this.emitTelemetry(); return; }
    const res: { pad: number; recorder: MediaRecorder; chunks: Blob[]; timer?: number; unlimited: boolean } = { pad, recorder: rec, chunks: [], unlimited };
    rec.ondataavailable = e => { if (e.data.size) res.chunks.push(e.data); };
    try { rec.start(200); } catch { this.resamplingPad = -1; this.emitTelemetry(); return; }
    this.resample = res;
    if (!unlimited) {
      const dur = Math.max(1 / 16, bars) * barSec;
      res.timer = window.setTimeout(() => { if (this.resample === res) this.finishResample(true); }, dur * 1000);
    }
    this.emitTelemetry();
  }
  panic() {
    [...this.voices.keys()].forEach(k => this.noteOff(Number(k), true));
    this.padSrc.forEach(s => { try { s.stop(); } catch { /* noop */ } });
    this.padSrc.clear(); this.padGain.clear(); this.reversedPads.clear();
    if (this.resample) this.finishResample(false);
  }
}

export const demoEngine = new DemoEngine();
export { peaksFromBuffer };
