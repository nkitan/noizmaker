import * as React from "react";
import { cn } from "@/lib/utils";
export function Card({ className, ...p }: React.HTMLAttributes<HTMLDivElement>) { return <div {...p} className={cn("rounded-lg border border-zinc-800 bg-panel shadow-inset1", className)} />; }
export function CardHeader({ className, ...p }: React.HTMLAttributes<HTMLDivElement>) { return <div {...p} className={cn("flex items-center justify-between px-3 py-2 border-b border-zinc-800/80", className)} />; }
export function CardTitle({ className, ...p }: React.HTMLAttributes<HTMLDivElement>) { return <div {...p} className={cn("text-[11px] font-semibold tracking-widest text-zinc-400 uppercase", className)} />; }
export function CardContent({ className, ...p }: React.HTMLAttributes<HTMLDivElement>) { return <div {...p} className={cn("p-3", className)} />; }
export function Separator({ className, vertical }: { className?: string; vertical?: boolean }) { return <div className={cn(vertical ? "w-px self-stretch bg-zinc-800" : "h-px w-full bg-zinc-800", className)} />; }
