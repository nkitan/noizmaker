import { create } from "zustand";
import { initBridge, sendCommand, getHardwareStatus, getPadPeaks, isTauri, demoEngine, normalizeProject, type AudioSettings, type HardwareStatus, type Telemetry } from "../lib/tauriBridge";
import { fakePeaks } from "../lib/demoEngine";
import { clamp } from "../lib/utils";

export type ParamId = string;
export type ParamDef = { id: string; label: string; min: number; max: number; def: number; group: string; unit?: string; step?: number };
export const PARAM_DEFS: ParamDef[] = [
  { id: "osc1_wave", label: "Wave", min: 0, max: 4, def: 0, group: "OSC 1", step: 1 },
  { id: "osc1_level", label: "Level", min: 0, max: 1, def: .8, group: "OSC 1" },
  { id: "osc2_wave", label: "Wave", min: 0, max: 4, def: 1, group: "OSC 2", step: 1 },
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
  { id: "sample_mode", label: "Mode", min: 0, max: 4, def: 0, group: "SAMPLE", step: 1 },
  { id: "swing", label: "Swing", min: 0, max: 1, def: 0, group: "GLOBAL" },
  { id: "master_gain", label: "Master", min: 0, max: 1, def: .8, group: "GLOBAL" },
  { id: "tempo", label: "Tempo", min: 40, max: 240, def: 122, group: "GLOBAL", step: 1 },
  // Extended synth model / voicing / modulation — order MUST mirror protocol::ParamId::all().
  { id: "synth_engine", label: "Model", min: 0, max: 9, def: 0, group: "ENGINE", step: 1 },
  { id: "unison_voices", label: "Unison", min: 1, max: 7, def: 1, group: "OSC", step: 1 },
  { id: "unison_detune", label: "Uni Detune", min: 0, max: 1, def: .15, group: "OSC" },
  { id: "unison_width", label: "Uni Width", min: 0, max: 1, def: .6, group: "OSC" },
  { id: "osc1_pulse_width", label: "Pulse W", min: .05, max: .95, def: .5, group: "OSC 1" },
  { id: "osc1_shape", label: "Shape", min: 0, max: 1, def: .5, group: "OSC 1" },
  { id: "fm_amount", label: "FM Amt", min: 0, max: 1, def: 0, group: "FM" },
  { id: "fm_ratio", label: "FM Ratio", min: .25, max: 8, def: 2, group: "FM" },
  { id: "filter_type", label: "Type", min: 0, max: 4, def: 0, group: "FILTER", step: 1 },
  { id: "lfo1_pitch", label: "→ Pitch", min: 0, max: 1, def: 0, group: "LFO 1" },
  { id: "lfo2_pitch", label: "→ Pitch", min: 0, max: 1, def: 0, group: "LFO 2" },
  { id: "vel_sens", label: "Vel Sens", min: 0, max: 1, def: .8, group: "AMP ENV" },
  // Extended sampler (per selected pad) — order MUST mirror protocol::ParamId::all().
  { id: "sample_decay", label: "Decay", min: 0, max: 2, def: .1, group: "SAMPLE", unit: "s" },
  { id: "sample_sustain", label: "Sustain", min: 0, max: 1, def: 1, group: "SAMPLE" },
  { id: "sample_filter_cutoff", label: "Filter", min: 0, max: 1, def: 1, group: "SAMPLE" },
  { id: "sample_filter_reso", label: "Reso", min: 0, max: 1, def: 0, group: "SAMPLE" },
  { id: "sample_loop_start", label: "Loop Start", min: 0, max: 1, def: 0, group: "SAMPLE" },
  { id: "sample_loop_end", label: "Loop End", min: 0, max: 1, def: 1, group: "SAMPLE" },
  { id: "sample_crossfade", label: "X-Fade", min: 0, max: 1, def: .05, group: "SAMPLE" },
  { id: "sample_fine_cents", label: "Fine", min: -100, max: 100, def: 0, group: "SAMPLE", unit: "ct" },
  { id: "sample_vel_sens", label: "Vel Sens", min: 0, max: 1, def: 1, group: "SAMPLE" },
  { id: "sample_choke_group", label: "Choke", min: 0, max: 15, def: 0, group: "SAMPLE", step: 1 },
];
export const SAMPLE_PARAM_IDS = ["sample_start","sample_end","sample_pitch","sample_attack","sample_decay","sample_sustain","sample_release","sample_pan","sample_gain","sample_mode","sample_filter_cutoff","sample_filter_reso","sample_loop_start","sample_loop_end","sample_crossfade","sample_fine_cents","sample_vel_sens","sample_choke_group"];
export const paramDef = (id: string) => PARAM_DEFS.find(p => p.id === id)!;

