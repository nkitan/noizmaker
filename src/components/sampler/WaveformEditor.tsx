import * as React from "react";
import { useStudio, paramDef } from "@/store/useStudioStore";
import { Card, CardHeader, CardTitle, CardContent } from "@/components/ui/card";
import { RotaryKnob } from "@/components/synth/RotaryKnob";
import { Slider } from "@/components/ui/slider";
import { cn } from "@/lib/utils";
import { getPadPeaks } from "@/lib/tauriBridge";

const MODES = ["One-shot", "Gate", "Loop", "Reverse", "Ping-Pong"];
export function WaveformEditor() {
  const selectedPad = useStudio(s => s.selectedPad); const pads = useStudio(s => s.pads); const peaksAll = useStudio(s => s.padPeaks);
  const params = useStudio(s => s.params); const setParam = useStudio(s => s.setParam);
  const canvasRef = React.useRef<HTMLCanvasElement>(null);
  const peaks = peaksAll[selectedPad] ?? [];
  React.useEffect(() => {
    void getPadPeaks(selectedPad).then(p => {
      useStudio.setState(s => {
        const pp = [...s.padPeaks];
        pp[selectedPad] = Array.isArray(p) ? p : [];
        return { padPeaks: pp };
      });
    }).catch(() => undefined);
  }, [selectedPad]);
  React.useEffect(() => {
    const cv = canvasRef.current; if (!cv) return; const ctx = cv.getContext("2d"); if (!ctx) return;
    const w = cv.width, h = cv.height; ctx.clearRect(0, 0, w, h);
    ctx.fillStyle = "#0c0c0e"; ctx.fillRect(0, 0, w, h);
    const start = params.sample_start || 0, end = params.sample_end ?? 1;
    ctx.fillStyle = "rgba(244,63,94,.35)"; ctx.fillRect(0, 0, start * w, h); ctx.fillRect(end * w, 0, w, h);
    const mid = h / 2; const pw = w / Math.max(1, peaks.length);
    peaks.forEach((pk, i) => { const [mn, mx] = pk; const x = i * pw; const inSel = i / peaks.length >= start && i / peaks.length <= end;
      ctx.fillStyle = inSel ? "#f59e0b" : "#52525b";
      const y1 = mid - mx * (mid - 4), y2 = mid - mn * (mid - 4); ctx.fillRect(x, Math.min(y1, y2), Math.max(1, pw - .5), Math.max(1, Math.abs(y2 - y1))); });
    ctx.strokeStyle = "#ff9f1a"; ctx.lineWidth = 2; ctx.beginPath(); ctx.moveTo(start * w, 0); ctx.lineTo(start * w, h); ctx.moveTo(end * w, 0); ctx.lineTo(end * w, h); ctx.stroke();
    const mode = Math.round(params.sample_mode || 0);
    if (mode >= 1) {
      const ls = (params.sample_loop_start ?? 0) * w, le = (params.sample_loop_end ?? 1) * w;
      ctx.strokeStyle = "#22d3ee"; ctx.lineWidth = 1.5; ctx.setLineDash([5, 4]);
      ctx.beginPath(); ctx.moveTo(ls, 0); ctx.lineTo(ls, h); ctx.moveTo(le, 0); ctx.lineTo(le, h); ctx.stroke();
      ctx.setLineDash([]);
      ctx.fillStyle = "rgba(34,211,238,.08)"; ctx.fillRect(ls, 0, Math.max(0, le - ls), h);
    }
  }, [peaks, params.sample_start, params.sample_end, params.sample_loop_start, params.sample_loop_end, params.sample_mode]);
  const mode = Math.round(params.sample_mode || 0);
  const k = (id: string, size = 46) => { const d = paramDef(id); return <RotaryKnob key={id} label={d.label} value={params[id]} min={d.min} max={d.max} def={d.def} step={d.step} unit={d.unit ?? ""} size={size} onChange={v => setParam(id, v)} />; };
  return <Card>
    <CardHeader className="py-1.5 flex-wrap gap-2"><CardTitle>Sampler Voice — Pad {selectedPad + 1} · {pads[selectedPad]?.name}</CardTitle>
      <div className="flex flex-wrap gap-1">{MODES.map((m, i) => <button key={m} onClick={() => setParam("sample_mode", i)} className={cn("rounded border px-2 py-0.5 font-mono text-[10px]", mode === i ? "border-amber-500 bg-amber-500/20 text-amber-200" : "border-zinc-800 bg-zinc-900 text-zinc-500 hover:text-zinc-200")}>{m}</button>)}</div></CardHeader>
    <CardContent className="space-y-2 p-2">
      <div className="relative"><canvas ref={canvasRef} width={900} height={92} className="h-[92px] w-full rounded border border-zinc-800" />
        <div className="pointer-events-none absolute inset-x-0 -bottom-0 flex justify-between px-1 font-mono text-[9px] text-zinc-600"><span>0%</span><span>trim: {(params.sample_start * 100).toFixed(0)}% → {(params.sample_end * 100).toFixed(0)}% · loop: {(params.sample_loop_start * 100).toFixed(0)}% → {(params.sample_loop_end * 100).toFixed(0)}%</span><span>100%</span></div></div>
      <div className="flex flex-wrap items-end gap-x-4 gap-y-1 pt-2">
        <div className="flex items-center gap-2"><span className="w-10 text-[10px] text-zinc-500">Start</span><Slider value={params.sample_start} min={0} max={.95} step={.005} onValueChange={v => setParam("sample_start", Math.min(v, params.sample_end - .01))} className="w-28" /></div>
        <div className="flex items-center gap-2"><span className="w-10 text-[10px] text-zinc-500">End</span><Slider value={params.sample_end} min={.05} max={1} step={.005} onValueChange={v => setParam("sample_end", Math.max(v, params.sample_start + .01))} className="w-28" /></div>
        <div className="flex items-center gap-2"><span className="w-12 text-[10px] text-zinc-500">Loop In</span><Slider value={params.sample_loop_start} min={0} max={.98} step={.005} onValueChange={v => setParam("sample_loop_start", Math.min(v, params.sample_loop_end - .01))} className="w-28" /></div>
        <div className="flex items-center gap-2"><span className="w-12 text-[10px] text-zinc-500">Loop Out</span><Slider value={params.sample_loop_end} min={.02} max={1} step={.005} onValueChange={v => setParam("sample_loop_end", Math.max(v, params.sample_loop_start + .01))} className="w-28" /></div>
        {!pads[selectedPad]?.loaded && <span className="text-[11px] text-zinc-600">No sample loaded — load a WAV on the pad (synth fallback plays in demo).</span>}
      </div>
      <div className="flex flex-wrap items-end gap-x-2">
        <div className="flex gap-1">{k("sample_pitch")}{k("sample_fine_cents")}{k("sample_attack")}{k("sample_decay")}{k("sample_sustain")}{k("sample_release")}</div>
        <div className="flex gap-1">{k("sample_filter_cutoff")}{k("sample_filter_reso")}{k("sample_crossfade")}{k("sample_vel_sens")}{k("sample_choke_group")}{k("sample_gain")}{k("sample_pan")}</div>
      </div>
    </CardContent>
  </Card>;
}
