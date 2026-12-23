import * as React from "react";
import { useStudio } from "@/store/useStudioStore";
import { TransportBar } from "@/components/layout/TransportBar";
import { HardwareStatus } from "@/components/layout/HardwareStatus";
import { AudioSettingsDialog } from "@/components/layout/AudioSettingsDialog";
const Launchkey3D = React.lazy(() => import("@/components/hardware/Launchkey3D").then(m => ({ default: m.Launchkey3D })));
import { SynthRack } from "@/components/synth/SynthRack";
import { PadGrid } from "@/components/sampler/PadGrid";
import { WaveformEditor } from "@/components/sampler/WaveformEditor";
import { LooperDeck } from "@/components/looper/LooperDeck";
import { ChannelRack } from "@/components/sequencer/ChannelRack";
import { Card, CardHeader, CardTitle, CardContent } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { isTauri } from "@/lib/tauriBridge";
import { isSynthWindow, synthWindowOpen } from "@/lib/synthWindow";
import { Keyboard, Box, ChevronDown, ChevronUp } from "lucide-react";

const PIANO_MAP: Record<string, number> = {
  KeyA: 0, KeyW: 1, KeyS: 2, KeyE: 3, KeyD: 4, KeyF: 5, KeyT: 6, KeyG: 7, KeyY: 8, KeyH: 9, KeyU: 10, KeyJ: 11, KeyK: 12, KeyO: 13, KeyL: 14, KeyP: 15, Semicolon: 16, Quote: 17,
};
function useKeyboard() {
  React.useEffect(() => {
    const down = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      if (el && ["INPUT", "SELECT", "TEXTAREA"].includes(el.tagName)) return;
      const s = useStudio.getState();
      if (e.code === "Space") { e.preventDefault(); if (!e.repeat) s.togglePlay(); return; }
      if ((e.ctrlKey || e.metaKey) && e.code === "KeyS") { e.preventDefault(); void s.saveProject(); return; }
      if (e.code === "KeyZ" && !e.repeat) s.setOctave(s.octave - 1);
      if (e.code === "KeyX" && !e.repeat) s.setOctave(s.octave + 1);
      if (e.code === "KeyR" && !e.repeat) { const next = !s.recording; if (next && !s.seqEnabled) s.toggleSeq(true); s.setRecording(next); return; }
      if (e.code === "ArrowLeft") { e.preventDefault(); s.selectPattern((s.activePattern + 7) % 8); return; }
      if (e.code === "ArrowRight") { e.preventDefault(); s.selectPattern((s.activePattern + 1) % 8); return; }
      const pad = /^Digit([1-8])$/.exec(e.code);
      if (pad && !e.repeat) { s.triggerPad(Number(pad[1]) - 1, 110); return; }
      if (e.code in PIANO_MAP && !e.repeat) { const base = s.octave * 12 + 12; s.noteOn(base + PIANO_MAP[e.code], 100); }
    };
    const up = (e: KeyboardEvent) => {
      const s = useStudio.getState();
      const pad = /^Digit([1-8])$/.exec(e.code); if (pad) { s.releasePad(Number(pad[1]) - 1); return; }
      if (e.code in PIANO_MAP) { const base = s.octave * 12 + 12; s.noteOff(base + PIANO_MAP[e.code]); }
    };
    window.addEventListener("keydown", down); window.addEventListener("keyup", up);
    return () => { window.removeEventListener("keydown", down); window.removeEventListener("keyup", up); };
  }, []);
}

function ShortcutsCard() {
  const rows: Array<[string, string]> = [
    ["Space", "Play / stop"], ["R", "Arm live sequencer recording"], ["A W S E D F…", "Piano (C current octave)"], ["Z / X", "Octave − / +"],
    ["1 – 8", "Trigger pads 1–8"], ["← / →", "Prev / next pattern"], ["Ctrl+S", "Save project (demo download)"],
    ["Shift + knob", "Fine adjust"], ["Dbl-click knob", "Reset to default"], ["Shift / right-click pad", "Arm resample (1 bar)"],
  ];
  return <Card>
    <CardHeader className="py-1.5"><CardTitle className="flex items-center gap-1.5"><Keyboard className="h-3.5 w-3.5 text-amber-400" /> Shortcuts</CardTitle></CardHeader>
    <CardContent className="space-y-1 p-3">
      {rows.map(([k, v]) => <div key={k} className="flex items-baseline justify-between gap-2 text-[11px]"><kbd className="rounded border border-zinc-700 bg-zinc-900 px-1.5 py-0.5 font-mono text-[10px] text-zinc-200">{k}</kbd><span className="text-right text-zinc-400">{v}</span></div>)}
    </CardContent>
  </Card>;
}

function usePadFileDrop() {
  React.useEffect(() => {
    if (!isTauri()) return;
    let unlisten: (() => void) | undefined;
    (async () => {
      try {
        const { getCurrentWebview } = await import("@tauri-apps/api/webview");
        unlisten = await getCurrentWebview().onDragDropEvent(e => {
          if (e.payload.type !== "drop") return;
          const files = (e.payload as { paths?: string[] }).paths ?? [];
          const wav = files.find(f => /\.(wav|aiff?|flac|mp3|ogg)$/i.test(f)) ?? files[0];
          if (!wav) return;
          const st = useStudio.getState();
          void st.loadPadPath(st.selectedPad, wav);
        });
      } catch { /* drag-drop unavailable */ }
    })();
    return () => { unlisten?.(); };
  }, []);
}

