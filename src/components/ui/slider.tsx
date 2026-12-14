import { cn } from "@/lib/utils";
type P = { value: number; min: number; max: number; step?: number; onValueChange: (v: number) => void; className?: string; disabled?: boolean; "aria-label"?: string };
export function Slider({ value, min, max, step = .01, onValueChange, className }: P) {
  return <input type="range" className={cn("w-full h-4", className)} value={value} min={min} max={max} step={step} onChange={e => onValueChange(Number(e.target.value))} />;
}
