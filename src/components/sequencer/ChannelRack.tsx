import * as React from "react";
import { useStudio } from "@/store/useStudioStore";
import { Card, CardHeader, CardTitle, CardContent } from "@/components/ui/card";
import { Button } from "@/components/ui/button";
import { Slider } from "@/components/ui/slider";
import { Badge } from "@/components/ui/badge";
import { StepButton } from "./StepButton";
import { VelocityLane } from "./VelocityLane";
import { noteName } from "@/lib/utils";
import { Trash2, Grid3x3 } from "lucide-react";
import { cn } from "@/lib/utils";

const SOURCES = ["synth", ...Array.from({ length: 16 }, (_, i) => `pad:${i}`)];
const LEN_OPTIONS = [16, 32, 64];

export function ChannelRack() {
  const pattern = useStudio(s => s.patterns[s.activePattern]); const activePattern = useStudio(s => s.activePattern);
  const seqLength = useStudio(s => s.seqLength); const currentStep = useStudio(s => s.telemetry.currentStep);
  const selectedChannel = useStudio(s => s.selectedChannel); const selectedStep = useStudio(s => s.selectedStep);
  const setStep = useStudio(s => s.setStep); const setSeqLength = useStudio(s => s.setSeqLength);
  const selectPattern = useStudio(s => s.selectPattern); const selectChannel = useStudio(s => s.selectChannel);
  const setChannelSource = useStudio(s => s.setChannelSource); const clearPattern = useStudio(s => s.clearPattern);
  const channelMuted = useStudio(s => s.channelMuted); const channelSolo = useStudio(s => s.channelSolo);
  const setChannelMute = useStudio(s => s.setChannelMute); const setChannelSolo = useStudio(s => s.setChannelSolo);
  const recording = useStudio(s => s.recording);
  const paint = React.useRef<{ on: boolean } | null>(null);
  const selStepData = selectedStep ? pattern[selectedStep.channel].steps[selectedStep.step] : null;

  const paintStart = (c: number, s: number) => { const cur = pattern[c].steps[s]; const on = !cur.active; paint.current = { on }; setStep(c, s, { active: on }); };
  const paintEnter = (c: number, s: number) => { if (!paint.current) return; setStep(c, s, { active: paint.current.on }); };
  const paintEnd = () => { paint.current = null; };

  return <Card onPointerUp={paintEnd}>
    <CardHeader className="py-1.5 flex-wrap gap-2">
      <CardTitle className="flex items-center gap-2"><Grid3x3 className="h-3.5 w-3.5 text-amber-400" /> Channel Rack — Step Sequencer</CardTitle>
      <div className="flex flex-wrap items-center gap-2">
        <div className="flex items-center gap-1"><span className="text-[10px] text-zinc-500">PATTERN</span>
          {Array.from({ length: 8 }, (_, i) => <button key={i} onClick={() => selectPattern(i)} className={cn("h-6 w-6 rounded border font-mono text-[11px]", i === activePattern ? "border-amber-500 bg-amber-500 text-zinc-950 font-bold" : "border-zinc-800 bg-zinc-900 text-zinc-400 hover:text-white")}>{i + 1}</button>)}</div>
        <div className="flex items-center gap-1"><span className="text-[10px] text-zinc-500">LENGTH</span>
          {LEN_OPTIONS.map(n => <button key={n} onClick={() => setSeqLength(n)} className={cn("rounded border px-2 py-0.5 font-mono text-[11px]", seqLength === n ? "border-amber-500 bg-amber-500/20 text-amber-200" : "border-zinc-800 bg-zinc-900 text-zinc-400 hover:text-white")}>{n}</button>)}</div>
        <Button size="xs" variant="outline" onClick={clearPattern}><Trash2 className="h-3 w-3" /> Clear pattern</Button>
        {recording && <Badge variant="red">● LIVE REC — play keys or pads</Badge>}
        <span className="hidden xl:inline font-mono text-[10px] text-zinc-600">click = toggle · drag = paint · click step = inspect · M/S mute/solo</span>
      </div>
    </CardHeader>
    <CardContent className="p-2">
      <div className="space-y-1.5" onPointerUp={paintEnd} onPointerLeave={paintEnd}>
        {pattern.map((ch, ci) => <div key={ci} className={cn("rounded border px-1.5 py-1", ci === selectedChannel ? "border-amber-500/50 bg-amber-500/[0.04]" : "border-zinc-800/80 bg-zinc-950/40")}>
          <div className="flex items-center gap-2">
            <button onClick={() => selectChannel(ci)} className="w-[104px] shrink-0 text-left">
              <div className="truncate text-[11px] font-semibold text-zinc-200">{ch.name}</div>
              <div className="font-mono text-[9px] text-zinc-600">CH {ci + 1}{ci === selectedChannel ? " · SEL" : ""}</div>
            </button>
            <select value={ch.source} onChange={e => setChannelSource(ci, e.target.value)} aria-label={`${ch.name} source`}
              className="w-[86px] shrink-0 rounded border border-zinc-800 bg-zinc-900 px-1 py-1 font-mono text-[10px] text-zinc-300">
              {SOURCES.map(s => <option key={s} value={s}>{s === "synth" ? "Synth" : `Pad ${Number(s.slice(4)) + 1}`}</option>)}
            </select>
            <button title="Mute channel" aria-pressed={Boolean(channelMuted[ci])} onClick={() => setChannelMute(ci, !channelMuted[ci])}
              className={cn("h-6 w-6 shrink-0 rounded border font-mono text-[10px] font-bold", channelMuted[ci] ? "border-red-500 bg-red-500/25 text-red-300" : "border-zinc-800 bg-zinc-900 text-zinc-500 hover:text-zinc-200")}>M</button>
            <button title="Solo channel" aria-pressed={Boolean(channelSolo[ci])} onClick={() => setChannelSolo(ci, !channelSolo[ci])}
              className={cn("h-6 w-6 shrink-0 rounded border font-mono text-[10px] font-bold", channelSolo[ci] ? "border-cyan-400 bg-cyan-500/25 text-cyan-200" : "border-zinc-800 bg-zinc-900 text-zinc-500 hover:text-zinc-200")}>S</button>
            <div className="flex flex-1 gap-[2px] group-of-4">
              {Array.from({ length: seqLength }, (_, si) => { const st = ch.steps[si];
                return <span key={si} className={cn("flex flex-1 gap-[2px]", si % 4 === 3 && si < seqLength - 1 && "mr-1")}>
                  <StepButton label={`${ch.name} step ${si + 1}`} step={si} active={st.active} velocity={st.velocity}
                    accent={st.accent} ratchet={st.ratchet} gate={st.gate} microShift={st.micro_shift}
                    isPlayhead={currentStep === si} isSelected={selectedStep?.channel === ci && selectedStep?.step === si}
                    onPaintStart={() => { selectChannel(ci); paintStart(ci, si); }}
                    onToggle={() => { useStudio.getState().setStep(ci, si, {}); }}
                    onEnterPaint={() => paintEnter(ci, si)} onPaintEnd={paintEnd} />
                </span>; })}
            </div>
            <span className="w-8 shrink-0 text-right font-mono text-[9px] text-zinc-600">{ch.steps.slice(0, seqLength).filter(s => s.active).length}/{seqLength}</span>
          </div>
          {ci === selectedChannel && <VelocityLane channel={ci} />}
        </div>)}
      </div>

      <div className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-2 rounded border border-zinc-800 bg-zinc-950/60 px-3 py-2">
        <span className="text-[11px] font-semibold tracking-wide text-zinc-300">STEP INSPECTOR</span>
        {selStepData && selectedStep ? <>
          <Badge variant="amber">CH {selectedStep.channel + 1} · STEP {selectedStep.step + 1}</Badge>
          <label className="flex items-center gap-2 text-[11px] text-zinc-400">Velocity
            <Slider value={selStepData.velocity} min={1} max={127} step={1} onValueChange={v => setStep(selectedStep.channel, selectedStep.step, { velocity: Math.round(v) })} className="w-28" />
            <span className="w-7 font-mono text-zinc-200">{selStepData.velocity}</span></label>
          <label className="flex items-center gap-2 text-[11px] text-zinc-400">Note
            <button className="rounded border border-zinc-700 bg-zinc-900 px-1.5 py-0.5" onClick={() => setStep(selectedStep.channel, selectedStep.step, { note: Math.max(0, selStepData.note - 1) })}>−</button>
            <span className="w-14 text-center font-mono text-zinc-100">{selStepData.note} {noteName(selStepData.note)}</span>
            <button className="rounded border border-zinc-700 bg-zinc-900 px-1.5 py-0.5" onClick={() => setStep(selectedStep.channel, selectedStep.step, { note: Math.min(127, selStepData.note + 1) })}>+</button>
            <button className="rounded border border-zinc-700 bg-zinc-900 px-1.5 py-0.5 text-[10px]" onClick={() => setStep(selectedStep.channel, selectedStep.step, { note: Math.max(0, selStepData.note - 12) })}>−12</button>
            <button className="rounded border border-zinc-700 bg-zinc-900 px-1.5 py-0.5 text-[10px]" onClick={() => setStep(selectedStep.channel, selectedStep.step, { note: Math.min(127, selStepData.note + 12) })}>+12</button>
          </label>
          <label className="flex items-center gap-2 text-[11px] text-zinc-400">Probability
            <Slider value={selStepData.probability ?? 1} min={0} max={1} step={.05} onValueChange={v => setStep(selectedStep.channel, selectedStep.step, { probability: v })} className="w-24" />
            <span className="w-9 font-mono text-zinc-200">{Math.round((selStepData.probability ?? 1) * 100)}%</span></label>
          <label className="flex items-center gap-1 text-[11px] text-zinc-400">Ratchet
            {[1, 2, 3, 4].map(r => <button key={r} onClick={() => setStep(selectedStep.channel, selectedStep.step, { ratchet: r })}
              className={cn("h-5 w-5 rounded border font-mono text-[10px]", (selStepData.ratchet ?? 1) === r ? "border-amber-500 bg-amber-500/25 text-amber-200" : "border-zinc-700 bg-zinc-900 text-zinc-400")}>{r}</button>)}</label>
          <label className="flex items-center gap-2 text-[11px] text-zinc-400">Gate
            <Slider value={selStepData.gate ?? 1} min={.1} max={2} step={.05} onValueChange={v => setStep(selectedStep.channel, selectedStep.step, { gate: v })} className="w-20" />
            <span className="w-8 font-mono text-zinc-200">{(selStepData.gate ?? 1).toFixed(2)}</span></label>
          <label className="flex items-center gap-2 text-[11px] text-zinc-400">Micro
            <Slider value={selStepData.micro_shift ?? 0} min={-24} max={24} step={1} onValueChange={v => setStep(selectedStep.channel, selectedStep.step, { micro_shift: Math.round(v) })} className="w-20" />
            <span className="w-8 font-mono text-zinc-200">{selStepData.micro_shift ?? 0}</span></label>
          <label className="flex items-center gap-1.5 text-[11px] text-zinc-400">
            <input type="checkbox" checked={Boolean(selStepData.accent)} onChange={e => setStep(selectedStep.channel, selectedStep.step, { accent: e.target.checked })} className="accent-amber-500" /> Accent</label>
          <Button size="xs" variant={selStepData.active ? "amber" : "outline"} onClick={() => setStep(selectedStep.channel, selectedStep.step, { active: !selStepData.active })}>{selStepData.active ? "On" : "Off"}</Button>
        </> : <span className="text-[11px] text-zinc-600">Click a step to edit velocity, note and probability.</span>}
      </div>
    </CardContent>
  </Card>;
}
