import * as React from "react";
import { cn } from "@/lib/utils";
export type BtnVariant = "default" | "secondary" | "outline" | "ghost" | "danger" | "amber" | "play";
export function Button({ className, variant = "default", size = "sm", ...p }: React.ButtonHTMLAttributes<HTMLButtonElement> & { variant?: BtnVariant; size?: "xs" | "sm" | "icon" | "default" }) {
  const v: Record<BtnVariant, string> = {
    default: "bg-zinc-800 text-zinc-100 hover:bg-zinc-700 border-zinc-700",
    secondary: "bg-zinc-900 text-zinc-300 hover:bg-zinc-800 border-zinc-800",
    outline: "bg-transparent text-zinc-300 hover:bg-zinc-800 border-zinc-700",
    ghost: "bg-transparent text-zinc-400 hover:bg-zinc-800 hover:text-zinc-100 border-transparent",
    danger: "bg-red-950 text-red-300 hover:bg-red-900 border-red-900",
    amber: "bg-amber-500 text-zinc-950 hover:bg-amber-400 border-amber-600 font-semibold",
    play: "bg-green-600 text-white hover:bg-green-500 border-green-700",
  };
  const s = { xs: "h-6 px-2 text-[11px]", sm: "h-7 px-2.5 text-xs", default: "h-8 px-3 text-xs", icon: "h-7 w-7 p-0" }[size];
  return <button {...p} className={cn("inline-flex items-center justify-center gap-1.5 rounded-md border font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-amber-500/60 disabled:opacity-40 disabled:pointer-events-none whitespace-nowrap", v[variant], s, className)} />;
}
