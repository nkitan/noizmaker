import * as React from "react";
import { cn } from "@/lib/utils";
export function Badge({ className, variant = "default", ...p }: React.HTMLAttributes<HTMLSpanElement> & { variant?: "default" | "amber" | "green" | "red" | "zinc" | "outline" }) {
  const v = { default: "bg-zinc-800 text-zinc-200 border-zinc-700", amber: "bg-amber-500/15 text-amber-300 border-amber-500/30", green: "bg-green-500/15 text-green-300 border-green-500/30", red: "bg-red-500/15 text-red-300 border-red-500/30", zinc: "bg-zinc-900 text-zinc-500 border-zinc-800", outline: "bg-transparent text-zinc-400 border-zinc-700" }[variant];
  return <span {...p} className={cn("inline-flex items-center gap-1 rounded border px-1.5 py-0.5 text-[10px] font-mono leading-none", v, className)} />;
}
