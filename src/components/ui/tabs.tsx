import { cn } from "@/lib/utils";
export function TabsList({ className, children }: { className?: string; children: React.ReactNode }) { return <div className={cn("inline-flex items-center gap-0.5 rounded-md border border-zinc-800 bg-zinc-900/80 p-0.5", className)}>{children}</div>; }
export function TabsTrigger({ active, onClick, children, className }: { active: boolean; onClick: () => void; children: React.ReactNode; className?: string }) {
  return <button onClick={onClick} className={cn("h-7 px-3 rounded text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-amber-500/60", active ? "bg-amber-500 text-zinc-950 shadow" : "text-zinc-400 hover:text-zinc-100 hover:bg-zinc-800", className)}>{children}</button>;
}
export function TabsContent({ active, children }: { active: boolean; children: React.ReactNode }) { return active ? <>{children}</> : null; }
