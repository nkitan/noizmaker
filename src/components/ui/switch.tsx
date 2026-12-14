import { cn } from "@/lib/utils";
export function Switch({ checked, onCheckedChange, className, label }: { checked: boolean; onCheckedChange: (v: boolean) => void; className?: string; label?: string }) {
  return <button type="button" role="switch" aria-checked={checked} aria-label={label} onClick={() => onCheckedChange(!checked)}
    className={cn("relative inline-flex h-5 w-9 shrink-0 items-center rounded-full border transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-amber-500/60", checked ? "bg-amber-500 border-amber-600" : "bg-zinc-800 border-zinc-700", className)}>
    <span className={cn("pointer-events-none block h-4 w-4 rounded-full shadow transition-transform", checked ? "translate-x-4 bg-zinc-950" : "translate-x-0.5 bg-zinc-400")} />
  </button>;
}
