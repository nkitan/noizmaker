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
        <path d={arc(-135, 135, size / 2 - 2)} fill="none" stroke="#101012" strokeWidth="4" strokeLinecap="round" />
        <path d={arc(-135, angle, size / 2 - 2)} fill="none" stroke="#ff9f1a" strokeWidth="2.5" strokeLinecap="round" style={{ filter: "drop-shadow(0 0 3px rgba(255,159,26,.8))" }} />
        {Array.from({ length: 11 }, (_, i) => {
          const a = (-135 + i * 27) * Math.PI / 180;
          const r1 = size / 2 - 5.5, r2 = size / 2 - (i % 5 === 0 ? 1.5 : 3.5);
          const cx = size / 2, cy = size / 2;
          return <line key={i} x1={cx + Math.sin(a) * r1} y1={cy - Math.cos(a) * r1} x2={cx + Math.sin(a) * r2} y2={cy - Math.cos(a) * r2} stroke={i % 5 === 0 ? "#8b8f9a" : "#4a4d55"} strokeWidth="1.4" />;
        })}
      </svg>
      <div className="hw-knob-body absolute rounded-full" style={{ inset: 6 }}>
        <div className="hw-knob-cap absolute rounded-full" style={{ inset: "24%" }}>
          <div className="absolute inset-0" style={{ transform: `rotate(${angle}deg)` }}>
            <div className="absolute left-1/2 top-[6%] h-[42%] w-[3px] -translate-x-1/2 rounded-full bg-amber-400 shadow-[0_0_5px_rgba(255,159,26,.9)]" />
          </div>
        </div>
      </div>
    </div>
    <div className="text-[9px] uppercase tracking-[0.08em] leading-none text-center text-zinc-400" style={{ textShadow: "0 1px 0 rgba(0,0,0,.9)" }}>{label}</div>
    <div className="hw-readout px-1.5 py-px font-mono text-[10px] leading-tight">{shown}</div>
  </div>;
}
