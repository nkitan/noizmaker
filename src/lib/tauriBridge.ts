import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { demoEngine, fakePeaks, peaksFromBuffer, type Telemetry, type SeqLike } from "./demoEngine";

export type { Telemetry, SeqLike };

export type ChannelSourceWire = "synth" | `pad:${number}` | `sampler:${number}` | `sampler_pad:${number}` | { synth?: unknown } | { sampler_pad?: number } | { pad?: number };
export type Command =
  | { type: "noteOn"; channel: number; note: number; velocity: number }
  | { type: "noteOff"; channel: number; note: number }
  | { type: "setParam"; param: string; value: number }
  | { type: "setPlaying"; playing: boolean }
  | { type: "setTempo"; bpm: number }
  | { type: "triggerPad"; pad: number; velocity: number }
  | { type: "releasePad"; pad: number }
  | { type: "selectPad"; pad: number }
  | { type: "clearPad"; pad: number }
  | { type: "loadSample"; pad: number; path: string }
  | { type: "looper"; track: number; action: string }
  | { type: "armResample"; pad: number; bars: number }
  | { type: "sequencerStep"; channel: number; step: number; active: boolean; velocity: number; note: number; probability?: number }
  | { type: "setSequencerStep"; channel: number; step: number; active: boolean; velocity: number; note: number; probability: number; microShift: number; ratchet: number; gate: number; accent: boolean }
  | { type: "sequencerChannelMute"; channel: number; muted: boolean }
  | { type: "sequencerChannelSolo"; channel: number; solo: boolean }
  | { type: "setRecording"; recording: boolean }
  | { type: "sequencerToggle"; enabled: boolean }
  | { type: "sequencerLength"; steps: number }
  | { type: "selectPattern"; pattern: number }
  | { type: "selectChannel"; channel: number }
  | { type: "setChannelSource"; channel: number; source: string }
  | { type: "clearPattern"; pattern: number }
  | { type: "setMode"; mode: string }
  | { type: "syncHardwareSeq"; channel: number; pattern: number; seqEnabled?: boolean }
  | { type: "panic" }
  | { type: "getProject" }
  | { type: "saveProject"; path: string }
  | { type: "openProject"; path: string }
  | { type: "exportLoop"; track: number; path: string }
  | { type: "exportMaster"; path: string }
  | { type: "audioSettings" }
  | { type: "setAudioSettings"; deviceId?: string; sampleRate?: number; bufferSize?: number; inputDevice?: string };

export type AudioSettings = { deviceId: string; deviceName: string; sampleRate: number; bufferSize: number; inputDevice: string; devices?: string[]; inputDevices?: string[]; streamErrors?: number };
export type HardwareStatus = { connected: boolean; name: string; mode: string; demo: boolean };

export const isTauri = () => typeof window !== "undefined" && ("__TAURI_INTERNALS__" in window || "__TAURI__" in window);

type BridgeOpts = {
  onTelemetry?: (t: Telemetry) => void;
  getSequencer?: () => SeqLike | null;
  onPadPeaks?: (pad: number, peaks: number[][], name: string) => void;
};
let opts: BridgeOpts = {}; let inited = false;

export function initBridge(o: BridgeOpts) {
  opts = o; demoEngine.onTelemetry = o.onTelemetry ?? null; demoEngine.getSeq = o.getSequencer ?? null;
  demoEngine.onPadPeaks = o.onPadPeaks ?? null;
  if (inited) return; inited = true;
  if (isTauri()) {
    listen<Telemetry>("telemetry", e => opts.onTelemetry?.(normalizeTelemetry(e.payload as unknown as Record<string, unknown>))).catch(() => undefined);
    listen<{ pad: number; peaks: number[][]; name?: string }>("pad-peaks", e => opts.onPadPeaks?.(e.payload.pad, e.payload.peaks, e.payload.name ?? "")).catch(() => undefined);
  } else { demoEngine.startTelemetry(); }
}

const finiteNum = (v: unknown, fallback: number): number =>
  typeof v === "number" && Number.isFinite(v) ? v : fallback;
