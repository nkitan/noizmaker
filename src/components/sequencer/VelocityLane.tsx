import { useStudio } from "@/store/useStudioStore";
import { cn } from "@/lib/utils";
export function VelocityLane({ channel }: { channel: number }) {
  const steps = useStudio(s => s.patterns[s.activePattern][channel].steps); const length = useStudio(s => s.seqLength);
  const cur = useStudio(s => s.telemetry.currentStep); const setStep = useStudio(s => s.setStep);
  return <div className="flex items-end gap-[2px] pl-[188px] pr-1 pt-1">
    {Array.from({ length: length }, (_, i) => { const st = steps[i]; const h = st.active ? 4 + (st.velocity / 127) * 16 : 3;
      return <button key={i} title={`Step ${i + 1} vel ${st.velocity}`} aria-label={`Velocity step ${i + 1}`}
        className={cn("flex-1 rounded-t-[2px]", cur === i ? "bg-green-400" : st.active ? "bg-amber-500" : "bg-zinc-800")}
        style={{ height: h }} onClick={() => setStep(channel, i, { velocity: st.active ? Math.max(1, Math.min(127, st.velocity + (h > 12 ? -20 : 20))) : st.velocity })} />; })}
  </div>;
}
