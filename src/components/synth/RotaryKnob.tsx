import * as React from "react";
import { clamp, fmt } from "@/lib/utils";
type P = { label: string; value: number; min: number; max: number; def?: number; step?: number; unit?: string; size?: number; onChange: (v: number) => void; format?: (v: number) => string };
export function RotaryKnob({ label, value, min, max, def, step, unit = "", size = 52, onChange, format }: P) {
  const ref = React.useRef<HTMLDivElement>(null); const drag = React.useRef<{ y: number; v: number } | null>(null);
  const norm = clamp((value - min) / (max - min || 1), 0, 1); const angle = -135 + norm * 270;
  const shown = format ? format(value) : `${fmt(value, Math.abs(max - min) < 2 ? 2 : 1)}${unit}`;
  const arc = (a0: number, a1: number, r: number) => { const p = (a: number) => { const rad = (a - 90) * Math.PI / 180; return `${size / 2 + r * Math.cos(rad)},${size / 2 + r * Math.sin(rad)}`; }; const large = Math.abs(a1 - a0) > 180 ? 1 : 0; return `M ${p(a0)} A ${r} ${r} 0 ${large} 1 ${p(a1)}`; };
  return <div className="flex flex-col items-center gap-0.5 select-none w-[64px]">
    <div ref={ref} tabIndex={0} role="slider" aria-label={label} aria-valuenow={Math.round(value * 100) / 100} title={label}
      className="knob-grab relative rounded-full outline-none focus-visible:ring-2 focus-visible:ring-amber-500/70"
      style={{ width: size, height: size }}
      onPointerDown={e => { (e.target as HTMLElement).setPointerCapture?.(e.pointerId); drag.current = { y: e.clientY, v: value }; }}
      onPointerMove={e => { if (!drag.current) return; const fine = e.shiftKey; const dy = drag.current.y - e.clientY; const range = max - min; const delta = dy / (fine ? 600 : 160) * range; let v = clamp(drag.current.v + delta, min, max); if (step) v = Math.round(v / step) * step; onChange(v); }}
      onPointerUp={() => { drag.current = null; }} onPointerCancel={() => { drag.current = null; }}
      onDoubleClick={() => { if (def !== undefined) onChange(def); }}
      onKeyDown={e => { const st = step ?? (max - min) / 50; if (e.key === "ArrowUp" || e.key === "ArrowRight") { e.preventDefault(); onChange(clamp(value + st, min, max)); } if (e.key === "ArrowDown" || e.key === "ArrowLeft") { e.preventDefault(); onChange(clamp(value - st, min, max)); } if (e.key === "Home" && def !== undefined) onChange(def); }}
      onWheel={e => { const st = (step ?? (max - min) / 100) * (e.deltaY < 0 ? 1 : -1); onChange(clamp(value + st, min, max)); }}>
      <svg width={size} height={size} className="absolute inset-0">
        <path d={arc(-135, 135, size / 2 - 3)} fill="none" stroke="#27272a" strokeWidth="3" strokeLinecap="round" />
        <path d={arc(-135, angle, size / 2 - 3)} fill="none" stroke="#ff9f1a" strokeWidth="3" strokeLinecap="round" />
      </svg>
      <div className="absolute rounded-full border border-zinc-600 shadow-pad" style={{ inset: 7, background: "radial-gradient(circle at 35% 30%, #52525b, #27272a 60%, #18181b)" }}>
        <div className="absolute left-1/2 top-[3px] h-[38%] w-[3px] -translate-x-1/2 rounded bg-amber-400" style={{ transform: `translateX(-50%) rotate(${angle}deg)`, transformOrigin: "50% 130%" }} />
      </div>
    </div>
    <div className="text-[9px] uppercase tracking-wide text-zinc-500 leading-none text-center">{label}</div>
    <div className="font-mono text-[10px] text-amber-200/90 leading-none">{shown}</div>
  </div>;
}