const clampNum = (v: number, min: number, max: number): number => Math.min(max, Math.max(min, v));
const intInRange = (v: unknown, fallback: number, min: number, max: number): number =>
  clampNum(Math.round(finiteNum(v, fallback)), min, max);

function normalizeTelemetry(p?: Record<string, unknown> | null): Telemetry {
  const n = (k: string, d = 0) => finiteNum(p?.[k], d);
  const arr = (k: string, d: unknown[]) => Array.isArray(p?.[k]) ? (p[k] as unknown[]) : d;
  const bpm = clampNum(n("bpm", 120), 20, 300);
  const rawStates = arr("looperStates", arr("looper_states", []));
  const rawPhases = arr("looperPhase", arr("looper_phase", []));
  const params = Array.isArray(p?.params)
    ? (p.params as unknown[]).map(v => finiteNum(v, 0))
    : undefined;
  const notesRaw = (p?.active_notes ?? p?.activeNotes) as unknown;
  const notesLen = typeof p?.active_notes_len === "number" ? Math.max(0, Math.floor(p.active_notes_len as number)) : undefined;
  const activeNotes = Array.isArray(notesRaw)
    ? (notesRaw as unknown[]).slice(0, notesLen ?? notesRaw.length)
      .map(v => typeof v === "number" && Number.isFinite(v) ? Math.round(v) : -1)
      .filter(v => v >= 0 && v <= 127)
    : undefined;
  const padLoadedRaw = (p?.pad_loaded ?? p?.padLoaded) as unknown;
  const seqStepsRaw = p?.seq_steps;
  return {
    playing: Boolean(p?.playing), bpm, bar: Math.max(0, Math.floor(n("bar", 1))), beat: clampNum(Math.floor(n("beat")), 0, 3),
    step16: clampNum(Math.floor(n("step16", n("step_16"))), 0, 63), songStep: Math.max(0, Math.floor(n("songStep", n("song_step")))),
    rmsL: n("rmsL", n("rms_l")), rmsR: n("rmsR", n("rms_r")),
    peakL: n("peakL", n("peak_l")), peakR: n("peakR", n("peak_r")), cpu: n("cpu", n("cpu_load")), voices: Math.max(0, Math.floor(n("voices", n("active_voices")))),
    looperStates: Array.from({ length: 8 }, (_, i) => typeof rawStates[i] === "string" ? rawStates[i] as string : "empty"),
    looperPhase: Array.from({ length: 8 }, (_, i) => clampNum(finiteNum(rawPhases[i], 0), 0, 1)),
    currentStep: intInRange(p?.currentStep ?? p?.current_step, -1, -1, 63),
    resamplingPad: intInRange(p?.resamplingPad ?? p?.resampling_pad, -1, -1, 15),
    selectedPad: intInRange(p?.selectedPad ?? p?.selected_pad, 0, 0, 15),
    params,
    activeNotes,
    padActiveMask: typeof p?.pad_active_mask === "number" && Number.isFinite(p.pad_active_mask)
      ? clampNum(Math.floor(p.pad_active_mask), 0, 0xffff) : undefined,
    padLoaded: Array.isArray(padLoadedRaw) ? (padLoadedRaw as unknown[]).map(x => Boolean(x)) : undefined,
    seqChannel: typeof p?.seq_selected_channel === "number" ? intInRange(p.seq_selected_channel, 0, 0, 15) : undefined,
    seqPattern: typeof p?.seq_active_pattern === "number" ? intInRange(p.seq_active_pattern, 0, 0, 7) : undefined,
    seqSteps: Array.isArray(seqStepsRaw)
      ? Array.from({ length: 8 }, (_, i) => intInRange((seqStepsRaw as unknown[])[i], 0, 0, 255))
      : undefined,
    recording: typeof p?.recording === "boolean" ? p.recording : undefined,
    channelMuted: typeof p?.channel_muted === "number" ? intInRange(p.channel_muted, 0, 0, 0xffff) : undefined,
    channelSolo: typeof p?.channel_solo === "number" ? intInRange(p.channel_solo, 0, 0, 0xffff) : undefined,
  };
}

