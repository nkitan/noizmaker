import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { demoEngine, type Telemetry, type SeqLike } from "./demoEngine";
import { fakePeaks } from "./demoEngine";

export type { Telemetry, SeqLike };

export type ChannelSourceWire = "synth" | `pad:${number}` | { synth?: unknown } | { pad?: number };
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

export type AudioSettings = { deviceId: string; deviceName: string; sampleRate: number; bufferSize: number; inputDevice: string; devices?: string[]; inputDevices?: string[] };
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

function normalizeTelemetry(p?: Record<string, unknown> | null): Telemetry {
  const n = (k: string, d = 0) => typeof p?.[k] === "number" ? Number(p[k]) : d;
  const arr = (k: string, d: unknown[]) => Array.isArray(p?.[k]) ? (p[k] as unknown[]) : d;
  return {
    playing: Boolean(p?.playing), bpm: n("bpm", 120) || 120, bar: n("bar", 1), beat: n("beat"), step16: n("step16", n("step_16")),
    songStep: n("songStep", n("song_step")), rmsL: n("rmsL", n("rms_l")), rmsR: n("rmsR", n("rms_r")),
    peakL: n("peakL", n("peak_l")), peakR: n("peakR", n("peak_r")), cpu: n("cpu", n("cpu_load")), voices: n("voices", n("active_voices")),
    looperStates: arr("looperStates", arr("looper_states", Array(8).fill("empty"))) as string[],
    looperPhase: arr("looperPhase", arr("looper_phase", Array(8).fill(0))) as number[],
    currentStep: n("currentStep", n("current_step", -1)), resamplingPad: n("resamplingPad", n("resampling_pad", -1)),
    selectedPad: n("selectedPad", n("selected_pad")),
    params: Array.isArray(p?.params) ? (p.params as number[]) : undefined,
    activeNotes: (() => {
      const notes = (p?.active_notes ?? p?.activeNotes) as number[] | undefined;
      const len = typeof p?.active_notes_len === "number" ? p.active_notes_len : notes?.length;
      return Array.isArray(notes) && len !== undefined ? notes.slice(0, len) : undefined;
    })(),
    padActiveMask: typeof p?.pad_active_mask === "number" ? p.pad_active_mask : undefined,
    padLoaded: (() => { const v = (p?.pad_loaded ?? p?.padLoaded) as unknown; return Array.isArray(v) ? v.map(x => Boolean(x)) : undefined; })(),
    seqChannel: typeof p?.seq_selected_channel === "number" ? p.seq_selected_channel : undefined,
    seqPattern: typeof p?.seq_active_pattern === "number" ? p.seq_active_pattern : undefined,
    seqSteps: Array.isArray(p?.seq_steps) ? (p.seq_steps as number[]) : undefined,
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
      // Sample-load failures must reach the store (was: silent no-op while
      // the UI optimistically marked the pad loaded -- pads appeared dead).
      if (cmd.type === "loadSample") throw e;
      return undefined;
    }
  }
  // demo
  switch (cmd.type) {
    case "noteOn": demoEngine.noteOn(cmd.note, cmd.velocity); break;
    case "noteOff": demoEngine.noteOff(cmd.note); break;
    case "setParam": demoEngine.setParam(cmd.param, cmd.value); break;
    case "setPlaying": demoEngine.setPlaying(cmd.playing); break;
    case "setTempo": demoEngine.bpm = cmd.bpm; demoEngine.setParam("tempo", cmd.bpm); break;
    case "triggerPad": demoEngine.triggerPad(cmd.pad, cmd.velocity); break;
    case "releasePad": demoEngine.releasePad(cmd.pad); break;
    case "loadSample": demoEngine.ensure(); demoEngine.padLoaded[cmd.pad] = true; demoEngine.padNames[cmd.pad] = cmd.path.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, "") || `Pad ${cmd.pad + 1}`; opts.onPadPeaks?.(cmd.pad, fakePeaks(cmd.pad + 1), demoEngine.padNames[cmd.pad]); break;
    case "looper": demoEngine.looperAction(cmd.track, cmd.action); break;
    case "armResample": demoEngine.armResample(cmd.pad, cmd.bars); break;
    case "panic": demoEngine.panic(); break;
    case "getProject": return { name: "Demo Project", bpm: demoEngine.bpm }; // store owns demo save via localStorage
    case "audioSettings": return { ...demoEngine.audioSettings, devices: ["System Default", "USB Audio Interface", "Launchkey MK4"], inputDevices: ["System Default", "USB Audio Interface"] } as AudioSettings;
    case "setAudioSettings": Object.assign(demoEngine.audioSettings, { deviceId: cmd.deviceId ?? demoEngine.audioSettings.deviceId, sampleRate: cmd.sampleRate ?? demoEngine.audioSettings.sampleRate, bufferSize: cmd.bufferSize ?? demoEngine.audioSettings.bufferSize, inputDevice: cmd.inputDevice ?? demoEngine.audioSettings.inputDevice }); return { ...demoEngine.audioSettings };
    case "saveProject": try { localStorage.setItem("noizmaker-demo-project", cmd.path); } catch { /* noop */ } break;
    case "exportLoop": demoEngine.looperAction(cmd.track, "export"); break;
    case "exportMaster": break;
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
      if (Array.isArray(pair) && typeof pair[0] === "string" && typeof pair[1] === "number") params[pair[0]] = pair[1];
    }
  }
  const srcStr = (s: unknown): string => {
    if (s === "synth") return "synth";
    if (s && typeof s === "object") {
      const o = s as Record<string, unknown>;
      const n = o.sampler_pad ?? o.samplerPad ?? o.pad;
      if (typeof n === "number") return `pad:${n}`;
    }
    return "synth";
  };
  const sources = Array.isArray(p.channel_sources) ? (p.channel_sources as unknown[]).map(srcStr) : [];
  const names = ["Synth Lead", "Kick", "Snare", "Hat", "Chord Pad", "Perc", "Bass Synth", "Pluck"];
  const mkStep = () => ({ active: false, velocity: 100, note: 60, probability: 1 });
  const rp = Array.isArray(p.patterns) ? (p.patterns as unknown[]) : [];
  const patterns = Array.from({ length: 8 }, (_, pi) =>
    Array.from({ length: 8 }, (_, ci) => {
      const rawCh = Array.isArray(rp[pi]) ? (rp[pi] as unknown[])[ci] : undefined;
      const rawSteps = Array.isArray(rawCh) ? (rawCh as unknown[]) : [];
      return {
        name: names[ci],
        source: sources[ci] ?? "synth",
        muted: false,
        steps: Array.from({ length: 64 }, (_, si) => {
          const st = rawSteps[si] as Record<string, unknown> | undefined;
          return st
            ? { active: Boolean(st.active), velocity: Number(st.velocity ?? 100), note: Number(st.note ?? 60), probability: Number(st.probability ?? 1) }
            : mkStep();
        }),
      };
    }),
  );
  const sampleNames = Array.isArray(p.sample_names) ? (p.sample_names as unknown[]).map(x => String(x ?? "")) : [];
  return {
    name: typeof p.name === "string" ? p.name : undefined,
    bpm: typeof p.bpm === "number" ? p.bpm : undefined,
    swing: typeof p.swing === "number" ? p.swing : undefined,
    masterGain: typeof p.master_gain === "number" ? p.master_gain : undefined,
    params,
    seqEnabled: typeof p.sequencer_enabled === "boolean" ? p.sequencer_enabled : undefined,
    seqLength: typeof p.pattern_length === "number" ? p.pattern_length : undefined,
    activePattern: typeof p.active_pattern === "number" ? p.active_pattern : undefined,
    patterns,
    sampleNames,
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
  if (isTauri()) { try { const flat = await invoke<number[]>("get_pad_peaks", { pad, points: 256 }); const pairs: number[][] = []; for (let i = 0; i + 1 < flat.length; i += 2) pairs.push([flat[i], flat[i + 1]]); return pairs.length ? pairs : fakePeaks(pad + 1); } catch { return fakePeaks(pad + 1); } }
  const buf = demoEngine.padBuf[pad]; if (buf) { const { peaksFromBuffer } = await import("./demoEngine"); return peaksFromBuffer(buf); }
  return fakePeaks(pad + 1);
}
export { demoEngine };
export type { Telemetry as BridgeTelemetry };
