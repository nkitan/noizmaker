import { useStudio, paramDef } from "@/store/useStudioStore";
import { RotaryKnob } from "./RotaryKnob";
import { PianoKeys } from "./PianoKeys";
import { Card, CardHeader, CardTitle, CardContent } from "@/components/ui/card";
import { Slider } from "@/components/ui/slider";
import { cn } from "@/lib/utils";
import { AudioWaveform, ExternalLink, X } from "lucide-react";
import { isSynthWindow, openSynthWindow, closeSynthWindow } from "@/lib/synthWindow";

const WAVES = ["SIN", "SAW", "SQR", "TRI", "WT"];
const FILTER_TYPES = ["LP2", "LP4", "HP", "BP", "NOTCH"];

export type SynthModel = {
  id: number; label: string; inspired: string; blurb: string; preset: Record<string, number>;
};

/** Unified modeled synth engines. Each model has its own DSP character in
 * the Rust engine; presets set a musically useful starting point. */
export const SYNTH_MODELS: SynthModel[] = [
  { id: 0, label: "Analog Lab", inspired: "Arturia Analog Lab", blurb: "Classic 2-osc analog poly with warm low-pass and chorus.",
    preset: { osc1_wave: 1, osc2_wave: 2, osc1_level: .8, osc2_level: .4, osc2_detune_cents: 5, sub_level: .3, filter_cutoff: .66, filter_resonance: .22, filter_drive: .18, chorus_mix: .2, unison_voices: 1, unison_detune: .1, unison_width: .5, osc1_shape: .45, fm_amount: 0, mod_env_amount: .35, amp_attack: .01, amp_decay: .3, amp_sustain: .7, amp_release: .35 } },
  { id: 1, label: "Massive", inspired: "Native Instruments Massive", blurb: "Wavetable oscillator with deep unison spread and bright drive.",
    preset: { osc1_wave: 4, osc2_wave: 4, osc1_level: .85, osc2_level: .45, osc2_detune_cents: 6, sub_level: .25, filter_cutoff: .74, filter_resonance: .2, filter_drive: .28, unison_voices: 3, unison_detune: .35, unison_width: .75, osc1_shape: .7, fm_amount: 0, mod_env_amount: .45, amp_attack: .01, amp_decay: .25, amp_sustain: .7, amp_release: .3 } },
  { id: 2, label: "Sylenth1", inspired: "LennarDigital Sylenth1", blurb: "Trance supersaw: 5+ detuned saw voices, wide stereo and fast filter.",
    preset: { osc1_wave: 1, osc2_wave: 1, osc1_level: .9, osc2_level: .6, osc2_detune_cents: 12, sub_level: .2, filter_cutoff: .78, filter_resonance: .18, filter_drive: .12, unison_voices: 5, unison_detune: .45, unison_width: .9, osc1_shape: .5, fm_amount: 0, mod_env_amount: .5, amp_attack: .005, amp_decay: .3, amp_sustain: .8, amp_release: .28 } },
  { id: 3, label: "Vital", inspired: "Vital Audio Vital", blurb: "Spectral wavetable morphing with rich stereo modulation.",
    preset: { osc1_wave: 4, osc2_wave: 4, osc1_level: .85, osc2_level: .45, osc2_detune_cents: 9, sub_level: .2, filter_cutoff: .72, filter_resonance: .3, filter_drive: .15, unison_voices: 3, unison_detune: .25, unison_width: .8, osc1_shape: .82, fm_amount: .08, fm_ratio: 2, lfo1_rate: 3, lfo1_amount: .15, lfo2_rate: 6, lfo2_amount: .1, chorus_mix: .15, mod_env_amount: .4 } },
  { id: 4, label: "Serum", inspired: "Xfer Records Serum", blurb: "FM/PM hybrid with razor-sharp harmonics and wavetable edge.",
    preset: { osc1_wave: 0, osc2_wave: 1, osc1_level: .85, osc2_level: .35, osc2_detune_cents: 7, sub_level: .2, filter_cutoff: .8, filter_resonance: .25, filter_drive: .2, unison_voices: 2, unison_detune: .2, unison_width: .7, osc1_shape: .6, fm_amount: .55, fm_ratio: 2, mod_env_amount: .5, amp_attack: .005, amp_decay: .2, amp_sustain: .65, amp_release: .25 } },
  { id: 5, label: "Pigments", inspired: "Arturia Pigments", blurb: "Additive/granular-inspired harmonic stack with evolving modulation.",
    preset: { osc1_wave: 3, osc2_wave: 3, osc1_level: .8, osc2_level: .45, osc2_detune_cents: 11, sub_level: .25, filter_cutoff: .7, filter_resonance: .22, filter_drive: .18, unison_voices: 2, unison_detune: .22, unison_width: .85, osc1_shape: .8, fm_amount: .05, fm_ratio: .5, lfo1_rate: 1.6, lfo1_amount: .25, lfo2_rate: 5.5, lfo2_amount: .18, mod_env_amount: .35, chorus_mix: .2 } },
  { id: 6, label: "Phase Plant", inspired: "Kilohearts Phase Plant", blurb: "Phase-distortion oscillator with modular-style FM routing.",
    preset: { osc1_wave: 1, osc2_wave: 2, osc1_level: .85, osc2_level: .4, osc2_detune_cents: 8, sub_level: .2, filter_cutoff: .68, filter_resonance: .28, filter_drive: .22, unison_voices: 2, unison_detune: .28, unison_width: .7, osc1_shape: .7, fm_amount: .3, fm_ratio: 3, mod_env_amount: .55, amp_attack: .008, amp_decay: .22, amp_sustain: .7, amp_release: .3 } },
  { id: 7, label: "OB-Xd", inspired: "discoDSP OB-Xd", blurb: "Vintage poly with drifty oscillators, punchy filter and chorus.",
    preset: { osc1_wave: 1, osc2_wave: 1, osc1_level: .85, osc2_level: .55, osc2_detune_cents: 4, sub_level: .2, filter_cutoff: .6, filter_resonance: .25, filter_drive: .25, unison_voices: 1, unison_detune: .12, unison_width: .5, osc1_shape: .4, fm_amount: 0, chorus_mix: .28, mod_env_amount: .4, amp_attack: .015, amp_decay: .4, amp_sustain: .72, amp_release: .4 } },
  { id: 8, label: "Diva", inspired: "u-he Diva", blurb: "Analog drift, thick sub and silky filter at classic synth settings.",
    preset: { osc1_wave: 1, osc2_wave: 1, osc1_level: .85, osc2_level: .45, osc2_detune_cents: 7, sub_level: .38, filter_cutoff: .62, filter_resonance: .35, filter_drive: .16, unison_voices: 1, unison_detune: .1, unison_width: .55, osc1_shape: .48, fm_amount: 0, chorus_mix: .22, lfo1_rate: 1.2, lfo1_amount: .08, mod_env_amount: .38, amp_attack: .02, amp_decay: .45, amp_sustain: .75, amp_release: .45 } },
  { id: 9, label: "Reaktor 6", inspired: "Native Instruments Reaktor 6", blurb: "Modular hybrid: FM + phase distortion + stacked unison voices.",
    preset: { osc1_wave: 4, osc2_wave: 2, osc1_level: .85, osc2_level: .45, osc2_detune_cents: 9, sub_level: .22, filter_cutoff: .74, filter_resonance: .24, filter_drive: .24, unison_voices: 3, unison_detune: .3, unison_width: .8, osc1_shape: .6, fm_amount: .25, fm_ratio: 1.5, mod_env_amount: .5, amp_attack: .008, amp_decay: .25, amp_sustain: .7, amp_release: .3 } },
];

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
  const currentModel = Math.round(useStudio(s => s.params.synth_engine ?? 0));
  const modelDef = SYNTH_MODELS.find(m => m.id === currentModel) ?? SYNTH_MODELS[0];
  const applyModel = (m: SynthModel) => {
    const st = useStudio.getState();
    st.setParam("synth_engine", m.id);
    for (const [id, v] of Object.entries(m.preset)) {
      const d = paramDef(id);
      if (d) st.setParam(id, v);
    }
  };
  const filterType = Math.round(useStudio(s => s.params.filter_type ?? 0));
  const setParam = useStudio(s => s.setParam);
  return <Card className="overflow-hidden">
    <CardHeader className="py-1.5 flex-wrap gap-2"><CardTitle className="flex items-center gap-2"><AudioWaveform className="h-3.5 w-3.5 text-amber-400" /> Synth Platform — {SYNTH_MODELS.length} models · unison · wavetable · FM · PD · FX</CardTitle>
      <span className="font-mono text-[10px] text-zinc-600">drag knob vertical · Shift = fine · dbl-click reset</span>
      {isSynthWindow()
        ? <button type="button" onClick={() => void closeSynthWindow()} title="Close synth window (reattach in main window)" className="hw-btn inline-flex items-center gap-1 rounded border border-zinc-700 bg-zinc-800 px-2 py-0.5 text-[10px] text-zinc-200"><X className="h-3 w-3" /> Close</button>
        : <button type="button" onClick={() => void openSynthWindow()} title="Open synth in a separate floating window" className="hw-btn inline-flex items-center gap-1 rounded border border-zinc-700 bg-zinc-800 px-2 py-0.5 text-[10px] text-zinc-200"><ExternalLink className="h-3 w-3" /> Detach synth</button>}
    </CardHeader>
    <div className="flex flex-wrap items-center gap-2 border-b border-zinc-800 bg-zinc-950/60 px-3 py-2">
      <label className="flex items-center gap-2 text-[10px] font-bold tracking-[0.15em] text-amber-400/90">ENGINE MODEL
        <select aria-label="Synth engine model" value={currentModel} onChange={e => {
          const m = SYNTH_MODELS.find(x => x.id === Number(e.target.value));
          if (m) applyModel(m);
        }} className="rounded border border-zinc-700 bg-zinc-900 px-2 py-1 font-mono text-[11px] font-normal tracking-normal text-zinc-100">
          {SYNTH_MODELS.map(m => <option key={m.id} value={m.id}>{m.label} — {m.inspired}</option>)}
        </select>
      </label>
      <div className="flex flex-wrap gap-1">
        {SYNTH_MODELS.map(m => <button key={m.id} title={`${m.label} (inspired by ${m.inspired}): ${m.blurb}`}
          onClick={() => applyModel(m)}
          className={cn("rounded border px-1.5 py-0.5 font-mono text-[9px]", currentModel === m.id ? "border-amber-500 bg-amber-500/20 text-amber-200" : "border-zinc-800 bg-zinc-900 text-zinc-500 hover:text-zinc-200")}>{m.label}</button>)}
      </div>
      <span className="min-w-[180px] flex-1 text-[10px] text-zinc-500">{modelDef.blurb} <span className="text-zinc-600">· inspired by {modelDef.inspired}</span></span>
    </div>
    <CardContent className="p-0">
      <div className="flex flex-wrap items-stretch divide-x divide-zinc-800/60">
        <Section title="OSCILLATORS · UNISON">
          <div className="flex gap-3">
            <div className="space-y-2 w-[170px]"><WaveSelect paramId="osc1_wave" label="OSC 1 WAVE" /><WaveSelect paramId="osc2_wave" label="OSC 2 WAVE" /></div>
            <div className="flex flex-wrap gap-1 max-w-[360px]">
              <Knob id="osc1_level" /><Knob id="osc2_level" /><Knob id="osc2_detune_cents" /><Knob id="sub_level" /><Knob id="noise_level" />
              <Knob id="unison_voices" /><Knob id="unison_detune" /><Knob id="unison_width" /><Knob id="osc1_pulse_width" /><Knob id="osc1_shape" />
            </div>
          </div>
          <div className="mt-1 flex flex-wrap gap-1"><Knob id="master_tune" size={44} /><Knob id="glide" size={44} /><Knob id="fm_amount" size={44} /><Knob id="fm_ratio" size={44} /><Knob id="vel_sens" size={44} /></div>
        </Section>
        <Section title="FILTER">
          <div className="mb-1 flex gap-1">{FILTER_TYPES.map((t, i) => <button key={t} onClick={() => setParam("filter_type", i)}
            className={cn("hw-btn rounded border px-1.5 py-0.5 font-mono text-[9px]", filterType === i ? "border-amber-500 bg-amber-500/25 text-amber-200" : "border-zinc-800 bg-zinc-900 text-zinc-500 hover:text-zinc-200")}>{t}</button>)}</div>
          <div className="flex gap-1"><Knob id="filter_cutoff" size={58} /><Knob id="filter_resonance" /><Knob id="filter_drive" /></div>
          <div className="mt-1"><Knob id="filter_mix" size={44} /></div>
        </Section>
        <Section title="ENVELOPES">
          <div className="flex gap-4"><EnvSliders title="AMP" ids={["amp_attack", "amp_decay", "amp_sustain", "amp_release"]} /><EnvSliders title="MOD → FILTER" ids={["mod_attack", "mod_decay", "mod_sustain", "mod_release", "mod_env_amount"]} /></div>
        </Section>
        <Section title="LFO">
          <div className="flex flex-wrap gap-2">
            <div className="flex gap-1"><Knob id="lfo1_rate" size={44} /><Knob id="lfo1_amount" size={44} /><Knob id="lfo1_pitch" size={44} /></div>
            <div className="flex gap-1"><Knob id="lfo2_rate" size={44} /><Knob id="lfo2_amount" size={44} /><Knob id="lfo2_pitch" size={44} /></div>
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