export async function sendCommand(cmd: Command): Promise<unknown> {
  if (isTauri()) {
    try {
      if (cmd.type === "getProject") return await invoke("get_project");
      if (cmd.type === "audioSettings") return await invoke("audio_settings");
      if (cmd.type === "saveProject") return await invoke("save_project", { path: cmd.path });
      if (cmd.type === "openProject") return await invoke("open_project", { path: cmd.path });
      if (cmd.type === "exportLoop") return await invoke("export_loop", { track: cmd.track, path: cmd.path });
      if (cmd.type === "exportMaster") return await invoke("export_master", { path: cmd.path });
      if (cmd.type === "setAudioSettings") return await invoke("set_audio_settings", { sampleRate: cmd.sampleRate, bufferSize: cmd.bufferSize, device: cmd.deviceId && cmd.deviceId !== "default" ? cmd.deviceId : undefined });
      if (cmd.type === "loadSample") return await invoke("load_sample", { pad: cmd.pad, path: cmd.path });
      if (cmd.type === "setMode") return await invoke("set_mode", { mode: cmd.mode });
      if (cmd.type === "syncHardwareSeq") return await invoke("sync_hardware_sequencer", { channel: cmd.channel, pattern: cmd.pattern, seqEnabled: cmd.seqEnabled });
      await invoke("send_command", { cmd });
      return undefined;
    } catch (e) {
      // User-visible file/settings operations must reach the store so errors
      // are surfaced instead of looking like successful no-ops. Fire-and-forget
      // control messages keep swallowing transient backend failures.
      if (
        cmd.type === "loadSample" || cmd.type === "saveProject" || cmd.type === "openProject" ||
        cmd.type === "audioSettings" || cmd.type === "setAudioSettings" ||
        cmd.type === "exportLoop" || cmd.type === "exportMaster" || cmd.type === "getProject"
      ) throw e;
      return undefined;
    }
  }
  // demo
  switch (cmd.type) {
    case "noteOn": demoEngine.noteOn(cmd.note, cmd.velocity); break;
    case "noteOff": demoEngine.noteOff(cmd.note); break;
    case "setParam": demoEngine.setParam(cmd.param, cmd.value); break;
    case "setRecording": break;
    case "setSequencerStep": break;
    case "sequencerChannelMute": break;
    case "sequencerChannelSolo": break;
    case "setPlaying": demoEngine.setPlaying(cmd.playing); break;
    case "setTempo": demoEngine.bpm = cmd.bpm; demoEngine.setParam("tempo", cmd.bpm); break;
    case "triggerPad": demoEngine.triggerPad(cmd.pad, cmd.velocity); break;
    case "releasePad": demoEngine.releasePad(cmd.pad); break;
    case "clearPad": demoEngine.clearPad(cmd.pad); break;
    case "loadSample": {
      demoEngine.ensure();
      const name = cmd.path.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, "") || `Pad ${cmd.pad + 1}`;
      demoEngine.markPadLoaded(cmd.pad, name);
      const buf = demoEngine.padBuf[cmd.pad];
      opts.onPadPeaks?.(cmd.pad, buf ? peaksFromBuffer(buf) : fakePeaks(cmd.pad + 1), demoEngine.padNames[cmd.pad]);
      break;
    }
    case "looper": demoEngine.looperAction(cmd.track, cmd.action); break;
    case "armResample": demoEngine.armResample(cmd.pad, cmd.bars); break;
    case "panic": demoEngine.panic(); break;
    case "getProject": return { name: "Demo Project", bpm: demoEngine.bpm }; // store owns demo save via localStorage
    case "audioSettings": return { ...demoEngine.audioSettings, devices: ["System Default", "USB Audio Interface", "Launchkey MK4"], inputDevices: ["System Default", "USB Audio Interface"] } as AudioSettings;
    case "setAudioSettings": Object.assign(demoEngine.audioSettings, { deviceId: cmd.deviceId ?? demoEngine.audioSettings.deviceId, sampleRate: cmd.sampleRate ?? demoEngine.audioSettings.sampleRate, bufferSize: cmd.bufferSize ?? demoEngine.audioSettings.bufferSize, inputDevice: cmd.inputDevice ?? demoEngine.audioSettings.inputDevice }); return { ...demoEngine.audioSettings };
    // Demo project persistence is owned by the store (it has the full UI state).
    case "saveProject": break;
    case "exportLoop":
      if (!Number.isInteger(cmd.track) || cmd.track < 0 || cmd.track >= 8) throw new Error("track out of range");
      if (!demoEngine.loopers[cmd.track]?.url) throw new Error("invalid or empty track");
      demoEngine.looperAction(cmd.track, "export");
      return undefined;
    case "exportMaster": return demoEngine.exportMaster(cmd.path);
    default: break; // sequencer edits already optimistic in store; demo reads them via getSequencer
  }
  return undefined;
}

