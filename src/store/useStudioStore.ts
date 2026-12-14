import { create } from "zustand";
import { initBridge, sendCommand, getHardwareStatus, getPadPeaks, isTauri, demoEngine, normalizeProject, type AudioSettings, type HardwareStatus, type Telemetry } from "../lib/tauriBridge";
import { fakePeaks } from "../lib/demoEngine";
import { clamp } from "../lib/utils";

export type ParamId = string;
export type ParamDef = { id: string; label: string; min: number; max: number; def: number; group: string; unit?: string; step?: number };
export const PARAM_DEFS: ParamDef[] = [
  { id: "osc1_wave", label: "Wave", min: 0, max: 3, def: 0, group: "OSC 1", step: 1 },
  { id: "osc1_level", label: "Level", min: 0, max: 1, def: .8, group: "OSC 1" },
  { id: "osc2_wave", label: "Wave", min: 0, max: 3, def: 1, group: "OSC 2", step: 1 },
  { id: "osc2_level", label: "Level", min: 0, max: 1, def: .45, group: "OSC 2" },
  { id: "osc2_detune_cents", label: "Detune", min: -100, max: 100, def: 7, group: "OSC 2", unit: "¢" },
  { id: "sub_level", label: "Sub", min: 0, max: 1, def: .25, group: "OSC" },
  { id: "noise_level", label: "Noise", min: 0, max: 1, def: .05, group: "OSC" },
  { id: "master_tune", label: "Tune", min: -12, max: 12, def: 0, group: "OSC", unit: "st" },
  { id: "glide", label: "Glide", min: 0, max: 1, def: 0, group: "OSC" },
  { id: "filter_cutoff", label: "Cutoff", min: 0, max: 1, def: .72, group: "FILTER" },
  { id: "filter_resonance", label: "Reso", min: 0, max: 1, def: .35, group: "FILTER" },
  { id: "filter_drive", label: "Drive", min: 0, max: 1, def: .15, group: "FILTER" },
  { id: "filter_mix", label: "Mix", min: 0, max: 1, def: 1, group: "FILTER" },
  { id: "amp_attack", label: "Attack", min: 0, max: 2, def: .01, group: "AMP ENV", unit: "s" },
  { id: "amp_decay", label: "Decay", min: 0, max: 2, def: .25, group: "AMP ENV", unit: "s" },
  { id: "amp_sustain", label: "Sustain", min: 0, max: 1, def: .65, group: "AMP ENV" },
  { id: "amp_release", label: "Release", min: 0, max: 2, def: .35, group: "AMP ENV", unit: "s" },
  { id: "mod_attack", label: "Attack", min: 0, max: 2, def: .02, group: "MOD ENV", unit: "s" },
  { id: "mod_decay", label: "Decay", min: 0, max: 2, def: .3, group: "MOD ENV", unit: "s" },
  { id: "mod_sustain", label: "Sustain", min: 0, max: 1, def: 0, group: "MOD ENV" },
  { id: "mod_release", label: "Release", min: 0, max: 2, def: .3, group: "MOD ENV", unit: "s" },
  { id: "mod_env_amount", label: "Mod Amt → Filter", min: 0, max: 1, def: .45, group: "MOD ENV" },
  { id: "lfo1_rate", label: "Rate", min: 0, max: 20, def: 2, group: "LFO 1", unit: "Hz" },
  { id: "lfo1_amount", label: "Amount", min: 0, max: 1, def: .1, group: "LFO 1" },
  { id: "lfo2_rate", label: "Rate", min: 0, max: 20, def: 5.5, group: "LFO 2", unit: "Hz" },
  { id: "lfo2_amount", label: "Amount", min: 0, max: 1, def: 0, group: "LFO 2" },
  { id: "chorus_mix", label: "Chorus", min: 0, max: 1, def: .12, group: "FX" },
  { id: "delay_time_beats", label: "Delay Time", min: 0, max: 4, def: .75, group: "FX", unit: "b" },
  { id: "delay_feedback", label: "Feedback", min: 0, max: .9, def: .35, group: "FX" },
  { id: "delay_mix", label: "Delay Mix", min: 0, max: 1, def: .18, group: "FX" },
  { id: "reverb_size", label: "Reverb Size", min: 0, max: 1, def: .5, group: "FX" },
  { id: "reverb_mix", label: "Reverb Mix", min: 0, max: 1, def: .22, group: "FX" },
  { id: "synth_level", label: "Synth Level", min: 0, max: 1, def: .8, group: "OUTPUT" },
  { id: "synth_pan", label: "Pan", min: -1, max: 1, def: 0, group: "OUTPUT" },
  { id: "sample_start", label: "Start", min: 0, max: 1, def: 0, group: "SAMPLE" },
  { id: "sample_end", label: "End", min: 0, max: 1, def: 1, group: "SAMPLE" },
  { id: "sample_pitch", label: "Pitch", min: -12, max: 12, def: 0, group: "SAMPLE", unit: "st" },
  { id: "sample_attack", label: "Attack", min: 0, max: 1, def: 0, group: "SAMPLE" },
  { id: "sample_release", label: "Release", min: 0, max: 2, def: .1, group: "SAMPLE", unit: "s" },
  { id: "sample_pan", label: "Pan", min: -1, max: 1, def: 0, group: "SAMPLE" },
  { id: "sample_gain", label: "Gain", min: 0, max: 1, def: .9, group: "SAMPLE" },
  { id: "sample_mode", label: "Mode", min: 0, max: 3, def: 0, group: "SAMPLE", step: 1 },
  { id: "swing", label: "Swing", min: 0, max: 1, def: 0, group: "GLOBAL" },
  { id: "master_gain", label: "Master", min: 0, max: 1, def: .8, group: "GLOBAL" },
  { id: "tempo", label: "Tempo", min: 40, max: 240, def: 122, group: "GLOBAL", step: 1 },
];
export const paramDef = (id: string) => PARAM_DEFS.find(p => p.id === id)!;