export type Step = { active: boolean; velocity: number; note: number; probability: number; micro_shift: number; ratchet: number; gate: number; accent: boolean };
export type Channel = { name: string; source: string; muted: boolean; steps: Step[] };
export type Pad = { name: string; loaded: boolean; color: string; sampleParams?: Record<string, number> };
export type Mode = "looper" | "sampler" | "sequencer";

export const mkStep = (): Step => ({ active: false, velocity: 100, note: 60, probability: 1, micro_shift: 0, ratchet: 1, gate: 1, accent: false });
const mkSteps = (): Step[] => Array.from({ length: 64 }, mkStep);
function presetPattern(): Channel[] {
  const names = ["Synth Lead", "Kick", "Snare", "Hat", "Chord Pad", "Perc", "Bass Synth", "Pluck"];
  const sources = ["synth", "pad:0", "pad:1", "pad:2", "pad:11", "pad:5", "synth", "pad:14"];
  const chans: Channel[] = names.map((name, i) => ({ name, source: sources[i], muted: false, steps: mkSteps() }));
  const set = (c: number, s: number, note = 60, vel = 100) => { chans[c].steps[s] = { ...mkStep(), active: true, velocity: vel, note }; };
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
  recording: boolean; channelMuted: boolean[]; channelSolo: boolean[];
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
  setRecording: (r: boolean) => void; setChannelMute: (c: number, muted: boolean) => void; setChannelSolo: (c: number, solo: boolean) => void;
  setHardware: (h: HardwareStatus) => void; setAudioSettings: (s: Partial<AudioSettings>) => Promise<void>; refreshAudioSettings: () => Promise<void>;
  setOctave: (o: number) => void; setSettingsOpen: (o: boolean) => void; saveProject: (path?: string) => Promise<void>; openProjectDemo: () => void; openProject: (path?: string) => Promise<void>; panic: () => void;
  showMessage: (msg: string, ms?: number) => void;
  tapTempo: () => void;
};
let tapTimes: number[] = []; let bridgeInited = false;

