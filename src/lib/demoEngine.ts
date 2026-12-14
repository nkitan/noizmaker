import { clamp, midiFreq } from "./utils";

export type Telemetry = {
  playing: boolean; bpm: number; bar: number; beat: number; step16: number;
  rmsL: number; rmsR: number; peakL: number; peakR: number; cpu: number; voices: number;
  looperStates: string[]; looperPhase: number[]; currentStep: number; resamplingPad: number; selectedPad: number; songStep?: number;
  // Hardware/UI mirroring (present in desktop telemetry; absent in demo)
  params?: number[]; activeNotes?: number[]; padActiveMask?: number; padLoaded?: boolean[];
  seqChannel?: number; seqPattern?: number; seqSteps?: number[];
};
export type SeqLike = {
  enabled: boolean; length: number; bpm: number; swing: number; playing: boolean;
  channels: Array<{ source: string; steps: Array<{ active: boolean; velocity: number; note: number; probability?: number }> }>;
};
type Voice = { nodes: AudioNode[]; gain: GainNode; key: string; osc?: OscillatorNode[] };

const WAVES: OscillatorType[] = ["sine", "sawtooth", "square", "triangle"];
const PAD_NAMES = ["Kick", "Snare", "Hat", "Clap", "Perc 1", "Perc 2", "Tom", "Shaker", "FX 1", "FX 2", "Bass", "Lead", "Chord", "Noise", "Pluck", "Fill"];

function peaksFromBuffer(buf: AudioBuffer, n = 160): number[][] {
  const ch = buf.getChannelData(0); const per = Math.max(1, Math.floor(ch.length / n)); const out: number[][] = [];
  for (let i = 0; i < n; i++) { let mn = 0, mx = 0; const off = i * per;
    for (let j = 0; j < per; j += Math.max(1, Math.floor(per / 64))) { const v = ch[off + j] || 0; if (v < mn) mn = v; if (v > mx) mx = v; }
    out.push([mn, mx]); }
  return out;
}
export function fakePeaks(seed = 1): number[][] {
  return Array.from({ length: 160 }, (_, i) => { const v = Math.abs(Math.sin(i * .22 + seed) * Math.cos(i * .05)) * .85; return [-v, v]; });
}