export default function App() {
  const init = useStudio(s => s.init); const mode = useStudio(s => s.mode); const hw = useStudio(s => s.hardware);
  const synthDetached = isSynthWindow();
  const [synthOpen, setSynthOpen] = React.useState(false);
  React.useEffect(() => {
    if (synthDetached || !isTauri()) return;
    let alive = true;
    const poll = async () => { const open = await synthWindowOpen(); if (alive) setSynthOpen(open); };
    void poll();
    const id = window.setInterval(() => void poll(), 2000);
    return () => { alive = false; window.clearInterval(id); };
  }, [synthDetached]);
  const [deckOpen, setDeckOpen] = React.useState(false);
  const playing = useStudio(s => s.playing); const t = useStudio(s => s.telemetry); const bpm = useStudio(s => s.bpm);
  React.useEffect(() => { init(); }, [init]);
  useKeyboard();
  usePadFileDrop();
  const tauri = isTauri();
  if (synthDetached) {
    return <div className="flex h-screen flex-col overflow-y-auto bg-zinc-950 p-3 text-zinc-200">
      <SynthRack />
      <p className="mt-2 text-center font-mono text-[10px] text-zinc-600">Detached synth window — same engine &amp; hardware as the main window. Close to reattach.</p>
    </div>;
  }
  return <div className="flex h-screen flex-col bg-zinc-950 text-zinc-200">
    <TransportBar />
    {!tauri && <div className="flex items-center gap-2 border-b border-amber-500/25 bg-amber-500/10 px-3 py-1 text-[11px] text-amber-200/90">
      <Badge variant="amber">DEMO MODE</Badge><span>Browser preview — built-in WebAudio engine. Desktop app (Tauri) drives the Rust DSP + Launchkey MK4.</span>
      <span className="ml-auto hidden md:inline font-mono text-[10px] text-amber-200/70">Space = play · click pads / piano to trigger sound</span></div>}
    <div className="flex shrink-0 items-center gap-2 border-b border-zinc-800 bg-panel px-3 py-1">
      <button type="button" onClick={() => setDeckOpen(o => !o)} aria-expanded={deckOpen}
        className="hw-btn inline-flex items-center gap-1.5 rounded-md border border-zinc-700 bg-zinc-800 px-2.5 py-1 text-[11px] font-medium text-zinc-200">
        <Box className="h-3.5 w-3.5 text-amber-400" />
        Launchkey Mini 25 MK4 — 3D deck
        {deckOpen ? <ChevronUp className="h-3.5 w-3.5" /> : <ChevronDown className="h-3.5 w-3.5" />}
      </button>
      <span className="hidden font-mono text-[10px] text-zinc-600 md:inline">{deckOpen ? "click pads & keys, drag encoders, drag to orbit" : "collapsed — controls below are hardware-styled; expand for the 3D model"}</span>
    </div>
    {deckOpen && (
      <section aria-label="3D Launchkey hardware deck" className="h-[300px] shrink-0 border-b border-zinc-800 p-2">
        <React.Suspense fallback={<div className="instrument-panel flex h-full items-center justify-center"><span className="faceplate-label">Loading 3D deck…</span></div>}>
          <Launchkey3D />
        </React.Suspense>
      </section>
    )}
    <div className="flex min-h-0 flex-1">
      <main className="min-w-0 flex-1 space-y-3 overflow-y-auto p-3">
        {mode === "looper" && <><LooperDeck /><PadGrid /><WaveformEditor /></>}
        {mode === "sampler" && <><PadGrid /><WaveformEditor /><LooperDeck /></>}
        {mode === "sequencer" && <><ChannelRack /><PadGrid compact /></>}
        {!synthOpen && <SynthRack />}
        {synthOpen && <div className="rounded-md border border-zinc-800 bg-zinc-900/60 px-3 py-2 font-mono text-[11px] text-zinc-400">Synth is open in its detached window — close that window to reattach it here.</div>}
      </main>
      <aside className="hidden w-[288px] shrink-0 space-y-3 overflow-y-auto border-l border-zinc-800 bg-panel/60 p-3 lg:block">
        <HardwareStatus />
        <ShortcutsCard />
        <Card>
          <CardHeader className="py-1.5"><CardTitle>Status</CardTitle></CardHeader>
          <CardContent className="space-y-1.5 p-3 font-mono text-[11px] text-zinc-400">
            <div className="flex justify-between"><span>Transport</span><span className={playing ? "text-green-300" : "text-zinc-200"}>{playing ? "PLAYING" : "STOPPED"}</span></div>
            <div className="flex justify-between"><span>Tempo</span><span className="text-zinc-100">{bpm} BPM</span></div>
            <div className="flex justify-between"><span>Bar / Beat</span><span className="text-zinc-100">{t.bar} / {t.beat + 1}</span></div>
            <div className="flex justify-between"><span>Step</span><span className="text-green-300">{t.currentStep >= 0 ? t.currentStep + 1 : "—"}</span></div>
            <div className="flex justify-between"><span>Runtime</span><span>{tauri ? "Tauri / Rust" : "Browser demo"}</span></div>
            <div className="flex justify-between"><span>Engine</span><span>{hw.demo ? "demoEngine.ts" : "dsp-engine"}</span></div>
          </CardContent>
        </Card>
      </aside>
    </div>
    <footer className="flex flex-wrap items-center gap-x-3 gap-y-0.5 border-t border-zinc-800 bg-panel px-3 py-1 font-mono text-[10px] text-zinc-500">
      <span><span className="text-zinc-300 font-semibold">NOIZMAKER</span> · Launchloop Studio</span>
      <span>Space play · A–' piano · Z/X octave · 1–8 pads · ←/→ pattern · Ctrl+S save</span>
      <span className="ml-auto">{playing ? <span className="text-green-400">● PLAYING {bpm} BPM</span> : "■ STOPPED"} · {hw.connected ? hw.name : "demo engine"} · Bar {t.bar}</span>
    </footer>
    <AudioSettingsDialog />
  </div>;
}
