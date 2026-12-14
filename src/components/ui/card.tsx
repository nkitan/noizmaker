import * as React from "react";
import { cn } from "@/lib/utils";
export function Card({ className, ...p }: React.HTMLAttributes<HTMLDivElement>) { return <div {...p} className={cn("hw-panel rounded-lg", className)} />; }
export function CardHeader({ className, ...p }: React.HTMLAttributes<HTMLDivElement>) { return <div {...p} className={cn("flex items-center justify-between px-3 py-2 border-b border-black/60 shadow-[inset_0_-1px_0_rgba(255,255,255,.05)]", className)} />; }
export function CardTitle({ className, ...p }: React.HTMLAttributes<HTMLDivElement>) { return <div {...p} className={cn("hw-panel-title text-[11px] font-semibold uppercase", className)} />; }
export function CardContent({ className, ...p }: React.HTMLAttributes<HTMLDivElement>) { return <div {...p} className={cn("p-3", className)} />; }
export function Separator({ className, vertical }: { className?: string; vertical?: boolean }) { return <div className={cn(vertical ? "w-px self-stretch bg-zinc-800" : "h-px w-full bg-zinc-800", className)} />; }
