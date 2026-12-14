import { useStudio, paramDef } from "@/store/useStudioStore";
import { RotaryKnob } from "./RotaryKnob";
import { PianoKeys } from "./PianoKeys";
import { Card, CardHeader, CardTitle, CardContent } from "@/components/ui/card";
import { Slider } from "@/components/ui/slider";
import { cn } from "@/lib/utils";
import { AudioWaveform, ExternalLink, X } from "lucide-react";
import { isSynthWindow, openSynthWindow, closeSynthWindow } from "@/lib/synthWindow";

const WAVES = ["SIN", "SAW", "SQR", "TRI"];
function WaveSelect({ paramId, label }: { paramId: string; label: string }) {
  const v = useStudio(s => s.params[paramId]); const setParam = useStudio(s => s.setParam);
  return <div className="flex flex-col gap-1">
    <div className="text-[9px] tracking-widest text-zinc-500">{label}</div>
    <div className="flex gap-1">{WAVES.map((w, i) => <button key={w} onClick={() => setParam(paramId, i)}
      className={cn("hw-btn flex-1 rounded border px-1 py-1 font-mono text-[10px]", Math.round(v) === i ? "border-amber-500 bg-amber-500/25 text-amber-200 shadow-[inset_0_2px_5px_rgba(0,0,0,.5)]" : "border-zinc-800 bg-zinc-900 text-zinc-500 hover:text-zinc-200")}>{w}</button>)}</div>
  </div>;
}
function Knob({ id, size }: { id: string; size?: number }) {
  const v = useStudio(s => s.params[id]); const setParam = useStudio(s => s.setParam); const d = paramDef(id);
  return <RotaryKnob label={d.label} value={v} min={d.min} max={d.max} def={d.def} step={d.step} unit={d.unit ?? ""} size={size} onChange={nv => setParam(id, nv)} />;
}
function EnvSliders({ ids, title }: { ids: string[]; title: string }) {
  const params = useStudio(s => s.params); const setParam = useStudio(s => s.setParam);
  return <div className="min-w-[150px]">
    <div className="mb-1.5 text-[10px] font-semibold tracking-widest text-zinc-400">{title}</div>
    <div className="space-y-1">{ids.map(id => { const d = paramDef(id); return <div key={id} className="flex items-center gap-2">
      <span className="w-14 text-[10px] text-zinc-500">{d.label}</span>
      <Slider value={params[id]} min={d.min} max={d.max} step={d.step ?? (d.max - d.min) / 100} onValueChange={v => setParam(id, v)} className="flex-1" />
      <span className="w-10 text-right font-mono text-[10px] text-zinc-400">{params[id].toFixed(2)}</span></div>; })}</div>
  </div>;
}
function Section({ title, children }: { title: string; children: React.ReactNode }) {
  return <div className="border-r border-zinc-800/80 px-3 py-2 last:border-r-0">
    <div className="mb-2 flex items-center gap-1.5 text-[10px] font-bold tracking-[0.15em] text-amber-400/90">{title}</div>
    {children}
  </div>;
}
export function SynthRack() {
  return <Card className="overflow-hidden">
    <CardHeader className="py-1.5"><CardTitle className="flex items-center gap-2"><AudioWaveform className="h-3.5 w-3.5 text-amber-400" /> Synth Rack — dual osc · filter · env · LFO · FX</CardTitle>
      <span className="font-mono text-[10px] text-zinc-600">drag knob vertical · Shift = fine · dbl-click reset</span>
      {isSynthWindow()
        ? <button type="button" onClick={() => void closeSynthWindow()} title="Close synth window (reattach in main window)" className="hw-btn inline-flex items-center gap-1 rounded border border-zinc-700 bg-zinc-800 px-2 py-0.5 text-[10px] text-zinc-200"><X className="h-3 w-3" /> Close</button>
        : <button type="button" onClick={() => void openSynthWindow()} title="Open synth in a separate floating window" className="hw-btn inline-flex items-center gap-1 rounded border border-zinc-700 bg-zinc-800 px-2 py-0.5 text-[10px] text-zinc-200"><ExternalLink className="h-3 w-3" /> Detach synth</button>}
    </CardHeader>
    <CardContent className="p-0">
      <div className="flex flex-wrap items-stretch divide-x divide-zinc-800/60">
        <Section title="OSCILLATORS">
          <div className="flex gap-3">
            <div className="space-y-2 w-[170px]"><WaveSelect paramId="osc1_wave" label="OSC 1 WAVE" /><WaveSelect paramId="osc2_wave" label="OSC 2 WAVE" /></div>
            <div className="flex gap-1"><Knob id="osc1_level" /><Knob id="osc2_level" /><Knob id="osc2_detune_cents" /><Knob id="sub_level" /><Knob id="noise_level" /></div>
          </div>
          <div className="mt-1 flex gap-1"><Knob id="master_tune" size={44} /><Knob id="glide" size={44} /></div>
        </Section>
        <Section title="FILTER">
          <div className="flex gap-1"><Knob id="filter_cutoff" size={58} /><Knob id="filter_resonance" /><Knob id="filter_drive" /></div>
          <div className="mt-1"><Knob id="filter_mix" size={44} /></div>
        </Section>
        <Section title="ENVELOPES">
          <div className="flex gap-4"><EnvSliders title="AMP" ids={["amp_attack", "amp_decay", "amp_sustain", "amp_release"]} /><EnvSliders title="MOD → FILTER" ids={["mod_attack", "mod_decay", "mod_sustain", "mod_release", "mod_env_amount"]} /></div>
        </Section>
        <Section title="LFO">
          <div className="flex gap-3">
            <div className="flex gap-1"><Knob id="lfo1_rate" /><Knob id="lfo1_amount" /></div>
            <div className="flex gap-1"><Knob id="lfo2_rate" /><Knob id="lfo2_amount" /></div>
          </div>
        </Section>
        <Section title="FX · OUTPUT">
          <div className="flex gap-1"><Knob id="chorus_mix" /><Knob id="delay_time_beats" /><Knob id="delay_feedback" /><Knob id="delay_mix" /></div>
          <div className="mt-1 flex gap-1"><Knob id="reverb_size" size={44} /><Knob id="reverb_mix" size={44} /><Knob id="synth_level" size={44} /><Knob id="synth_pan" size={44} /></div>
        </Section>
      </div>
      <div className="border-t border-zinc-800 bg-zinc-950/60 px-3 py-2"><PianoKeys /></div>
    </CardContent>
  </Card>;
}