/** Rust `protocol::Project` (serde) -> store-friendly partial state. */
export function normalizeProject(raw: unknown): Record<string, unknown> | null {
  if (!raw || typeof raw !== "object") return null;
  const p = raw as Record<string, unknown>;
  const params: Record<string, number> = {};
  if (Array.isArray(p.params)) {
    for (const pair of p.params as unknown[]) {
      if (Array.isArray(pair) && typeof pair[0] === "string" && typeof pair[1] === "number" && Number.isFinite(pair[1])) {
        params[pair[0]] = pair[1];
      }
    }
  }
  const srcStr = (s: unknown): string => {
    if (s === "synth") return "synth";
    if (typeof s === "string") {
      const m = /^(?:pad|sampler|sampler_pad):(\d+)$/.exec(s);
      if (m) {
        const n = Number(m[1]);
        return Number.isInteger(n) && n >= 0 && n < 16 ? `pad:${n}` : "synth";
      }
      return "synth";
    }
    if (s && typeof s === "object") {
      const o = s as Record<string, unknown>;
      if ("synth" in o) return "synth";
      const n = o.sampler_pad ?? o.samplerPad ?? o.pad;
      if (typeof n === "number" && Number.isInteger(n) && n >= 0 && n < 16) return `pad:${n}`;
      if (typeof n === "string" && /^\d+$/.test(n)) {
        const parsed = Number(n);
        if (Number.isInteger(parsed) && parsed >= 0 && parsed < 16) return `pad:${parsed}`;
      }
    }
    return "synth";
  };
  const sources = Array.isArray(p.channel_sources) ? (p.channel_sources as unknown[]).map(srcStr) : [];
  const names = ["Synth Lead", "Kick", "Snare", "Hat", "Chord Pad", "Perc", "Bass Synth", "Pluck"];
  const mkStep = () => ({ active: false, velocity: 100, note: 60, probability: 1, micro_shift: 0, ratchet: 1, gate: 1, accent: false });
  const stepFrom = (raw: unknown) => {
    if (!raw || typeof raw !== "object") return mkStep();
    const st = raw as Record<string, unknown>;
    return {
      active: Boolean(st.active),
      velocity: intInRange(st.velocity, 100, 0, 127),
      note: intInRange(st.note, 60, 0, 127),
      probability: clampNum(finiteNum(st.probability, 1), 0, 1),
      micro_shift: intInRange(st.micro_shift ?? st.microShift, 0, -128, 127),
      ratchet: intInRange(st.ratchet, 1, 1, 4),
      gate: clampNum(finiteNum(st.gate, 1), 0.1, 2),
      accent: Boolean(st.accent),
    };
  };
  const rp = Array.isArray(p.patterns) ? (p.patterns as unknown[]) : [];
  const patterns = Array.from({ length: 8 }, (_, pi) =>
    Array.from({ length: 8 }, (_, ci) => {
      const rawCh = Array.isArray(rp[pi]) ? (rp[pi] as unknown[])[ci] : undefined;
      const rawSteps = Array.isArray(rawCh) ? (rawCh as unknown[]) : [];
      return {
        name: names[ci],
        source: sources[ci] ?? "synth",
        muted: false,
        steps: Array.from({ length: 64 }, (_, si) => stepFrom(rawSteps[si])),
      };
    }),
  );
  const rawNames = Array.isArray(p.sample_names) ? (p.sample_names as unknown[]) : [];
  const sampleNames = Array.from({ length: 16 }, (_, i) => typeof rawNames[i] === "string" ? rawNames[i] as string : "");
  const rawMuted = Array.isArray(p.channel_muted) ? (p.channel_muted as unknown[]) : [];
  const rawSolo = Array.isArray(p.channel_solo) ? (p.channel_solo as unknown[]) : [];
  const channelMuted = Array.from({ length: 8 }, (_, i) => Boolean(rawMuted[i]));
  const channelSolo = Array.from({ length: 8 }, (_, i) => Boolean(rawSolo[i]));
  const rawPadParams = Array.isArray(p.pad_params) ? (p.pad_params as unknown[]) : [];
  const padParams = Array.from({ length: 16 }, (_, i) => {
    const row = Array.isArray(rawPadParams[i]) ? (rawPadParams[i] as unknown[]) : [];
    const out: Record<string, number> = {};
    for (const pair of row) {
      if (Array.isArray(pair) && typeof pair[0] === "string" && typeof pair[1] === "number" && Number.isFinite(pair[1])) {
        out[pair[0]] = pair[1];
      }
    }
    return out;
  });
  const bpmRaw = p.bpm;
  return {
    name: typeof p.name === "string" ? p.name : undefined,
    bpm: typeof bpmRaw === "number" && Number.isFinite(bpmRaw) ? clampNum(bpmRaw, 20, 300) : undefined,
    swing: typeof p.swing === "number" && Number.isFinite(p.swing) ? clampNum(p.swing, 0, 1) : undefined,
    masterGain: typeof p.master_gain === "number" && Number.isFinite(p.master_gain) ? clampNum(p.master_gain, 0, 1) : undefined,
    params,
    seqEnabled: typeof p.sequencer_enabled === "boolean" ? p.sequencer_enabled : undefined,
    seqLength: p.pattern_length !== undefined ? intInRange(p.pattern_length, 16, 1, 64) : undefined,
    activePattern: p.active_pattern !== undefined ? intInRange(p.active_pattern, 0, 0, 7) : undefined,
    patterns,
    sampleNames,
    channelMuted,
    channelSolo,
    padParams,
  };
}

