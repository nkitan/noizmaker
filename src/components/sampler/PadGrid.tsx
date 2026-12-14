import * as React from "react";
import { useStudio } from "@/store/useStudioStore";
import { Card, CardHeader, CardTitle, CardContent } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Upload, Trash2, Repeat } from "lucide-react";
import { cn } from "@/lib/utils";
import { getPadPeaks } from "@/lib/tauriBridge";

export function PadGrid({ compact = false }: { compact?: boolean }) {
  const pads = useStudio(s => s.pads); const selectedPad = useStudio(s => s.selectedPad);
  const triggerPad = useStudio(s => s.triggerPad); const releasePad = useStudio(s => s.releasePad);
  const selectPad = useStudio(s => s.selectPad); const loadPadFile = useStudio(s => s.loadPadFile);
  const clearPad = useStudio(s => s.clearPad); const armResample = useStudio(s => s.armResample);
  const resamplingPad = useStudio(s => s.telemetry.resamplingPad);
  const padActiveMask = useStudio(s => s.telemetry.padActiveMask ?? 0);
  const fileRef = React.useRef<HTMLInputElement>(null); const loadFor = React.useRef<number>(0);
  const [hot, setHot] = React.useState<number | null>(null);

  const onDown = (i: number, e: React.PointerEvent) => {
    selectPad(i);
    if (e.shiftKey || e.button === 2) { armResample(i, 1); return; }
    setHot(i); triggerPad(i, 110);
  };
  const onUp = (i: number) => { setHot(null); releasePad(i); };
  return <Card>
    <CardHeader className="py-1.5"><CardTitle>Sampler Pads — 16</CardTitle>
      <div className="flex items-center gap-2">
        <span className="hidden md:inline font-mono text-[10px] text-zinc-600">click = trigger · Shift / right-click = resample arm · keys 1–8</span>
        <Button size="xs" variant="outline" onClick={() => { loadFor.current = selectedPad; fileRef.current?.click(); }}><Upload className="h-3 w-3" /> Load WAV → Pad {selectedPad + 1}</Button>
        <input ref={fileRef} type="file" accept="audio/*,.wav" className="hidden" onChange={async e => { const f = e.target.files?.[0]; if (f) { await loadPadFile(loadFor.current, f); void getPadPeaks(loadFor.current).catch(() => undefined); } e.target.value = ""; }} />
      </div></CardHeader>
    <CardContent className="p-2">
      <div className="grid grid-cols-8 gap-1.5">
        {pads.map((p, i) => {
          const isHot = hot === i || ((padActiveMask >> i) & 1) === 1; const isSel = selectedPad === i; const isRes = resamplingPad === i;
          return <div key={i} className={cn("group relative rounded-md border p-1.5 text-left transition-colors", isSel ? "border-amber-400 ring-1 ring-amber-400/60" : "border-zinc-800", isRes ? "border-red-400" : "")}
            style={{ background: `linear-gradient(160deg, ${p.loaded ? p.color + "33" : "#1c1c1f"}, #141416 70%)` }}>
            <button className={cn("hw-pad flex w-full flex-col items-center justify-center rounded-lg border border-black/70", compact ? "h-12" : "h-[62px]", isHot && "pad-active")}
              style={{ background: p.loaded ? `linear-gradient(160deg, ${p.color}, ${p.color}99)` : "#26262a", color: p.loaded ? "#111" : "#a1a1aa" }}
              onPointerDown={e => { e.preventDefault(); onDown(i, e); }} onPointerUp={() => onUp(i)} onPointerLeave={() => onUp(i)}
              onContextMenu={e => { e.preventDefault(); armResample(i, 1); }} aria-label={`Pad ${i + 1} ${p.name}`}>
              <span className="font-mono text-[9px] font-bold opacity-70">{i + 1}</span>
              <span className="max-w-full truncate px-1 text-[10px] font-semibold">{isRes ? "● REC" : p.name}</span>
              {isRes && <span className="animate-pulseRed text-[9px] font-bold text-red-700">RESAMPLING</span>}
            </button>
            <div className="mt-1 flex items-center justify-between gap-0.5">
              <span className={cn("h-1.5 w-1.5 rounded-full", p.loaded ? "bg-green-500" : "bg-zinc-700")} />
              <button title="Load sample" className="rounded p-0.5 text-zinc-500 hover:bg-zinc-800 hover:text-zinc-200" onClick={() => { loadFor.current = i; selectPad(i); fileRef.current?.click(); }}><Upload className="h-3 w-3" /></button>
              <button title="Resample synth → pad (1 bar)" className="rounded p-0.5 text-zinc-500 hover:bg-zinc-800 hover:text-amber-300" onClick={() => armResample(i, 1)}><Repeat className="h-3 w-3" /></button>
              <button title="Clear pad" className="rounded p-0.5 text-zinc-500 hover:bg-zinc-800 hover:text-red-300" onClick={() => clearPad(i)}><Trash2 className="h-3 w-3" /></button>
            </div>
          </div>;
        })}
      </div>
    </CardContent>
  </Card>;
}
