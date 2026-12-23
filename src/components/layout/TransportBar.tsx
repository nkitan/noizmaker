import * as React from "react";
import { useStudio } from "@/store/useStudioStore";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { RotaryKnob } from "@/components/synth/RotaryKnob";
import { TabsList, TabsTrigger } from "@/components/ui/tabs";
import { sendCommand } from "@/lib/tauriBridge";
import { Play, Square, Circle, Settings, Save, FolderOpen, Download, AudioLines, Hand, CircleDot } from "lucide-react";
import { cn } from "@/lib/utils";

function Meter({ value, label }: { value: number; label: string }) {
  const pct = Math.min(100, Math.max(0, value * 140));
  const color = value > .85 ? "bg-red-500" : value > .6 ? "bg-amber-400" : "bg-green-400";
  return <div className="flex items-center gap-1">
    <span className="w-3 font-mono text-[9px] text-zinc-500">{label}</span>
    <div className="relative h-2.5 w-24 overflow-hidden rounded-sm bg-zinc-800 border border-zinc-700">
      <div className={cn("h-full transition-[width] duration-75", color)} style={{ width: `${pct}%` }} />
      <div className="absolute inset-y-0 left-[70%] w-px bg-black/50" /></div>
    </div>;
}
export function TransportBar() {
  const playing = useStudio(s => s.playing); const togglePlay = useStudio(s => s.togglePlay); const setPlaying = useStudio(s => s.setPlaying);
  const bpm = useStudio(s => s.bpm); const setBpm = useStudio(s => s.setBpm); const tapTempo = useStudio(s => s.tapTempo);
  const mode = useStudio(s => s.mode); const setMode = useStudio(s => s.setMode);
  const seqEnabled = useStudio(s => s.seqEnabled); const toggleSeq = useStudio(s => s.toggleSeq);
  const swing = useStudio(s => s.swing); const setParam = useStudio(s => s.setParam);
  const recording = useStudio(s => s.recording); const setRecording = useStudio(s => s.setRecording);
  const master = useStudio(s => s.masterGain); const t = useStudio(s => s.telemetry);
  const setSettingsOpen = useStudio(s => s.setSettingsOpen); const saveProject = useStudio(s => s.saveProject); const openProject = useStudio(s => s.openProject);
  const [masterRec, setMasterRec] = React.useState(false);
  const panic = useStudio(s => s.panic); const saveMsg = useStudio(s => s.saveMsg); const showMessage = useStudio(s => s.showMessage);
  const armed = useStudio(s => s.looperTracks.some(x => x.state === "recording" || x.state === "armed"));
  return <header className="flex flex-wrap items-center gap-x-3 gap-y-1.5 border-b border-zinc-800 bg-panel px-3 py-1.5 shadow-inset1 z-20">
    <div className="flex items-center gap-2 pr-1">
      <div className="flex h-8 w-8 items-center justify-center rounded-md bg-amber-500 text-zinc-950 shadow"><AudioLines className="h-5 w-5" /></div>
      <div className="leading-tight">
        <div className="text-[13px] font-bold tracking-wide">NOIZ<span className="text-amber-400">MAKER</span></div>
        <div className="text-[9px] tracking-[0.2em] text-zinc-500">LAUNCHLOOP STUDIO</div>
      </div>
    </div>

    <div className="flex items-center gap-1">
      <Button size="icon" variant={playing ? "play" : "default"} onClick={togglePlay} title="Play / Stop (Space)"><Play className={cn("h-4 w-4", playing && "fill-current")} /></Button>
      <Button size="icon" variant="default" onClick={() => setPlaying(false)} title="Stop"><Square className="h-3.5 w-3.5" /></Button>
      <Button size="icon" variant={armed ? "danger" : "ghost"} onClick={() => useStudio.getState().looperAction(0, (armed ? "stop" : "armRecord"))} title="Arm looper track 1"><Circle className={cn("h-4 w-4 text-red-500", armed && "animate-pulseRed fill-red-500")} /></Button>
      <Button size="xs" variant="danger" onClick={panic} title="Panic — all notes off">PANIC</Button>
    </div>

    <div className="flex items-center gap-1.5 rounded-md border border-zinc-800 bg-zinc-950/70 px-2 py-1">
      <button onClick={tapTempo} title="Tap tempo" className="rounded border border-zinc-700 bg-zinc-900 p-1 text-zinc-300 hover:bg-zinc-800"><Hand className="h-3.5 w-3.5" /></button>
      <input type="number" min={40} max={240} value={bpm} aria-label="Tempo BPM" onChange={e => setBpm(Number(e.target.value) || 120)}
        className="w-[52px] bg-transparent text-center font-mono text-[15px] font-bold text-amber-300 outline-none focus:ring-1 focus:ring-amber-500/60 rounded" />
      <span className="font-mono text-[9px] text-zinc-500">BPM</span>
      <div className="ml-1"><RotaryKnob label="Swing" value={swing} min={0} max={1} def={0} size={34} onChange={v => setParam("swing", v)} format={v => `${Math.round(v * 100)}%`} /></div>
    </div>

    <div className="flex items-center gap-2 rounded-md border border-zinc-800 bg-zinc-950/70 px-2 py-1">
      <div className="font-mono text-[10px] leading-tight">
        <div><span className="text-zinc-500">BAR</span> <span className="text-zinc-100">{String(t.bar).padStart(3, "0")}</span> <span className="text-zinc-500">BEAT</span> <span className={playing ? "text-green-300" : "text-zinc-100"}>{t.beat + 1}</span></div>
        <div className="text-zinc-500">STEP <span className="text-zinc-200">{t.currentStep >= 0 ? t.currentStep + 1 : "—"}</span> · VOICES {t.voices}</div>
      </div>
    </div>

    <TabsList>
      <TabsTrigger active={mode === "looper"} onClick={() => setMode("looper")}>Looper</TabsTrigger>
      <TabsTrigger active={mode === "sampler"} onClick={() => setMode("sampler")}>Sampler</TabsTrigger>
      <TabsTrigger active={mode === "sequencer"} onClick={() => setMode("sequencer")}>Sequencer</TabsTrigger>
    </TabsList>
    <label className="flex items-center gap-1.5 text-[11px] text-zinc-400">Seq
      <Switch checked={seqEnabled} onCheckedChange={v => toggleSeq(v)} label="Sequencer enable" />
    </label>
    <Button size="xs" variant={recording ? "danger" : "outline"} onClick={() => {
      const next = !recording;
      if (next && !seqEnabled) toggleSeq(true);
      setRecording(next);
    }} title="Live-record keys and sampler pads into the active sequencer channel (R)" aria-pressed={recording}>
      <CircleDot className={cn("h-3 w-3", recording && "animate-pulseRed")} /> {recording ? "REC ARMED" : "Seq Rec"}
    </Button>

    <div className="ml-auto flex items-center gap-3">
      <div className="hidden lg:flex flex-col gap-[3px]"><Meter value={t.rmsL} label="L" /><Meter value={t.rmsR} label="R" /></div>
      <div className="hidden md:flex flex-col items-center">
        <RotaryKnob label="Master" value={master} min={0} max={1} def={.8} size={36} onChange={v => setParam("master_gain", v)} format={v => `${Math.round(v * 100)}%`} />
      </div>
      <span className="hidden xl:inline rounded border border-zinc-800 bg-zinc-950 px-1.5 py-1 font-mono text-[10px] text-zinc-400">CPU {(t.cpu * 100).toFixed(0)}%</span>
      <div className="flex items-center gap-1">
        <Button size="xs" variant="outline" onClick={() => void saveProject()}><Save className="h-3 w-3" /> Save</Button>
        <Button size="xs" variant="outline" onClick={() => void openProject()}><FolderOpen className="h-3 w-3" /> Open</Button>
        <Button size="xs" variant={masterRec ? "danger" : "outline"} onClick={() => {
          void sendCommand({ type: "exportMaster", path: "master.wav" })
            .then(res => setMasterRec(prev => typeof res === "boolean" ? res : !prev))
            .catch(e => showMessage(`Master export failed: ${String(e)}`, 4000));
        }} title={masterRec ? "Stop recording and write master.wav" : "Start recording master bus to master.wav (press Export again to write)"}><Download className="h-3 w-3" /> {masterRec ? "Stop + Export" : "Record Master"}</Button>
        <Button size="icon" variant="ghost" onClick={() => setSettingsOpen(true)} title="Audio settings"><Settings className="h-4 w-4" /></Button>
      </div>
    </div>
    {saveMsg && <span className="w-full text-right font-mono text-[10px] text-green-400 sm:w-auto">{saveMsg}</span>}
  </header>;
}