class LooperTrack {
  state = "empty"; phase = 0; recorder: MediaRecorder | null = null; chunks: Blob[] = [];
  audio: HTMLAudioElement | null = null; url = ""; prevUrl = ""; startAt = 0; timer: number | undefined;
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
  padNames = [...PAD_NAMES]; padLoaded = Array(16).fill(false);
  onTelemetry: ((t: Telemetry) => void) | null = null;
  onPadPeaks: ((pad: number, peaks: number[][], name: string) => void) | null = null;
  getSeq: (() => SeqLike | null) | null = null;
  playing = false; bpm = 120; swing = 0;
  schedTimer: number | undefined; teleTimer: number | undefined;
  nextStepTime = 0; nextStep = 0; barCount = 0;
  loopers: LooperTrack[] = Array.from({ length: 8 }, (_, i) => new LooperTrack(i));
  resamplingPad = -1; selectedPad = 0; startedAt = 0;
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
    this.params[p] = v; if (!this.ctx) return; const t = this.ctx.currentTime;
    if (p === "filter_cutoff" || p === "filter_resonance") {
      this.filter.frequency.setTargetAtTime(this.cutoffHz(), t, .02);
      this.filter.Q.setTargetAtTime(clamp((this.params.filter_resonance ?? .3) * 14, .5, 18), t, .02);
    } else if (p === "filter_drive") { this.drive.curve = this.driveCurve(v); }
    else if (p === "delay_mix") this.delayMix.gain.setTargetAtTime(v * .7, t, .03);
    else if (p === "delay_feedback") this.delayFb.gain.setTargetAtTime(v * .85, t, .03);
    else if (p === "delay_time_beats") this.delay.delayTime.setTargetAtTime(Math.max(.02, v * 60 / (this.bpm || 120)), t, .03);
    else if (p === "reverb_mix") this.reverbMix.gain.setTargetAtTime(v * .6, t, .03);
    else if (p === "reverb_size" && this.reverb) this.reverb.buffer = this.impulse(.4 + v * 3, 2);
    else if (p === "chorus_mix") this.chorusMix.gain.setTargetAtTime(v * .55, t, .03);
    else if (p === "master_gain") this.master.gain.setTargetAtTime(v, t, .02);
    else if (p === "tempo") { this.bpm = v; if (this.delay) this.delay.delayTime.setTargetAtTime(Math.max(.02, (this.params.delay_time_beats ?? .75) * 60 / v), t, .03); }
    else if (p === "swing") this.swing = v;
  }
  driveCurve(v: number) { const c = new Float32Array(256); const k = 1 + v * 24; for (let i = 0; i < 256; i++) { const x = i / 128 - 1; c[i] = Math.tanh(k * x) / Math.tanh(k || 1); } return c; }
  applyAllParams() { for (const [k, v] of Object.entries(this.params)) this.applyParam(k, v); }
  setParam(p: string, v: number) { this.applyParam(p, v); }

  noiseBuffer() {
    const ctx = this.ensure(); const len = ctx.sampleRate; const b = ctx.createBuffer(1, len, ctx.sampleRate); const d = b.getChannelData(0);
    for (let i = 0; i < len; i++) d[i] = Math.random() * 2 - 1; return b;
  }
  noteOn(note: number, vel = 100) {
    const ctx = this.ensure(); const key = `${note}`; this.noteOff(note, true);
    const t = ctx.currentTime; const freq = midiFreq(note) * Math.pow(2, (this.params.master_tune ?? 0) / 12);
    const g = ctx.createGain(); const pan = ctx.createStereoPanner(); pan.pan.value = this.params.synth_pan ?? 0;
    g.connect(pan); pan.connect(this.synthBus);
    const lv = clamp((this.params.synth_level ?? .8), 0, 1) * (vel / 127);
    const a = Math.max(.002, this.params.amp_attack ?? .01), dec = Math.max(.01, this.params.amp_decay ?? .2);
    const sus = clamp(this.params.amp_sustain ?? .7, 0, 1);
    g.gain.setValueAtTime(0, t); g.gain.linearRampToValueAtTime(lv * ((this.params.osc1_level ?? .8) + (this.params.osc2_level ?? .4) + (this.params.sub_level ?? 0) + (this.params.noise_level ?? 0)) * .5, t + a);
    g.gain.linearRampToValueAtTime(Math.max(.0001, lv * sus * .5), t + a + dec);
    // mod env -> filter
    const modAmt = (this.params.mod_env_amount ?? .3) * 6000;
    try { this.filter.frequency.cancelScheduledValues(t); this.filter.frequency.setValueAtTime(Math.min(16000, this.cutoffHz() + modAmt), t);
      this.filter.frequency.exponentialRampToValueAtTime(Math.max(80, this.cutoffHz()), t + Math.max(.02, a + dec)); } catch { /* noop */ }
    const oscs: OscillatorNode[] = []; const nodes: AudioNode[] = [g, pan];
    const mk = (wave: number, det: number, level: number, mult = 1) => {
      if (level <= .001) return; const o = ctx.createOscillator(); o.type = WAVES[clamp(Math.round(wave), 0, 3)]; o.frequency.value = freq * mult;
      o.detune.value = det; const og = ctx.createGain(); og.gain.value = level; o.connect(og); og.connect(g); o.start(t); oscs.push(o); nodes.push(o, og);
    };
    mk(this.params.osc1_wave ?? 0, 0, this.params.osc1_level ?? .8);
    mk(this.params.osc2_wave ?? 1, this.params.osc2_detune_cents ?? 0, this.params.osc2_level ?? .4);
    mk(0, 0, this.params.sub_level ?? 0, .5);
    if ((this.params.noise_level ?? 0) > .001) { const s = ctx.createBufferSource(); s.buffer = this.noiseBuffer(); s.loop = true;
      const ng = ctx.createGain(); ng.gain.value = this.params.noise_level; s.connect(ng); ng.connect(g); s.start(t); nodes.push(s as unknown as AudioNode, ng); (oscs as unknown[]).push(s); }
    this.voices.set(key, { nodes, gain: g, key, osc: oscs });
  }
  noteOff(note: number, instant = false) {
    const v = this.voices.get(`${note}`); if (!v || !this.ctx) return; const t = this.ctx.currentTime; const rel = instant ? .005 : Math.max(.02, this.params.amp_release ?? .3);
    try { v.gain.gain.cancelScheduledValues(t); v.gain.gain.setTargetAtTime(0, t, rel / 4); } catch { /* noop */ }
    const oscs = v.osc || []; window.setTimeout(() => { oscs.forEach(o => { try { o.stop(); } catch { /* noop */ } }); }, rel * 1000 + 120);
    this.voices.delete(`${note}`);
  }
  allNotesOff() { [...this.voices.keys()].forEach(k => this.noteOff(Number(k))); }

  triggerPad(pad: number, vel = 100) {
    const ctx = this.ensure(); const t = ctx.currentTime;
    this.releasePad(pad, true);
    if (this.padBuf[pad]) {
      const src = ctx.createBufferSource(); src.buffer = this.padBuf[pad];
      const pitch = this.params.sample_pitch ?? 0; src.playbackRate.value = Math.pow(2, pitch / 12);
      const g = ctx.createGain(); const pan = ctx.createStereoPanner();
      g.gain.value = clamp((this.params.sample_gain ?? .9) * vel / 127, 0, 1.2); pan.pan.value = this.params.sample_pan ?? 0;
      src.connect(g); g.connect(pan); pan.connect(this.master); src.start(t, clamp(this.params.sample_start ?? 0, 0, .9) * this.padBuf[pad].duration);
      const mode = Math.round(this.params.sample_mode ?? 0); if (mode === 2) src.loop = true;
      this.padSrc.set(pad, src); src.onended = () => this.padSrc.delete(pad); return;
    }
    // synthesized fallback per pad class
    const g = ctx.createGain(); g.connect(this.master); const v = vel / 127;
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
    const s = this.padSrc.get(pad); if (s) { try { instant ? s.stop() : s.stop(this.ctx!.currentTime + .05); } catch { /* noop */ } this.padSrc.delete(pad); }
  }
  async decodeFile(file: File) {
    const ctx = this.ensure(); const ab = await file.arrayBuffer(); const buf = await ctx.decodeAudioData(ab.slice(0)); return buf;
  }
  setPadBuffer(pad: number, buf: AudioBuffer, name: string) {
    this.padBuf[pad] = buf; this.padNames[pad] = name.replace(/\.[^.]+$/, ""); this.padLoaded[pad] = true;
    this.onPadPeaks?.(pad, peaksFromBuffer(buf), this.padNames[pad]);
  }

  setPlaying(p: boolean) {
    this.ensure(); this.playing = p;
    if (p) { this.nextStep = 0; this.nextStepTime = this.ctx!.currentTime + .06; this.startedAt = performance.now();
      window.clearInterval(this.schedTimer); this.schedTimer = window.setInterval(() => this.schedule(), 25);
      window.clearInterval(this.teleTimer); this.teleTimer = window.setInterval(() => this.emitTelemetry(), 33); this.emitTelemetry();
    } else { window.clearInterval(this.schedTimer); window.clearInterval(this.teleTimer); this.allNotesOff(); this.emitTelemetry(); }
  }
  schedule() {
    if (!this.ctx) return; const seq = this.getSeq?.();
    const bpm = this.bpm || 120; const spb = 60 / bpm / 4; // 16th
    while (this.nextStepTime < this.ctx.currentTime + .14) {
      const step = this.nextStep % 64; const swingT = (step % 2 === 1) ? this.nextStepTime + this.swing * spb * .8 : this.nextStepTime;
      const delayMs = Math.max(0, (swingT - this.ctx.currentTime) * 1000);
      if (this.playing && seq?.enabled) {
        const s = seq.channels; const len = clamp(seq.length || 16, 1, 64);
        const inLen = step < len;
        window.setTimeout(() => { if (!this.playing) return;
          s.forEach((ch, ci) => { const st = ch.steps[step]; if (!st?.active || !inLen) return;
            if ((st.probability ?? 1) < 1 && Math.random() > (st.probability ?? 1)) return;
            if (ch.source === "synth") { this.noteOn(st.note || 60, st.velocity || 100); window.setTimeout(() => this.noteOff(st.note || 60), spb * 700); }
            else { const m = /^pad:(\d+)$/.exec(ch.source); this.triggerPad(m ? Number(m[1]) : ci, st.velocity || 100); } });
          this.emitTelemetry(step);
        }, delayMs);
      } else if (this.playing) { window.setTimeout(() => this.emitTelemetry(step), delayMs); }
      if (step === 63) this.barCount++;
      this.nextStep++; this.nextStepTime += spb;
    }
  }
  curStep16() { if (!this.playing) return -1; const seq = this.getSeq?.(); const len = seq?.enabled ? clamp(seq.length || 16, 1, 64) : 64; return ((this.nextStep - 1) % 64 + 64) % 64 >= len && seq?.enabled ? -1 : ((this.nextStep - 1) % 64 + 64) % 64; }
  emitTelemetry(forcedStep?: number) {
    if (!this.onTelemetry) return; const seq = this.getSeq?.();
    let rmsL = 0, rmsR = 0, peakL = 0, peakR = 0;
    if (this.ctx && this.analyser) { const d = new Float32Array(this.analyser.fftSize); this.analyser.getFloatTimeDomainData(d);
      let sum = 0; for (const v of d) { sum += v * v; const a = Math.abs(v); if (a > peakL) peakL = a; } rmsL = Math.sqrt(sum / d.length); rmsR = rmsL * .94; peakR = peakL * .9; }
    const step16 = forcedStep ?? this.curStep16(); const len = seq ? clamp(seq.length || 16, 1, 64) : 16;
    const eff = step16 < 0 ? 0 : step16 % Math.max(1, len);
    // looper phases advance with transport
    const barDurMs = 240000 / (this.bpm || 120);
    this.loopers.forEach(l => { if (l.state === "playing" || l.state === "overdubbing" || l.state === "recording") l.phase = this.playing ? ((performance.now() - l.startAt) / barDurMs) % 1 : l.phase; });
    this.onTelemetry({
      playing: this.playing, bpm: this.bpm, bar: this.barCount + 1, beat: Math.floor(Math.max(0, eff) / 4) % 4,
      step16: Math.max(0, step16), songStep: Math.max(0, step16), rmsL, rmsR, peakL, peakR,
      cpu: this.playing ? .12 + Math.min(.3, this.voices.size * .015) : .02, voices: this.voices.size + this.padSrc.size,
      looperStates: this.loopers.map(l => l.state), looperPhase: this.loopers.map(l => l.phase),
      currentStep: seq?.enabled && this.playing ? step16 : -1, resamplingPad: this.resamplingPad, selectedPad: this.selectedPad, });
  }
  startTelemetry() { if (!this.teleTimer) { this.ensure(); this.teleTimer = window.setInterval(() => this.emitTelemetry(), 33); } }

  // ---- looper demo (MediaRecorder on tap) ----
  looperAction(track: number, action: string) {
    const ctx = this.ensure(); const l = this.loopers[track]; if (!l) return;
    const barSec = 240 / (this.bpm || 120);
    const stopRec = (cb?: () => void) => {
      if (l.recorder && l.recorder.state !== "inactive") { l.recorder.onstop = () => { cb?.(); }; try { l.recorder.stop(); } catch { /* noop */ } } else cb?.();
    };
    if (action === "armRecord" || action === "record") {
      l.state = "recording"; l.chunks = []; l.prevUrl = l.url;
      try { l.recorder = new MediaRecorder(this.tap.stream); l.recorder.ondataavailable = e => { if (e.data.size) l.chunks.push(e.data); }; l.recorder.start(200); } catch { l.recorder = null; }
      l.startAt = performance.now(); if (this.playing) { /* will finish at bar */ }
      window.clearTimeout(l.timer); l.timer = window.setTimeout(() => this.finishLooperRecord(track), barSec * 1000);
    } else if (action === "play") {
      if (l.url && !l.audio) { l.audio = new Audio(l.url); l.audio.loop = true; }
      l.audio?.play().catch(() => undefined); l.state = "playing"; l.startAt = performance.now() - l.phase * barSec * 1000;
    } else if (action === "overdub") {
      if (!l.url) { this.looperAction(track, "armRecord"); return; }
      l.state = "overdubbing"; l.audio?.play().catch(() => undefined); l.chunks = [];
      try { l.recorder = new MediaRecorder(this.tap.stream); l.recorder.ondataavailable = e => { if (e.data.size) l.chunks.push(e.data); }; l.recorder.start(200); } catch { /* noop */ }
      l.startAt = performance.now();
      window.clearTimeout(l.timer); l.timer = window.setTimeout(() => { stopRec(() => { this.applyLooperBlob(l, true); l.state = "playing"; l.audio?.play().catch(() => undefined); }); }, barSec * 1000);
    } else if (action === "mute" || action === "unmute") {
      const muted = action === "mute"; if (l.audio) l.audio.muted = muted; l.state = muted ? "muted" : (l.url ? "playing" : "empty");
    } else if (action === "stop") { l.audio?.pause(); if (l.state !== "empty") l.state = l.url ? "playing" : "empty"; l.audio?.pause(); l.phase = 0; }
    else if (action === "clear") { window.clearTimeout(l.timer); l.audio?.pause(); l.audio = null; if (l.url) URL.revokeObjectURL(l.url); l.url = ""; l.prevUrl = ""; l.state = "empty"; l.phase = 0; }
    else if (action === "undo") { if (l.prevUrl) { const old = l.url; l.url = l.prevUrl; l.prevUrl = old; if (l.audio) { l.audio.src = l.url; } l.state = l.url ? "playing" : "empty"; } }
    else if (action === "export") { if (l.url) { const a = document.createElement("a"); a.href = l.url; a.download = `loop-${track + 1}.webm`; a.click(); } }
    void ctx; this.emitTelemetry();
  }
  applyLooperBlob(l: LooperTrack, isOverdub = false) {
    if (!l.chunks.length) return; const blob = new Blob(l.chunks, { type: l.chunks[0].type || "audio/webm" });
    const url = URL.createObjectURL(blob); l.prevUrl = l.url; l.url = url;
    if (!l.audio) { l.audio = new Audio(url); l.audio.loop = true; } else l.audio.src = url;
    void isOverdub;
  }
  finishLooperRecord(track: number) {
    const l = this.loopers[track]; if (!l || l.state !== "recording") return;
    const done = () => { this.applyLooperBlob(l); l.state = "playing"; l.startAt = performance.now(); l.audio?.play().catch(() => undefined); this.emitTelemetry(); };
    if (l.recorder && l.recorder.state !== "inactive") { l.recorder.onstop = done; try { l.recorder.stop(); } catch { done(); } } else done();
  }
  armResample(pad: number, bars: number) {
    this.ensure(); this.resamplingPad = pad; const barSec = 240 / (this.bpm || 120); const dur = Math.max(1, bars || 1) * barSec;
    const rec = (() => { try { return new MediaRecorder(this.tap.stream); } catch { return null; } })(); const chunks: Blob[] = [];
    if (rec) { rec.ondataavailable = e => { if (e.data.size) chunks.push(e.data); }; rec.start(200); }
    window.setTimeout(async () => { this.resamplingPad = -1; this.emitTelemetry();
      if (rec && rec.state !== "inactive") { rec.onstop = async () => { try { const blob = new Blob(chunks, { type: chunks[0]?.type || "audio/webm" }); const f = new File([blob], `resample-${pad + 1}.webm`); const buf = await this.decodeFile(f); this.setPadBuffer(pad, buf, `Resample ${pad + 1}`); } catch { /* decode unsupported */ } }; try { rec.stop(); } catch { /* noop */ } }
    }, dur * 1000);
    this.emitTelemetry();
  }
  panic() { this.allNotesOff(); this.padSrc.forEach(s => { try { s.stop(); } catch { /* noop */ } }); this.padSrc.clear(); }
}

export const demoEngine = new DemoEngine();
export { peaksFromBuffer };
