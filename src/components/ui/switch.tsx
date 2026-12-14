import { cn } from "@/lib/utils";
export function Switch({ checked, onCheckedChange, className, label }: { checked: boolean; onCheckedChange: (v: boolean) => void; className?: string; label?: string }) {
  return <button type="button" role="switch" aria-checked={checked} aria-label={label} onClick={() => onCheckedChange(!checked)}
    className={cn("relative inline-flex h-[22px] w-11 shrink-0 items-center rounded-full border border-black transition-all focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-amber-500/60", checked ? "bg-gradient-to-b from-amber-400 to-amber-600 shadow-[inset_0_2px_4px_rgba(0,0,0,.45)]" : "bg-gradient-to-b from-zinc-950 to-zinc-800 shadow-[inset_0_2px_5px_rgba(0,0,0,.9)]", className)}>
    <span className={cn("pointer-events-none block h-[18px] w-[18px] rounded-full transition-transform shadow-[0_2px_4px_rgba(0,0,0,.7),inset_0_1px_1px_rgba(255,255,255,.4)]", checked ? "translate-x-[23px] bg-gradient-to-b from-zinc-300 to-zinc-500" : "translate-x-[2px] bg-gradient-to-b from-zinc-500 to-zinc-700")} />
  </button>;
}