export type Step = { active: boolean; velocity: number; note: number; probability: number };
export type Channel = { name: string; source: string; muted: boolean; steps: Step[] };
export type Pad = { name: string; loaded: boolean; color: string; sampleParams?: Record<string, number> };
export type Mode = "looper" | "sampler" | "sequencer";

const mkSteps = (): Step[] => Array.from({ length: 64 }, () => ({ active: false, velocity: 100, note: 60, probability: 1 }));
function presetPattern(): Channel[] {
  const names = ["Synth Lead", "Kick", "Snare", "Hat", "Chord Pad", "Perc", "Bass Synth", "Pluck"];
  const sources = ["synth", "pad:0", "pad:1", "pad:2", "pad:11", "pad:5", "synth", "pad:14"];
  const chans: Channel[] = names.map((name, i) => ({ name, source: sources[i], muted: false, steps: mkSteps() }));
  const set = (c: number, s: number, note = 60, vel = 100) => { chans[c].steps[s] = { active: true, velocity: vel, note, probability: 1 }; };
  [0, 4, 8, 12].forEach(s => set(1, s, 36, 115)); [4, 12].forEach(s => set(2, s, 38, 105));
  for (let s = 0; s < 16; s += 2) set(3, s, 42, s % 4 === 0 ? 90 : 55);
  [0, 3, 6, 8, 11, 14].forEach((s, i) => set(0, s, [60, 63, 67, 70, 67, 63][i], 95));
  [0, 8].forEach(s => [48, 52, 55].forEach(n => set(4, s, n, 70))); [2, 6, 10, 14].forEach((s, i) => set(6, s, [36, 36, 41, 43][i], 100));
  [1, 5, 9, 13].forEach(s => set(5, s, 45, 75)); [2, 7, 12, 15].forEach((s, i) => set(7, s, [72, 74, 76, 79][i], 85));
  return chans;
}
const emptyPattern = () => presetPattern(), mkPatterns = () => Array.from({ length: 8 }, (_, i) => i === 0 ? presetPattern() : Array.from({ length: 8 }, (_, c) => ({ name: ["Synth Lead", "Kick", "Snare", "Hat", "Chord Pad", "Perc", "Bass Synth", "Pluck"][c], source: ["synth", "pad:0", "pad:1", "pad:2", "pad:11", "pad:5", "synth", "pad:14"][c], muted: false, steps: mkSteps() })));
const PAD_COLORS = ["#f97316", "#facc15", "#38bdf8", "#a3e635", "#fb7185", "#c084fc", "#2dd4bf", "#fbbf24", "#94a3b8", "#94a3b8", "#f97316", "#38bdf8", "#a3e635", "#fb7185", "#2dd4bf", "#facc15"];
const PAD_NAMES = ["Kick", "Snare", "Hat", "Clap", "Perc 1", "Perc 2", "Tom", "Shaker", "FX 1", "FX 2", "Bass", "Lead", "Chord", "Noise", "Pluck", "Fill"];