export async function getHardwareStatus(): Promise<HardwareStatus> {
  if (isTauri()) {
    try { const r = await invoke<HardwareStatus>("hardware_status"); return { connected: Boolean(r.connected), name: r.name || "Launchkey MK4", mode: r.mode || "DAW", demo: false }; }
    catch { return { connected: false, name: "Launchkey MK4", mode: "DAW", demo: false }; }
  }
  return { connected: false, name: "Launchkey MK4 (demo)", mode: "Demo mode — connect Launchkey in desktop app", demo: true };
}
export async function getPadPeaks(pad: number): Promise<number[][]> {
  if (!Number.isInteger(pad) || pad < 0 || pad >= 16) return [];
  if (isTauri()) {
    try {
      const flat = await invoke<number[]>("get_pad_peaks", { pad, points: 256 });
      const pairs: number[][] = [];
      for (let i = 0; i + 1 < flat.length; i += 2) {
        const mn = flat[i], mx = flat[i + 1];
        if (Number.isFinite(mn) && Number.isFinite(mx)) pairs.push([mn, mx]);
      }
      return pairs;
    } catch { return []; }
  }
  const buf = demoEngine.padBuf[pad];
  if (buf) return peaksFromBuffer(buf);
  return demoEngine.padLoaded[pad] ? fakePeaks(pad + 1) : [];
}
export { demoEngine };
export type { Telemetry as BridgeTelemetry };
