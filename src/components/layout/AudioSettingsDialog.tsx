import { useStudio } from "@/store/useStudioStore";
import { Dialog } from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Separator } from "@/components/ui/card";
import { cn } from "@/lib/utils";

function Seg({ options, value, onChange, suffix = "" }: { options: number[]; value: number; onChange: (v: number) => void; suffix?: string }) {
  return <div className="flex gap-1">{options.map(o => <button key={o} onClick={() => onChange(o)} className={cn("rounded border px-2.5 py-1 font-mono text-xs", value === o ? "border-amber-500 bg-amber-500/20 text-amber-200" : "border-zinc-800 bg-zinc-900 text-zinc-400 hover:text-white")}>{o}{suffix}</button>)}</div>;
}
export function AudioSettingsDialog() {
  const open = useStudio(s => s.settingsOpen); const setOpen = useStudio(s => s.setSettingsOpen);
  const audio = useStudio(s => s.audioSettings); const setAudio = useStudio(s => s.setAudioSettings); const cpu = useStudio(s => s.telemetry.cpu);
  const devices = audio.devices?.length ? audio.devices : ["System Default"];
  const inputs = audio.inputDevices?.length ? audio.inputDevices : ["System Default"];
  return <Dialog open={open} onClose={() => setOpen(false)} title="Audio Settings" width="max-w-md">
    <div className="space-y-4 text-sm">
      <div><label className="mb-1 block text-[11px] font-semibold tracking-wide text-zinc-400">OUTPUT DEVICE</label>
        <select value={audio.deviceId} onChange={e => { const name = e.target.value; void setAudio({ deviceId: name, deviceName: name }); }} className="w-full rounded border border-zinc-700 bg-zinc-900 px-2 py-1.5 text-xs">
          {devices.map(d => <option key={d} value={d}>{d}</option>)}</select></div>
      <div><label className="mb-1 block text-[11px] font-semibold tracking-wide text-zinc-400">INPUT DEVICE</label>
        <select value={audio.inputDevice} onChange={e => void setAudio({ inputDevice: e.target.value })} className="w-full rounded border border-zinc-700 bg-zinc-900 px-2 py-1.5 text-xs">
          {inputs.map(d => <option key={d} value={d}>{d}</option>)}</select></div>
      <div className="flex items-center justify-between gap-3"><span className="text-[11px] font-semibold tracking-wide text-zinc-400">SAMPLE RATE</span><Seg options={[44100, 48000, 96000]} value={audio.sampleRate} onChange={v => void setAudio({ sampleRate: v })} /></div>
      <div className="flex items-center justify-between gap-3"><span className="text-[11px] font-semibold tracking-wide text-zinc-400">BUFFER SIZE</span><Seg options={[256, 512, 1024, 2048]} value={audio.bufferSize} onChange={v => void setAudio({ bufferSize: v })} suffix=" spl" /></div>
      <Separator />
      <div>
        <div className="mb-1 flex justify-between text-[11px] text-zinc-400"><span>CPU LOAD</span><span className="font-mono">{(cpu * 100).toFixed(0)}%</span></div>
        <div className="h-3 overflow-hidden rounded border border-zinc-800 bg-zinc-900"><div className={cn("h-full transition-all", cpu > .75 ? "bg-red-500" : cpu > .45 ? "bg-amber-400" : "bg-green-500")} style={{ width: `${Math.min(100, cpu * 100)}%` }} /></div>
        <p className="mt-1 text-[11px] text-zinc-500">Smaller buffers lower latency but raise CPU. In demo mode settings are stored locally; desktop app applies them to the Rust engine.</p>
        {(audio.streamErrors ?? 0) > 0 && <p className="mt-1 text-[11px] text-red-300">Audio stream reported {audio.streamErrors} error(s) — try a larger buffer or another output device.</p>}
      </div>
      <div className="flex items-center justify-between">
        <Badge variant="amber">Demo engine in browser</Badge>
        <Button variant="amber" onClick={() => setOpen(false)}>Done</Button>
      </div>
    </div>
  </Dialog>;
}