type State = {
  params: Record<string, number>; playing: boolean; bpm: number; swing: number; masterGain: number; mode: Mode;
  pads: Pad[]; padPeaks: number[][][]; selectedPad: number; metroOn: boolean;
  looperTracks: Array<{ state: string; phase: number }>;
  patterns: Channel[][]; activePattern: number; selectedChannel: number; seqEnabled: boolean; seqLength: number;
  selectedStep: { channel: number; step: number } | null;
  telemetry: Telemetry; hardware: HardwareStatus; audioSettings: AudioSettings; settingsOpen: boolean;
  octave: number; activeNotes: number[]; projectName: string; saveMsg: string;
  init: () => void; setParam: (id: string, v: number) => void; setPlaying: (p: boolean) => void; togglePlay: () => void;
  setBpm: (bpm: number) => void; setMode: (m: Mode) => void; selectPad: (i: number) => void;
  triggerPad: (i: number, vel?: number) => void; releasePad: (i: number) => void; loadPadFile: (i: number, f: File) => Promise<void>; loadPadPath: (i: number, path: string) => Promise<void>;
  clearPad: (i: number) => void; armResample: (i: number, bars?: number) => void;
  noteOn: (note: number, vel?: number) => void; noteOff: (note: number) => void;
  looperAction: (track: number, action: string) => void;
  toggleSeq: (on?: boolean) => void; setSeqLength: (n: number) => void; selectPattern: (p: number) => void; selectChannel: (c: number) => void;
  setChannelSource: (c: number, src: string) => void; setStep: (c: number, s: number, patch: Partial<Step>) => void; clearPattern: () => void;
  setHardware: (h: HardwareStatus) => void; setAudioSettings: (s: Partial<AudioSettings>) => Promise<void>; refreshAudioSettings: () => Promise<void>;
  setOctave: (o: number) => void; setSettingsOpen: (o: boolean) => void; saveProject: (path?: string) => Promise<void>; openProjectDemo: () => void; openProject: (path?: string) => Promise<void>; panic: () => void;
  tapTempo: () => void;
};
let tapTimes: number[] = []; let bridgeInited = false;

