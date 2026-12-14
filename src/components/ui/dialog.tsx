import * as React from "react";
import { X } from "lucide-react";
export function Dialog({ open, onClose, title, children, width = "max-w-lg" }: { open: boolean; onClose: () => void; title: string; children: React.ReactNode; width?: string }) {
  if (!open) return null;
  return <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 backdrop-blur-[2px]" onMouseDown={e => { if (e.target === e.currentTarget) onClose(); }}>
    <div className={`w-full ${width} mx-4 rounded-xl border border-zinc-700 bg-panel shadow-2xl`} role="dialog" aria-label={title}>
      <div className="flex items-center justify-between border-b border-zinc-800 px-4 py-3">
        <div className="text-sm font-semibold tracking-wide">{title}</div>
        <button onClick={onClose} className="rounded p-1 text-zinc-400 hover:bg-zinc-800 hover:text-white" aria-label="Close"><X className="h-4 w-4" /></button>
      </div>
      <div className="p-4 max-h-[75vh] overflow-y-auto">{children}</div>
    </div>
  </div>;
}
export function TooltipLite({ label, children }: { label: string; children: React.ReactNode }) { return <span title={label} className="inline-flex">{children}</span>; }
