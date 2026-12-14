import { cn } from "@/lib/utils";
type P = { active: boolean; velocity: number; isPlayhead: boolean; isSelected: boolean; step: number; onToggle: (paint?: boolean) => void; onEnterPaint: () => void; onPaintStart: () => void; onPaintEnd: () => void; label: string };
export function StepButton({ active, velocity, isPlayhead, isSelected, step, onToggle, onEnterPaint, onPaintStart, onPaintEnd, label }: P) {
  const beat = Math.floor(step / 4) % 4 === 0;
  const v = Math.max(0, Math.min(1, velocity / 127));
  return <button aria-label={label} title={`Step ${step + 1} · vel ${velocity}`}
    className={cn("step-btn hw-step relative h-7 flex-1 rounded-[4px] border text-[8px] font-mono",
      active ? "border-amber-400 bg-amber-500 text-zinc-950" : beat ? "border-zinc-700 bg-zinc-800/90 hover:bg-zinc-700" : "border-zinc-800 bg-zinc-900 hover:bg-zinc-800",
      isSelected && "ring-1 ring-white/70", isPlayhead && "ring-2 ring-green-400 brightness-125 z-10")}
    style={active ? { background: `rgba(245,158,11,${.45 + v * .55})` } : undefined}
    onPointerDown={e => { e.preventDefault(); onPaintStart(); onToggle(true); }}
    onPointerEnter={e => { if (e.buttons & 1) onEnterPaint(); }}
    onPointerUp={() => onPaintEnd()} onContextMenu={e => e.preventDefault()}>
    {isPlayhead && <span className="absolute inset-x-0 top-0 h-[3px] rounded-t bg-green-400" />}
    {active && <span className="absolute inset-x-1 bottom-0.5 h-[3px] rounded bg-black/40" style={{ width: `${v * 80}%` }} />}
  </button>;
}