export const useStudio = create<State>((set, get) => {
  const params: Record<string, number> = {}; PARAM_DEFS.forEach(d => params[d.id] = d.def);
  let msgTimer: number | undefined;
  const showMsg = (msg: string, ms = 2500) => {
    set({ saveMsg: msg });
    if (msgTimer !== undefined) window.clearTimeout(msgTimer);
    msgTimer = window.setTimeout(() => set({ saveMsg: "" }), ms);
  };
  const applyOpenedProject = (n: Record<string, unknown>, label: string) => {
    const known: Record<string, number> = {};
    for (const [k, v] of Object.entries(n.params as Record<string, number>)) {
      const d = PARAM_DEFS.find(x => x.id === k);
      if (d && Number.isFinite(v)) known[k] = clamp(v, d.min, d.max);
    }
    const patternsRaw = (n.patterns as Channel[][] | undefined) ?? get().patterns;
    const patterns = patternsRaw.map(pat => pat.map(ch => ({
      ...ch,
      muted: Boolean(ch.muted),
      steps: Array.from({ length: 64 }, (_, si) => {
        const st = ch.steps?.[si];
        return {
          active: Boolean(st?.active), velocity: Number.isFinite(st?.velocity) ? clamp(Math.round(st!.velocity), 0, 127) : 100,
          note: Number.isFinite(st?.note) ? clamp(Math.round(st!.note), 0, 127) : 60,
          probability: Number.isFinite(st?.probability) ? clamp(st!.probability, 0, 1) : 1,
          micro_shift: Number.isFinite(st?.micro_shift) ? clamp(Math.round(st!.micro_shift), -128, 127) : 0,
          ratchet: Number.isFinite(st?.ratchet) ? clamp(Math.round(st!.ratchet), 1, 4) : 1,
          gate: Number.isFinite(st?.gate) ? clamp(st!.gate, 0.1, 2) : 1,
          accent: Boolean(st?.accent),
        };
      }),
    })));
    const rawMuted = Array.isArray(n.channelMuted) ? n.channelMuted as boolean[] : get().channelMuted;
    const rawSolo = Array.isArray(n.channelSolo) ? n.channelSolo as boolean[] : get().channelSolo;
    const channelMuted = Array.from({ length: 8 }, (_, i) => Boolean(rawMuted[i]));
    const channelSolo = Array.from({ length: 8 }, (_, i) => Boolean(rawSolo[i]));
    const rawPadParams = Array.isArray(n.padParams) ? n.padParams as Record<string, number>[] : [];
    const sampleNames = (n.sampleNames as string[] | undefined) ?? Array.from({ length: 16 }, () => "");
    const bpm = typeof n.bpm === "number" ? clamp(n.bpm, 40, 240) : get().bpm;
    set(s => ({
      bpm,
      swing: typeof n.swing === "number" ? n.swing : s.swing,
      masterGain: typeof n.masterGain === "number" ? n.masterGain : s.masterGain,
      seqEnabled: (n.seqEnabled as boolean | undefined) ?? s.seqEnabled,
      seqLength: (n.seqLength as number | undefined) ?? s.seqLength,
      activePattern: clamp((n.activePattern as number | undefined) ?? s.activePattern, 0, 7),
      selectedChannel: clamp(s.selectedChannel, 0, 7),
      selectedStep: null,
      patterns,
      channelMuted,
      channelSolo,
      recording: false,
      params: { ...s.params, ...known, tempo: bpm },
      pads: s.pads.map((pad, i) => {
        const nm = sampleNames[i] ?? "";
        const rawSp = rawPadParams[i];
        const sampleParams = rawSp && Object.keys(rawSp).length
          ? Object.fromEntries(SAMPLE_PARAM_IDS.map(id => {
            const d = paramDef(id);
            const v = rawSp[id];
            return [id, typeof v === "number" && Number.isFinite(v) ? clamp(v, d.min, d.max) : d.def];
          }))
          : undefined;
        return nm
          ? { ...pad, loaded: true, name: nm.replace(/\.[^.]+$/, "") || PAD_NAMES[i], sampleParams }
          : { ...pad, loaded: false, name: PAD_NAMES[i], sampleParams };
      }),
      padPeaks: Array.from({ length: 16 }, () => []),
      projectName: (typeof n.name === "string" && n.name) ? `${n.name} — Launchloop Studio` : s.projectName,
    }));
    if (!isTauri()) {
      demoEngine.padLoaded = sampleNames.map(nm => Boolean(nm));
      demoEngine.padNames = sampleNames.map((nm, i) => nm ? (nm.replace(/\.[^.]+$/, "") || PAD_NAMES[i]) : PAD_NAMES[i]);
    }
    sampleNames.forEach((nm, i) => {
      if (!nm) return;
      void getPadPeaks(i).then(peaks => set(st => {
        const pp = [...st.padPeaks];
        pp[i] = peaks;
        return { padPeaks: pp };
      })).catch(() => undefined);
    });
    if (!isTauri()) {
      for (let i = 0; i < 8; i++) {
        void sendCommand({ type: "sequencerChannelMute", channel: i, muted: channelMuted[i] });
        void sendCommand({ type: "sequencerChannelSolo", channel: i, solo: channelSolo[i] });
      }
      void sendCommand({ type: "setRecording", recording: false });
    }
    showMsg(`Opened ${label}`);
  };
  return {
    params, playing: false, bpm: 122, swing: 0, masterGain: .8, mode: "sequencer",
    pads: PAD_NAMES.map((name, i) => ({ name, loaded: i < 4, color: PAD_COLORS[i] })),
    padPeaks: Array.from({ length: 16 }, (_, i) => i < 4 ? fakePeaks(i + 1) : []), selectedPad: 0, metroOn: false,
    looperTracks: Array.from({ length: 8 }, () => ({ state: "empty", phase: 0 })),
    patterns: mkPatterns(), activePattern: 0, selectedChannel: 0, seqEnabled: true, seqLength: 16, selectedStep: null,
    recording: false, channelMuted: Array(8).fill(false), channelSolo: Array(8).fill(false),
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
          const safeStates = Array.from({ length: 8 }, (_, i) => t.looperStates[i] ?? "empty");
          const safePhases = Array.from({ length: 8 }, (_, i) => clamp(Number.isFinite(t.looperPhase[i]) ? t.looperPhase[i] : 0, 0, 1));
          const patch: Partial<State> = {
            telemetry: t,
            looperTracks: safeStates.map((st, i) => ({ state: st, phase: safePhases[i] })),
            playing: t.playing,
          };
          if (typeof t.recording === "boolean") patch.recording = t.recording;
          if (Number.isFinite(t.bpm) && t.bpm > 0) patch.bpm = Math.round(clamp(t.bpm, 40, 240));
          // Hardware/UI mirroring (desktop telemetry only; demo leaves these undefined)
          if (t.params) {
            const params = { ...s.params };
            PARAM_DEFS.forEach((d, i) => {
              const v = t.params![i];
              if (typeof v === "number" && Number.isFinite(v)) params[d.id] = clamp(v, d.min, d.max);
            });
            patch.params = params;
            patch.bpm = Math.round(clamp(Number.isFinite(t.bpm) && t.bpm > 0 ? t.bpm : s.bpm, 40, 240));
            patch.swing = params.swing; patch.masterGain = params.master_gain;
          }
          if (t.activeNotes) patch.activeNotes = Array.from(new Set(t.activeNotes.filter(n => Number.isInteger(n) && n >= 0 && n <= 127)));
          if (typeof t.selectedPad === "number" && Number.isFinite(t.selectedPad)) patch.selectedPad = clamp(Math.round(t.selectedPad), 0, 15);
          if (t.padLoaded && t.padLoaded.length === 16 && t.padLoaded.some((v, i) => v !== s.pads[i].loaded)) {
            patch.pads = s.pads.map((pad, i) => pad.loaded === t.padLoaded![i] ? pad : { ...pad, loaded: t.padLoaded![i] });
          }
          if (t.seqChannel !== undefined && Number.isFinite(t.seqChannel)) patch.selectedChannel = clamp(Math.round(t.seqChannel), 0, 7);
          if (t.seqPattern !== undefined && Number.isFinite(t.seqPattern)) patch.activePattern = clamp(Math.round(t.seqPattern), 0, 7);
          if (t.seqSteps && t.seqSteps.length === 8) {
            const pat = clamp(Math.round(t.seqPattern ?? s.activePattern), 0, 7);
            const chn = clamp(Math.round(t.seqChannel ?? s.selectedChannel), 0, 7);
            const cur = s.patterns[pat]?.[chn];
            if (cur) {
              let changed = false;
              const steps = cur.steps.map((st, i) => {
                const byte = Math.max(0, Math.min(255, Math.round(t.seqSteps![i >> 3] ?? 0)));
                const on = ((byte >> (i & 7)) & 1) === 1;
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
        getSequencer: () => {
          const s = get();
          const pattern = s.patterns[s.activePattern] ?? s.patterns[0] ?? [];
          return {
            enabled: s.seqEnabled,
            length: clamp(Math.round(s.seqLength), 1, 64),
            bpm: s.bpm,
            swing: s.swing,
            playing: s.playing,
            channels: pattern.map(c => ({ source: c.source, steps: c.steps })),
            channelMuted: s.channelMuted,
            channelSolo: s.channelSolo,
          };
        },
        onPadPeaks: (pad, peaks, name) => set(st => {
          if (!Number.isInteger(pad) || pad < 0 || pad >= 16) return {};
          const safe = Array.isArray(peaks)
            ? peaks.filter(pk => Array.isArray(pk) && pk.length >= 2 && Number.isFinite(pk[0]) && Number.isFinite(pk[1])).map(pk => [pk[0], pk[1]])
            : [];
          const pads = [...st.pads];
          if (!pads[pad]) return {};
          pads[pad] = { ...pads[pad], loaded: true, name: name || pads[pad].name };
          const pp = [...st.padPeaks];
          pp[pad] = safe;
          return { pads, padPeaks: pp };
        }),
      });
      void get().refreshAudioSettings(); void getHardwareStatus().then(h => set({ hardware: h }));
      window.setInterval(() => { void getHardwareStatus().then(h => set({ hardware: h })); }, 2000);
    },
    setParam: (id, v) => {
      const d = PARAM_DEFS.find(x => x.id === id);
      if (!d || !Number.isFinite(v)) return;
      const val = clamp(v, d.min, d.max);
      set(s => {
        const params = { ...s.params, [id]: val };
        return {
          params,
          ...(id === "tempo" ? { bpm: val } : {}),
          ...(id === "master_gain" ? { masterGain: val } : {}),
          ...(id === "swing" ? { swing: val } : {}),
        };
      });
      void sendCommand({ type: "setParam", param: id, value: val });
      if (id === "tempo") void sendCommand({ type: "setTempo", bpm: val });
    },
    setPlaying: p => { set({ playing: p }); void sendCommand({ type: "setPlaying", playing: p }); if (!p) set({ activeNotes: [] }); },
    togglePlay: () => get().setPlaying(!get().playing),
    setBpm: bpm => { const v = clamp(Math.round(bpm), 40, 240); set(s => ({ bpm: v, params: { ...s.params, tempo: v } })); void sendCommand({ type: "setTempo", bpm: v }); void sendCommand({ type: "setParam", param: "tempo", value: v }); },
    setMode: m => {
      if (m !== "looper" && m !== "sampler" && m !== "sequencer") return;
      set({ mode: m });
      void sendCommand({ type: "setMode", mode: m });
    },
    selectPad: i => {
      if (!Number.isInteger(i) || i < 0 || i >= 16) return;
      const s = get();
      if (i === s.selectedPad) return;
      const pads = [...s.pads];
      const prev = pads[s.selectedPad];
      if (prev) {
        pads[s.selectedPad] = {
          ...prev,
          sampleParams: Object.fromEntries(SAMPLE_PARAM_IDS.map(id => [id, s.params[id] ?? paramDef(id).def])),
        };
        set({ pads });
      }
      const cur = s.pads[i]?.sampleParams;
      const next = cur ? { ...s.params, ...cur } : s.params;
      set({ selectedPad: i, params: next });
      if (cur) Object.entries(cur).forEach(([k, v]) => { if (Number.isFinite(v)) void sendCommand({ type: "setParam", param: k, value: v }); });
      void sendCommand({ type: "selectPad", pad: i });
    },
    triggerPad: (i, vel = 100) => {
      if (!Number.isInteger(i) || i < 0 || i >= 16) return;
      const st = get();
      if (st.selectedPad !== i) st.selectPad(i);
      const velocity = Number.isFinite(vel) ? clamp(Math.round(vel), 0, 127) : 100;
      void sendCommand({ type: "triggerPad", pad: i, velocity });
      if (!isTauri() && st.recording && st.playing) {
        const step = Math.max(0, Math.min(63, st.telemetry.currentStep >= 0 ? st.telemetry.currentStep : 0));
        const pat = st.patterns[st.activePattern] ?? [];
        let ch = pat.findIndex(c => c.source === `pad:${i}`);
        if (ch < 0) ch = Math.min(7, st.selectedChannel);
        if (ch >= 0) {
          if (pat[ch] && pat[ch].source !== `pad:${i}`) get().setChannelSource(ch, `pad:${i}`);
          get().setStep(ch, step, { active: true, velocity, note: 60 });
        }
      }
    },
    releasePad: i => {
      if (!Number.isInteger(i) || i < 0 || i >= 16) return;
      void sendCommand({ type: "releasePad", pad: i });
    },
    loadPadFile: async (i, f) => {
      if (!Number.isInteger(i) || i < 0 || i >= 16) return;
      if (!isTauri()) {
        try {
          const buf = await demoEngine.decodeFile(f);
          demoEngine.setPadBuffer(i, buf, f.name);
          set(s => {
            const pads = [...s.pads];
            pads[i] = { ...pads[i], loaded: true, name: f.name.replace(/\.[^.]+$/, "") || pads[i].name };
            return { pads };
          });
        } catch (e) {
          showMsg(`Sample load failed: ${String(e)}`, 4000);
        }
        return;
      }
      // Tauri v2 webviews expose no File.path; the HTML picker can only run
      // in the browser. Desktop loading uses drag-and-drop paths instead.
      const path = (f as File & { path?: string }).path;
      if (!path) { showMsg("Desktop: drag & drop a WAV file onto a pad to load it", 3500); return; }
      await get().loadPadPath(i, path);
    },
    loadPadPath: async (i, path) => {
      if (!Number.isInteger(i) || i < 0 || i >= 16 || !path) return;
      try {
        await sendCommand({ type: "loadSample", pad: i, path });
      } catch (e) {
        showMsg(`Sample load failed: ${String(e)}`, 4000);
        return;
      }
      set(s => {
        const pads = [...s.pads];
        pads[i] = { ...pads[i], loaded: true, name: path.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, "") || pads[i].name };
        const pp = [...s.padPeaks]; pp[i] = [];
        return { pads, padPeaks: pp };
      });
      try {
        const peaks = await getPadPeaks(i);
        set(s => { const pp = [...s.padPeaks]; pp[i] = peaks; return { padPeaks: pp }; });
      } catch { /* peaks optional */ }
    },
    clearPad: i => {
      if (!Number.isInteger(i) || i < 0 || i >= 16) return;
      set(s => {
        const pads = [...s.pads];
        if (pads[i]) pads[i] = { ...pads[i], loaded: false, name: PAD_NAMES[i], sampleParams: undefined };
        const pp = [...s.padPeaks]; pp[i] = [];
        return { pads, padPeaks: pp };
      });
      void sendCommand({ type: "clearPad", pad: i });
    },
    armResample: (i, bars = 1) => {
      if (!Number.isInteger(i) || i < 0 || i >= 16) return;
      const b = Number.isFinite(bars) ? Math.max(0, bars) : 1;
      set({ selectedPad: i });
      void sendCommand({ type: "selectPad", pad: i });
      void sendCommand({ type: "armResample", pad: i, bars: b });
    },
    noteOn: (note, vel = 100) => {
      if (!Number.isInteger(note) || note < 0 || note > 127) return;
      const velocity = Number.isFinite(vel) ? clamp(Math.round(vel), 0, 127) : 100;
      set(s => ({ activeNotes: s.activeNotes.includes(note) ? s.activeNotes : [...s.activeNotes, note] }));
      void sendCommand({ type: "noteOn", channel: 0, note, velocity });
      if (!isTauri()) {
        const st = get();
        if (st.recording && st.playing) {
          const step = Math.max(0, Math.min(63, st.telemetry.currentStep >= 0 ? st.telemetry.currentStep : 0));
          const ch = Math.min(7, st.selectedChannel);
          get().setStep(ch, step, { active: true, velocity, note });
        }
      }
    },
    noteOff: note => {
      if (!Number.isInteger(note) || note < 0 || note > 127) return;
      set(s => ({ activeNotes: s.activeNotes.filter(n => n !== note) }));
      void sendCommand({ type: "noteOff", channel: 0, note });
    },
    looperAction: (track, action) => {
      if (!Number.isInteger(track) || track < 0 || track >= 8) return;
      if (!["armRecord", "record", "play", "overdub", "mute", "unmute", "stop", "clear", "undo", "export"].includes(action)) return;
      void sendCommand({ type: "looper", track, action });
    },
    toggleSeq: on => {
      const v = on ?? !get().seqEnabled;
      set({ seqEnabled: v });
      void sendCommand({ type: "sequencerToggle", enabled: v });
      void sendCommand({ type: "syncHardwareSeq", channel: clamp(Math.round(get().selectedChannel), 0, 7), pattern: clamp(Math.round(get().activePattern), 0, 7), seqEnabled: v });
    },
    setSeqLength: n => {
      if (!Number.isFinite(n)) return;
      const v = clamp(Math.round(n), 1, 64);
      set({ seqLength: v });
      void sendCommand({ type: "sequencerLength", steps: v });
    },
    selectPattern: p => {
      if (!Number.isFinite(p)) return;
      const v = clamp(Math.round(p), 0, 7);
      set({ activePattern: v, selectedStep: null });
      void sendCommand({ type: "selectPattern", pattern: v });
      void sendCommand({ type: "syncHardwareSeq", channel: clamp(Math.round(get().selectedChannel), 0, 7), pattern: v });
    },
    selectChannel: c => {
      if (!Number.isFinite(c)) return;
      const v = clamp(Math.round(c), 0, 7);
      set({ selectedChannel: v, selectedStep: null });
      void sendCommand({ type: "selectChannel", channel: v });
      void sendCommand({ type: "syncHardwareSeq", channel: v, pattern: clamp(Math.round(get().activePattern), 0, 7) });
    },
    setChannelSource: (c, src) => {
      if (!Number.isInteger(c) || c < 0 || c >= 8) return;
      if (src !== "synth" && !/^pad:(?:[0-9]|1[0-5])$/.test(src)) return;
      set(s => {
        const patterns = s.patterns.map((pat, pi) => pi === s.activePattern
          ? pat.map((ch, ci) => ci === c ? { ...ch, source: src } : ch) : pat);
        return { patterns };
      });
      void sendCommand({ type: "setChannelSource", channel: c, source: src });
    },
    setStep: (c, sIdx, patch) => {
      if (!Number.isInteger(c) || c < 0 || c >= 8 || !Number.isInteger(sIdx) || sIdx < 0 || sIdx >= 64) return;
      const safePatch: Partial<Step> = {};
      if (typeof patch.active === "boolean") safePatch.active = patch.active;
      if (patch.velocity !== undefined && Number.isFinite(patch.velocity)) safePatch.velocity = clamp(Math.round(patch.velocity), 0, 127);
      if (patch.note !== undefined && Number.isFinite(patch.note)) safePatch.note = clamp(Math.round(patch.note), 0, 127);
      if (patch.probability !== undefined && Number.isFinite(patch.probability)) safePatch.probability = clamp(patch.probability, 0, 1);
      if (patch.micro_shift !== undefined && Number.isFinite(patch.micro_shift)) safePatch.micro_shift = clamp(Math.round(patch.micro_shift), -128, 127);
      if (patch.ratchet !== undefined && Number.isFinite(patch.ratchet)) safePatch.ratchet = clamp(Math.round(patch.ratchet), 1, 4);
      if (patch.gate !== undefined && Number.isFinite(patch.gate)) safePatch.gate = clamp(patch.gate, 0.1, 2);
      if (typeof patch.accent === "boolean") safePatch.accent = patch.accent;
      const activePattern = clamp(Math.round(get().activePattern), 0, 7);
      set(s => {
        const patterns = s.patterns.map((pat, pi) => pi !== activePattern ? pat : pat.map((ch, ci) => ci !== c ? ch : {
          ...ch,
          steps: ch.steps.map((st, si) => si === sIdx ? { ...st, ...safePatch } : st),
        }));
        return { patterns, selectedStep: { channel: c, step: sIdx } };
      });
      const st = get().patterns[activePattern]?.[c]?.steps[sIdx];
      if (!st) return;
      void sendCommand({
        type: "setSequencerStep", channel: c, step: sIdx, active: st.active,
        velocity: st.velocity, note: st.note, probability: st.probability,
        microShift: st.micro_shift, ratchet: st.ratchet, gate: st.gate, accent: st.accent,
      });
      void sendCommand({ type: "syncHardwareSeq", channel: c, pattern: activePattern });
    },
    setRecording: r => {
      const v = Boolean(r);
      set({ recording: v });
      void sendCommand({ type: "setRecording", recording: v });
    },
    setChannelMute: (c, muted) => {
      if (!Number.isInteger(c) || c < 0 || c >= 8) return;
      set(s => { const next = [...s.channelMuted]; next[c] = Boolean(muted); return { channelMuted: next }; });
      void sendCommand({ type: "sequencerChannelMute", channel: c, muted: Boolean(muted) });
    },
    setChannelSolo: (c, solo) => {
      if (!Number.isInteger(c) || c < 0 || c >= 8) return;
      set(s => { const next = [...s.channelSolo]; next[c] = Boolean(solo); return { channelSolo: next }; });
      void sendCommand({ type: "sequencerChannelSolo", channel: c, solo: Boolean(solo) });
    },
    clearPattern: () => {
      const p = clamp(Math.round(get().activePattern), 0, 7);
      set(s => ({ patterns: s.patterns.map((pat, pi) => pi === p ? pat.map(ch => ({ ...ch, steps: mkSteps() })) : pat), selectedStep: null }));
      void sendCommand({ type: "clearPattern", pattern: p });
    },
    setHardware: h => set({ hardware: h }),
    setAudioSettings: async patch => {
      if (patch.sampleRate !== undefined && (!Number.isFinite(patch.sampleRate) || patch.sampleRate <= 0)) {
        showMsg("Audio settings failed: invalid sample rate", 4000); return;
      }
      if (patch.bufferSize !== undefined && (!Number.isFinite(patch.bufferSize) || patch.bufferSize <= 0)) {
        showMsg("Audio settings failed: invalid buffer size", 4000); return;
      }
      try {
        const r = await sendCommand({ type: "setAudioSettings", ...patch }) as AudioSettings | undefined;
        const applied: Partial<AudioSettings> = r && typeof r === "object" ? r : patch;
        set(s => ({ audioSettings: { ...s.audioSettings, ...applied } }));
      } catch (e) {
        showMsg(`Audio settings failed: ${String(e)}`, 4000);
      }
    },
    refreshAudioSettings: async () => {
      try {
        const r = await sendCommand({ type: "audioSettings" }) as AudioSettings | undefined;
        if (r && typeof r === "object") set(s => ({ audioSettings: { ...s.audioSettings, ...r } }));
      } catch (e) {
        showMsg(`Audio settings unavailable: ${String(e)}`, 4000);
      }
    },
    setOctave: o => { if (Number.isFinite(o)) set({ octave: clamp(Math.round(o), 1, 7) }); },
    setSettingsOpen: o => set({ settingsOpen: o }),
    showMessage: (msg, ms) => showMsg(msg, ms),
    saveProject: async path => {
      const p = path?.trim() || "noizmaker-project.llproj";
      const s = get();
      const data = {
        name: s.projectName.replace(/\s+—\s+Launchloop Studio$/, "") || "Untitled",
        bpm: s.bpm,
        swing: s.swing,
        master_gain: s.masterGain,
        params: Object.entries(s.params),
        sequencer_enabled: s.seqEnabled,
        pattern_length: s.seqLength,
        active_pattern: s.activePattern,
        patterns: s.patterns.map(pat => pat.map(ch => ch.steps.map(st => ({ ...st })))),
        channel_sources: (s.patterns[s.activePattern] ?? []).map(ch => ch.source),
        sample_names: s.pads.map(pad => pad.loaded ? pad.name : ""),
        channel_muted: s.channelMuted,
        channel_solo: s.channelSolo,
        pad_params: s.pads.map((pad, i) => {
          const vals = i === s.selectedPad ? s.params : (pad.sampleParams ?? {});
          return SAMPLE_PARAM_IDS.map(id => [id, typeof vals[id] === "number" ? vals[id] : paramDef(id).def]);
        }),
      };
      try {
        if (!isTauri()) {
          try {
            localStorage.setItem("noizmaker-demo-project", JSON.stringify(data));
          } catch {
            throw new Error("browser storage unavailable");
          }
          const blob = new Blob([JSON.stringify(data, null, 2)], { type: "application/json" });
          const url = URL.createObjectURL(blob);
          const a = document.createElement("a");
          a.href = url;
          a.download = p.split(/[\\/]/).pop() || "project.llproj";
          a.click();
          window.setTimeout(() => URL.revokeObjectURL(url), 1000);
        } else {
          await sendCommand({ type: "saveProject", path: p });
        }
        showMsg(`Saved ${new Date().toLocaleTimeString()}`);
      } catch (e) {
        showMsg(`Save failed: ${String(e)}`, 4000);
      }
    },
    openProjectDemo: () => {
      try {
        const raw = localStorage.getItem("noizmaker-demo-project");
        if (!raw) { showMsg("No saved demo project", 3000); return; }
        const parsed = JSON.parse(raw) as unknown;
        if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) throw new Error("invalid project data");
        let candidate = parsed as Record<string, unknown>;
        const legacyPatterns = candidate.patterns;
        if (
          Array.isArray(legacyPatterns) && Array.isArray(legacyPatterns[0]) &&
          legacyPatterns[0][0] && typeof legacyPatterns[0][0] === "object" && !Array.isArray(legacyPatterns[0][0])
        ) {
          const pats = legacyPatterns as unknown[][];
          candidate = {
            ...candidate,
            patterns: pats.map(pat => pat.map(ch => {
              const o = (ch ?? {}) as Record<string, unknown>;
              return Array.isArray(o.steps) ? o.steps : [];
            })),
            params: candidate.params && typeof candidate.params === "object" && !Array.isArray(candidate.params)
              ? Object.entries(candidate.params as Record<string, unknown>)
              : [],
            sequencer_enabled: candidate.seqEnabled,
            pattern_length: candidate.seqLength,
            sample_names: Array.isArray(candidate.pads) ? (candidate.pads as unknown[]) : [],
          };
        }
        const n = normalizeProject(candidate);
        if (!n) throw new Error("invalid project data");
        applyOpenedProject(n, "demo project");
      } catch (e) {
        showMsg(`Open failed: ${String(e)}`, 4000);
      }
    },
    openProject: async path => {
      if (!isTauri()) { get().openProjectDemo(); return; }
      const p = path ?? window.prompt("Project folder (.llproj) or project.json path:", "project.llproj");
      if (!p?.trim()) return;
      try {
        const raw = await sendCommand({ type: "openProject", path: p.trim() });
        const n = normalizeProject(raw);
        if (!n) throw new Error("unrecognized project data");
        applyOpenedProject(n, p.trim());
      } catch (e) {
        showMsg(`Open failed: ${String(e)}`, 4000);
      }
    },
    panic: () => { void sendCommand({ type: "panic" }); set({ activeNotes: [] }); },
    tapTempo: () => {
      const now = performance.now();
      tapTimes = [...tapTimes.filter(t => now - t < 2000), now];
      if (tapTimes.length >= 2) {
        const diffs = tapTimes.slice(1).map((t, i) => t - tapTimes[i]);
        const avg = diffs.reduce((a, b) => a + b, 0) / diffs.length;
        if (Number.isFinite(avg) && avg > 0) get().setBpm(60000 / avg);
      }
    },
  };
});
export { emptyPattern };
