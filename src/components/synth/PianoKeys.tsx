import { useStudio } from "@/store/useStudioStore";
import { noteName } from "@/lib/utils";
import { ChevronDown, ChevronUp } from "lucide-react";
// 25 keys: C..C two octaves +1, starting at octave-1 offset handled by base note
const BLACK = new Set([1, 3, 6, 8, 10]);
export function PianoKeys() {
  const octave = useStudio(s => s.octave); const setOctave = useStudio(s => s.setOctave);
  const noteOn = useStudio(s => s.noteOn); const noteOff = useStudio(s => s.noteOff); const active = useStudio(s => s.activeNotes);
  const base = (octave - 1) * 12 + 12; // C of selected octave (octave 4 => MIDI 60)
  const keys = Array.from({ length: 25 }, (_, i) => base + i);
  const down = (n: number) => noteOn(n, 100); const up = (n: number) => noteOff(n);
  return <div className="flex items-stretch gap-2">
    <div className="flex flex-col items-center justify-center gap-0.5 pr-1">
      <div className="font-mono text-[10px] text-zinc-500">OCT {octave}</div>
      <div className="flex gap-1">
        <button onClick={() => setOctave(octave - 1)} className="rounded border border-zinc-800 bg-zinc-900 p-1 hover:bg-zinc-800" aria-label="Octave down"><ChevronDown className="h-3 w-3" /></button>
        <button onClick={() => setOctave(octave + 1)} className="rounded border border-zinc-800 bg-zinc-900 p-1 hover:bg-zinc-800" aria-label="Octave up"><ChevronUp className="h-3 w-3" /></button>
      </div>
      <div className="text-[9px] text-zinc-600 font-mono">Z/X</div>
    </div>
    <div className="relative flex h-[68px] flex-1 select-none">
      {keys.filter(n => !BLACK.has(n % 12)).map(n => <button key={n} aria-label={noteName(n)}
        className="hw-key-w relative z-0 flex-1 rounded-b border border-zinc-800 text-zinc-800"
        style={active.includes(n) ? { background: "linear-gradient(180deg,#fbbf24,#d97706 80%,#92400e)" } : undefined}
        onPointerDown={e => { e.preventDefault(); down(n); }} onPointerUp={() => up(n)} onPointerLeave={() => up(n)} onContextMenu={e => e.preventDefault()}>
        <span className="absolute bottom-0.5 left-1/2 -translate-x-1/2 font-mono text-[8px]">{n % 12 === 0 ? noteName(n) : ""}</span>
      </button>)}
      {keys.filter(n => BLACK.has(n % 12)).map(n => {
        const whitesBefore = keys.slice(0, keys.indexOf(n)).filter(x => !BLACK.has(x % 12)).length;
        const left = (whitesBefore / 15) * 100;
        return <button key={n} aria-label={noteName(n)}
          className="hw-key-b absolute top-0 z-10 h-[42px] w-[22px] rounded-b border border-black"
          style={{ left: `calc(${left}% - 11px)`, ...(active.includes(n) ? { background: "linear-gradient(180deg,#f59e0b,#92400e 75%,#451a03)" } : {}) }}
          onPointerDown={e => { e.preventDefault(); down(n); }} onPointerUp={() => up(n)} onPointerLeave={() => up(n)} onContextMenu={e => e.preventDefault()} />;
      })}
    </div>
  </div>;
}
