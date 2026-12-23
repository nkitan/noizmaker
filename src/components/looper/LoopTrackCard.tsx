import { useStudio } from "@/store/useStudioStore";
import { Button } from "@/components/ui/button";
import { sendCommand } from "@/lib/tauriBridge";
import { Circle, Download, Eraser, Pause, Play, Repeat, Undo2 } from "lucide-react";
import { cn } from "@/lib/utils";

const STATE_STYLE: Record<string, { pill: string; label: string; ring: string }> = {
  empty: { pill: "bg-zinc-800 text-zinc-400 border-zinc-700", label: "EMPTY", ring: "#3f3f46" },
  armed: { pill: "bg-red-500/20 text-red-300 border-red-500/50 animate-blink", label: "ARMED", ring: "#ef4444" },
  recording: { pill: "bg-red-600 text-white border-red-500 animate-pulseRed", label: "REC", ring: "#ef4444" },
  playing: { pill: "bg-green-500/20 text-green-300 border-green-500/40", label: "PLAYING", ring: "#22c55e" },
  overdubbing: { pill: "bg-orange-500/25 text-orange-200 border-orange-500/50 animate-pulse", label: "OVERDUB", ring: "#f97316" },
  muted: { pill: "bg-amber-500/20 text-amber-300 border-amber-500/40", label: "MUTED", ring: "#f59e0b" },
};
function Ring({ phase, color, state }: { phase: number; color: string; state: string }) {
  const r = 30, c = 2 * Math.PI * r; const dash = c * Math.min(1, Math.max(0, phase));
  return <svg width="76" height="76" viewBox="0 0 76 76" className="-rotate-90">
    <circle cx="38" cy="38" r={r} fill="none" stroke="#27272a" strokeWidth="5" />
    <circle cx="38" cy="38" r={r} fill="none" stroke={color} strokeWidth="5" strokeLinecap="round" strokeDasharray={`${dash} ${c}`} className={state === "recording" ? "animate-pulseRed" : ""} />
  </svg>;
}
export function LoopTrackCard({ index }: { index: number }) {
  const track = useStudio(s => s.looperTracks[index]); const looperAction = useStudio(s => s.looperAction); const showMessage = useStudio(s => s.showMessage);
  const st = STATE_STYLE[track?.state] ?? STATE_STYLE.empty;
  const phase = track?.phase ?? 0;
  const act = (a: string) => looperAction(index, a);
  return <div className="rounded-lg border border-zinc-800 bg-panel2 p-2.5 shadow-inset1">
    <div className="mb-1 flex items-center justify-between">
      <span className="font-mono text-[11px] font-bold text-zinc-300">LOOP {index + 1}</span>
      <span className={cn("inline-flex items-center gap-1 rounded border px-1.5 py-0.5 font-mono text-[9px] font-bold", st.pill)}><Circle className="h-2 w-2 fill-current" />{st.label}</span>
    </div>
    <div className="relative mx-auto h-[76px] w-[76px]">
      <Ring phase={phase} color={st.ring} state={track.state} />
      <button onClick={() => act(track.state === "playing" ? "stop" : track.state === "muted" ? "unmute" : "play")} aria-label={`Loop ${index + 1} play/stop`}
        className="absolute inset-[14px] flex items-center justify-center rounded-full bg-zinc-900 border border-zinc-700 text-zinc-200 hover:bg-zinc-800">
        {track.state === "playing" ? <Pause className="h-4 w-4" /> : <Play className="h-4 w-4 text-green-400" />}
      </button>
      <span className="absolute -bottom-3 left-1/2 -translate-x-1/2 font-mono text-[9px] text-zinc-500">{Math.round(phase * 100)}%</span>
    </div>
    <div className="mt-3 grid grid-cols-3 gap-1">
      <Button size="xs" variant={track.state === "armed" || track.state === "recording" ? "danger" : "outline"} onClick={() => act("armRecord")}><Circle className="h-3 w-3 text-red-400" />Arm</Button>
      <Button size="xs" variant="outline" onClick={() => act("play")}><Play className="h-3 w-3 text-green-400" />Play</Button>
      <Button size="xs" variant="outline" onClick={() => act("overdub")}><Repeat className="h-3 w-3 text-orange-300" />Overdub</Button>
      <Button size="xs" variant={track.state === "muted" ? "amber" : "outline"} onClick={() => act(track.state === "muted" ? "unmute" : "mute")}>{track.state === "muted" ? "Unmute" : "Mute"}</Button>
      <Button size="xs" variant="ghost" onClick={() => act("undo")}><Undo2 className="h-3 w-3" />Undo</Button>
      <Button size="xs" variant="ghost" onClick={() => act("clear")}><Eraser className="h-3 w-3" />Clear</Button>
    </div>
    <Button size="xs" variant="ghost" className="mt-1 w-full text-zinc-500" onClick={() => {
      void sendCommand({ type: "exportLoop", track: index, path: `loop-${index + 1}.wav` })
        .catch(e => showMessage(`Loop export failed: ${String(e)}`, 4000));
    }}><Download className="h-3 w-3" />Export loop</Button>
  </div>;
}
