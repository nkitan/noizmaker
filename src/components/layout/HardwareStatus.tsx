import { useStudio } from "@/store/useStudioStore";
import { Card, CardHeader, CardTitle, CardContent } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import { Separator } from "@/components/ui/card";
import { Cable, MonitorSpeaker } from "lucide-react";
import { cn } from "@/lib/utils";

export function HardwareStatus() {
  const hw = useStudio(s => s.hardware); const t = useStudio(s => s.telemetry); const audio = useStudio(s => s.audioSettings);
  return <Card>
    <CardHeader className="py-1.5"><CardTitle className="flex items-center gap-1.5"><Cable className="h-3.5 w-3.5 text-amber-400" /> Hardware</CardTitle></CardHeader>
    <CardContent className="space-y-2 p-3">
      <div className="flex items-center gap-2">
        <span className={cn("h-2.5 w-2.5 rounded-full", hw.connected ? "bg-green-400 shadow-[0_0_8px_#22c55e]" : hw.demo ? "bg-amber-400" : "bg-zinc-600")} />
        <div className="flex-1 leading-tight">
          <div className="text-xs font-semibold">{hw.name}</div>
          <div className="text-[10px] text-zinc-500">{hw.mode}</div>
        </div>
        <Badge variant={hw.connected ? "green" : hw.demo ? "amber" : "zinc"}>{hw.connected ? "CONNECTED" : hw.demo ? "DEMO" : "OFFLINE"}</Badge>
      </div>
      {hw.demo && <p className="rounded border border-amber-500/30 bg-amber-500/10 px-2 py-1.5 text-[11px] leading-snug text-amber-200/90">Demo mode — connect Launchkey MK4 in the desktop app. Browser preview uses the built-in demo engine.</p>}
      <div className="flex flex-wrap gap-1">
        <Badge variant="outline">DAW mode</Badge>
        <Badge variant={hw.connected ? "green" : "zinc"}>{hw.connected ? "MIDI live" : "MIDI via desktop"}</Badge>
        <Badge variant="outline">{audio.sampleRate / 1000} kHz · {audio.bufferSize} spl</Badge>
      </div>
      <Separator />
      <div className="grid grid-cols-3 gap-1 text-center font-mono">
        <div className="rounded bg-zinc-950/70 border border-zinc-800 py-1"><div className="text-[9px] text-zinc-500">CPU</div><div className={cn("text-xs font-bold", t.cpu > .7 ? "text-red-400" : "text-zinc-100")}>{(t.cpu * 100).toFixed(0)}%</div></div>
        <div className="rounded bg-zinc-950/70 border border-zinc-800 py-1"><div className="text-[9px] text-zinc-500">VOICES</div><div className="text-xs font-bold text-zinc-100">{t.voices}</div></div>
        <div className="rounded bg-zinc-950/70 border border-zinc-800 py-1"><div className="text-[9px] text-zinc-500">PEAK</div><div className={cn("text-xs font-bold", t.peakL > .9 ? "text-red-400" : "text-zinc-100")}>{Math.round(Math.max(t.peakL, t.peakR) * 100)}%</div></div>
      </div>
      <div className="flex items-center gap-1.5 text-[10px] text-zinc-500"><MonitorSpeaker className="h-3 w-3" /> {audio.deviceName || audio.deviceId}</div>
    </CardContent>
  </Card>;
}