export const useStudio = create<State>((set, get) => {
  const params: Record<string, number> = {}; PARAM_DEFS.forEach(d => params[d.id] = d.def);
  return {
    params, playing: false, bpm: 122, swing: 0, masterGain: .8, mode: "sequencer",
    pads: PAD_NAMES.map((name, i) => ({ name, loaded: i < 4, color: PAD_COLORS[i] })),
    padPeaks: Array.from({ length: 16 }, (_, i) => fakePeaks(i + 1)), selectedPad: 0, metroOn: false,
    looperTracks: Array.from({ length: 8 }, () => ({ state: "empty", phase: 0 })),
    patterns: mkPatterns(), activePattern: 0, selectedChannel: 0, seqEnabled: true, seqLength: 16, selectedStep: null,
    telemetry: { playing: false, bpm: 122, bar: 1, beat: 0, step16: 0, rmsL: 0, rmsR: 0, peakL: 0, peakR: 0, cpu: 0, voices: 0, looperStates: Array(8).fill("empty"), looperPhase: Array(8).fill(0), currentStep: -1, resamplingPad: -1, selectedPad: 0 },
    hardware: { connected: false, name: "Launchkey MK4", mode: "—", demo: !isTauri() }, audioSettings: { deviceId: "default", deviceName: "System Default", sampleRate: 48000, bufferSize: 256, inputDevice: "default", devices: ["System Default", "USB Audio Interface", "Launchkey MK4"], inputDevices: ["System Default", "USB Audio Interface"] },
    settingsOpen: false, octave: 4, activeNotes: [], projectName: "Untitled — Launchloop Studio", saveMsg: "",
    init: () => {
      if (bridgeInited) return; bridgeInited = true;
      Object.entries(get().params).forEach(([k, v]) => { demoEngine.params[k] = v; void sendCommand({ type: "setParam", param: k, value: v }); });
      void sendCommand({ type: "setMode", mode: get().mode });
      void sendCommand({ type: "syncHardwareSeq", channel: get().selectedChannel, pattern: get().activePattern, seqEnabled: get().seqEnabled });
      initBridge({
        onTelemetry: t => {
          const s = get();
          const patch: Partial<State> = {
            telemetry: t,
            looperTracks: t.looperStates.map((st, i) => ({ state: st, phase: t.looperPhase[i] ?? 0 })),
            playing: t.playing,
          };
          if (t.bpm) patch.bpm = Math.round(t.bpm);
          // Hardware/UI mirroring (desktop telemetry only; demo leaves these undefined)
          if (t.params) {
            const params = { ...s.params };
            PARAM_DEFS.forEach((d, i) => {
              const v = t.params![i];
              if (typeof v === "number" && Number.isFinite(v)) params[d.id] = clamp(v, d.min, d.max);
            });
            patch.params = params;
            patch.bpm = Math.round(t.bpm || s.bpm);
            patch.swing = params.swing; patch.masterGain = params.master_gain;
          }
          if (t.activeNotes) patch.activeNotes = t.activeNotes.filter(n => n >= 0 && n <= 127);
          if (typeof t.selectedPad === "number") patch.selectedPad = clamp(t.selectedPad, 0, 15);
          if (t.padLoaded && t.padLoaded.length === 16 && t.padLoaded.some((v, i) => v !== s.pads[i].loaded)) {
            patch.pads = s.pads.map((pad, i) => pad.loaded === t.padLoaded![i] ? pad : { ...pad, loaded: t.padLoaded![i] });
          }
          if (t.seqChannel !== undefined) patch.selectedChannel = t.seqChannel;
          if (t.seqPattern !== undefined) patch.activePattern = t.seqPattern;
          if (t.seqSteps && t.seqSteps.length === 8) {
            const pat = t.seqPattern ?? s.activePattern;
            const chn = t.seqChannel ?? s.selectedChannel;
            const cur = s.patterns[pat]?.[chn];
            if (cur) {
              let changed = false;
              const steps = cur.steps.map((st, i) => {
                const on = ((t.seqSteps![i >> 3] >> (i & 7)) & 1) === 1;
                if (on !== st.active) changed = true;
                return on === st.active ? st : { ...st, active: on };
              });
              if (changed) {
                patch.patterns = s.patterns.map((p, pi) => pi !== pat ? p : p.map((c, ci) => ci !== chn ? c : { ...c, steps }));
              }
            }
          }
          set(patch);
        },
        getSequencer: () => { const s = get(); return { enabled: s.seqEnabled, length: s.seqLength, bpm: s.bpm, swing: s.swing, playing: s.playing, channels: s.patterns[s.activePattern].map(c => ({ source: c.source, steps: c.steps })) }; },
        onPadPeaks: (pad, peaks, name) => set(st => { const pads = [...st.pads]; pads[pad] = { ...pads[pad], loaded: true, name: name || pads[pad].name }; const pp = [...st.padPeaks]; pp[pad] = peaks; return { pads, padPeaks: pp }; }),
      });
      void get().refreshAudioSettings(); void getHardwareStatus().then(h => set({ hardware: h }));
      window.setInterval(() => { void getHardwareStatus().then(h => set({ hardware: h })); }, 2000);
    },
    setParam: (id, v) => { const d = paramDef(id); const val = clamp(v, d.min, d.max); set(s => ({ params: { ...s.params, [id]: val }, ...(id === "tempo" ? { bpm: val } : {}), ...(id === "master_gain" ? { masterGain: val, params: { ...s.params, [id]: val } } : {}), ...(id === "swing" ? { swing: val } : {}) })); void sendCommand({ type: "setParam", param: id, value: val }); if (id === "tempo") void sendCommand({ type: "setTempo", bpm: val }); },
    setPlaying: p => { set({ playing: p }); void sendCommand({ type: "setPlaying", playing: p }); if (!p) set({ activeNotes: [] }); },
    togglePlay: () => get().setPlaying(!get().playing),
    setBpm: bpm => { const v = clamp(Math.round(bpm), 40, 240); set(s => ({ bpm: v, params: { ...s.params, tempo: v } })); void sendCommand({ type: "setTempo", bpm: v }); void sendCommand({ type: "setParam", param: "tempo", value: v }); },
    setMode: m => { set({ mode: m }); void sendCommand({ type: "setMode", mode: m }); },
    selectPad: i => { const s = get(); const prev = s.pads[s.selectedPad].sampleParams; const cur = s.pads[i].sampleParams;
      if (prev) { const pads = [...s.pads]; pads[s.selectedPad] = { ...pads[s.selectedPad], sampleParams: { sample_start: s.params.sample_start, sample_end: s.params.sample_end, sample_pitch: s.params.sample_pitch, sample_attack: s.params.sample_attack, sample_release: s.params.sample_release, sample_pan: s.params.sample_pan, sample_gain: s.params.sample_gain, sample_mode: s.params.sample_mode } }; set({ pads }); }
      const next = cur ? { ...s.params, ...cur } : s.params; set({ selectedPad: i, params: next }); if (cur) Object.entries(cur).forEach(([k, v]) => void sendCommand({ type: "setParam", param: k, value: v })); void sendCommand({ type: "selectPad", pad: i }); },
    triggerPad: (i, vel = 100) => { set({ selectedPad: i }); void sendCommand({ type: "selectPad", pad: i }); void sendCommand({ type: "triggerPad", pad: i, velocity: vel }); },
    releasePad: i => void sendCommand({ type: "releasePad", pad: i }),
    loadPadFile: async (i, f) => {
      if (!isTauri()) { try { const buf = await demoEngine.decodeFile(f); demoEngine.setPadBuffer(i, buf, f.name); set(s => { const pads = [...s.pads]; pads[i] = { ...pads[i], loaded: true, name: f.name.replace(/\.[^.]+$/, "") }; return { pads }; }); return; } catch { /* fall through */ } }
      // Tauri v2 webviews expose no File.path; the HTML picker can only run
      // in the browser. Desktop loading uses drag-and-drop paths instead.
      const path = (f as File & { path?: string }).path;
      if (!path) { set({ saveMsg: "Desktop: drag & drop a WAV file onto a pad to load it" }); window.setTimeout(() => set({ saveMsg: "" }), 3500); return; }
      await get().loadPadPath(i, path);
    },
    loadPadPath: async (i, path) => {
      try {
        await sendCommand({ type: "loadSample", pad: i, path });
      } catch (e) {
        set({ saveMsg: `Sample load failed: ${String(e)}` }); window.setTimeout(() => set({ saveMsg: "" }), 4000); return;
      }
      set(s => { const pads = [...s.pads]; pads[i] = { ...pads[i], loaded: true, name: path.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, "") || pads[i].name }; return { pads }; });
      try { const peaks = await getPadPeaks(i); set(s => { const pp = [...s.padPeaks]; pp[i] = peaks; return { padPeaks: pp }; }); } catch { /* peaks optional */ }
    },
    clearPad: i => { set(s => { const pads = [...s.pads]; pads[i] = { ...pads[i], loaded: false, name: PAD_NAMES[i] }; return { pads }; }); void sendCommand({ type: "clearPad", pad: i }); },
    armResample: (i, bars = 1) => { set({ selectedPad: i }); void sendCommand({ type: "armResample", pad: i, bars }); },
    noteOn: (note, vel = 100) => { set(s => ({ activeNotes: s.activeNotes.includes(note) ? s.activeNotes : [...s.activeNotes, note] })); void sendCommand({ type: "noteOn", channel: 0, note, velocity: vel }); },
    noteOff: note => { set(s => ({ activeNotes: s.activeNotes.filter(n => n !== note) })); void sendCommand({ type: "noteOff", channel: 0, note }); },
    looperAction: (track, action) => { void sendCommand({ type: "looper", track, action }); if (!isTauri()) setTimeout(() => { /* telemetry drives state */ }, 50); },
    toggleSeq: on => { const v = on ?? !get().seqEnabled; set({ seqEnabled: v }); void sendCommand({ type: "sequencerToggle", enabled: v }); void sendCommand({ type: "syncHardwareSeq", channel: get().selectedChannel, pattern: get().activePattern, seqEnabled: v }); },
    setSeqLength: n => { const v = clamp(n, 1, 64); set({ seqLength: v }); void sendCommand({ type: "sequencerLength", steps: v }); },
    selectPattern: p => { set({ activePattern: clamp(p, 0, 7) }); void sendCommand({ type: "selectPattern", pattern: p }); void sendCommand({ type: "syncHardwareSeq", channel: get().selectedChannel, pattern: clamp(p, 0, 7) }); },
    selectChannel: c => { set({ selectedChannel: c }); void sendCommand({ type: "selectChannel", channel: c }); void sendCommand({ type: "syncHardwareSeq", channel: c, pattern: get().activePattern }); },
    setChannelSource: (c, src) => { set(s => { const patterns = s.patterns.map((pat, pi) => pi === s.activePattern ? pat.map((ch, ci) => ci === c ? { ...ch, source: src } : ch) : pat); return { patterns }; }); void sendCommand({ type: "setChannelSource", channel: c, source: src }); },
    setStep: (c, sIdx, patch) => { set(s => { const patterns = s.patterns.map((pat, pi) => pi !== s.activePattern ? pat : pat.map((ch, ci) => ci !== c ? ch : { ...ch, steps: ch.steps.map((st, si) => si === sIdx ? { ...st, ...patch } : st) })); return { patterns, selectedStep: { channel: c, step: sIdx } }; });
      const st = get().patterns[get().activePattern][c].steps[sIdx]; void sendCommand({ type: "sequencerStep", channel: c, step: sIdx, active: st.active, velocity: st.velocity, note: st.note, probability: st.probability }); void sendCommand({ type: "syncHardwareSeq", channel: c, pattern: get().activePattern }); },
    clearPattern: () => { const p = get().activePattern; set(s => ({ patterns: s.patterns.map((pat, pi) => pi === p ? pat.map(ch => ({ ...ch, steps: mkSteps() })) : pat) })); void sendCommand({ type: "clearPattern", pattern: p }); },
    setHardware: h => set({ hardware: h }),
    setAudioSettings: async patch => { const r = await sendCommand({ type: "setAudioSettings", ...patch }) as AudioSettings | undefined; if (r) set({ audioSettings: { ...get().audioSettings, ...r } }); else set(s => ({ audioSettings: { ...s.audioSettings, ...patch } })); },
    refreshAudioSettings: async () => { const r = await sendCommand({ type: "audioSettings" }) as AudioSettings | undefined; if (r) set({ audioSettings: { ...get().audioSettings, ...r } }); },
    setOctave: o => set({ octave: clamp(o, 1, 7) }),
    setSettingsOpen: o => set({ settingsOpen: o }),
    saveProject: async path => { const p = path ?? `noizmaker-project.json`; const data = { name: get().projectName, bpm: get().bpm, params: get().params, seqLength: get().seqLength, seqEnabled: get().seqEnabled, patterns: get().patterns, pads: get().pads.map(x => x.name) };
      if (!isTauri()) { try { localStorage.setItem("noizmaker-demo-project", JSON.stringify(data)); } catch { /* noop */ } const blob = new Blob([JSON.stringify(data, null, 2)], { type: "application/json" }); const a = document.createElement("a"); a.href = URL.createObjectURL(blob); a.download = p.split(/[\\/]/).pop() || "project.json"; a.click(); }
      await sendCommand({ type: "saveProject", path: p }); set({ saveMsg: `Saved ${new Date().toLocaleTimeString()}` }); window.setTimeout(() => set({ saveMsg: "" }), 2500); },
    openProjectDemo: () => { try { const raw = localStorage.getItem("noizmaker-demo-project"); if (raw) { const d = JSON.parse(raw) as { bpm?: number; params?: Record<string, number>; patterns?: Channel[][]; seqLength?: number }; set(s => ({ bpm: d.bpm ?? s.bpm, params: d.params ?? s.params, patterns: d.patterns ?? s.patterns, seqLength: d.seqLength ?? s.seqLength })); set({ saveMsg: "Opened demo project" }); } } catch { /* noop */ } },
    openProject: async path => {
      if (!isTauri()) { get().openProjectDemo(); return; }
      const p = path ?? window.prompt("Project folder (.llproj) or project.json path:", "project.llproj");
      if (!p) return;
      const raw = await sendCommand({ type: "openProject", path: p });
      const n = normalizeProject(raw);
      if (!n) { set({ saveMsg: "Open failed — check path / backend log" }); return; }
      const known: Record<string, number> = {};
      for (const [k, v] of Object.entries(n.params as Record<string, number>)) {
        const d = PARAM_DEFS.find(x => x.id === k);
        if (d) known[k] = clamp(v, d.min, d.max);
      }
      const sampleNames = n.sampleNames as string[];
      set(s => ({
        bpm: (n.bpm as number) ?? s.bpm,
        swing: (n.swing as number) ?? s.swing,
        masterGain: (n.masterGain as number) ?? s.masterGain,
        seqEnabled: (n.seqEnabled as boolean) ?? s.seqEnabled,
        seqLength: (n.seqLength as number) ?? s.seqLength,
        activePattern: clamp((n.activePattern as number) ?? s.activePattern, 0, 7),
        patterns: (n.patterns as Channel[][]) ?? s.patterns,
        params: { ...s.params, ...known, tempo: (n.bpm as number) ?? s.params.tempo },
        pads: s.pads.map((pad, i) => {
          const nm = sampleNames[i];
          return nm ? { ...pad, loaded: true, name: nm.replace(/\.[^.]+$/, "") } : { ...pad, loaded: false };
        }),
        projectName: (n.name as string) ? `${n.name as string} — Launchloop Studio` : s.projectName,
        saveMsg: `Opened ${p}`,
      }));
      window.setTimeout(() => set({ saveMsg: "" }), 2500);
    },
    panic: () => { void sendCommand({ type: "panic" }); set({ activeNotes: [] }); },
    tapTempo: () => { const now = performance.now(); tapTimes = [...tapTimes.filter(t => now - t < 2000), now]; if (tapTimes.length >= 2) { const diffs = tapTimes.slice(1).map((t, i) => t - tapTimes[i]); const avg = diffs.reduce((a, b) => a + b, 0) / diffs.length; get().setBpm(Math.round(60000 / avg)); } },
  };
});
export { emptyPattern };
