import { cn } from "@/lib/utils";
type P = { active: boolean; velocity: number; isPlayhead: boolean; isSelected: boolean; step: number; onToggle: (paint?: boolean) => void; onEnterPaint: () => void; onPaintStart: () => void; onPaintEnd: () => void; label: string; accent?: boolean; ratchet?: number; gate?: number; microShift?: number };
export function StepButton({ active, velocity, isPlayhead, isSelected, step, onToggle, onEnterPaint, onPaintStart, onPaintEnd, label, accent, ratchet = 1, gate = 1, microShift = 0 }: P) {
  const beat = Math.floor(step / 4) % 4 === 0;
  const v = Math.max(0, Math.min(1, velocity / 127));
  return <button aria-label={label} title={`Step ${step + 1} · vel ${velocity}${accent ? " · ACCENT" : ""}${ratchet > 1 ? ` · x${ratchet}` : ""}${gate !== 1 ? ` · gate ${gate.toFixed(2)}` : ""}${microShift ? ` · shift ${microShift}` : ""}`}
    className={cn("step-btn hw-step relative h-7 flex-1 rounded-[4px] border text-[8px] font-mono",
      active ? "border-amber-400 bg-amber-500 text-zinc-950" : beat ? "border-zinc-700 bg-zinc-800/90 hover:bg-zinc-700" : "border-zinc-800 bg-zinc-900 hover:bg-zinc-800",
      accent && active && "border-orange-300", isSelected && "ring-1 ring-white/70", isPlayhead && "ring-2 ring-green-400 brightness-125 z-10")}
    style={active ? { background: accent ? `rgba(249,115,22,${.55 + v * .45})` : `rgba(245,158,11,${.45 + v * .55})` } : undefined}
    onPointerDown={e => { e.preventDefault(); onPaintStart(); onToggle(true); }}
    onPointerEnter={e => { if (e.buttons & 1) onEnterPaint(); }}
    onPointerUp={() => onPaintEnd()} onContextMenu={e => e.preventDefault()}>
    {isPlayhead && <span className="absolute inset-x-0 top-0 h-[3px] rounded-t bg-green-400" />}
    {active && ratchet > 1 && <span className="absolute right-0.5 top-0.5 text-[7px] font-bold leading-none">×{ratchet}</span>}
    {active && accent && <span className="absolute left-0.5 top-0.5 h-1 w-1 rounded-full bg-red-600" />}
    {active && gate < .95 && <span className="absolute left-0.5 bottom-0.5 h-[2px] bg-black/50" style={{ width: `${Math.max(15, gate * 60)}%` }} />}
    {active && <span className="absolute inset-x-1 bottom-0.5 h-[3px] rounded bg-black/40" style={{ width: `${v * 80}%` }} />}
  </button>;
}
