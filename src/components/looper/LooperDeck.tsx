import { LoopTrackCard } from "./LoopTrackCard";
import { Card, CardHeader, CardTitle, CardContent } from "@/components/ui/card";
import { Repeat } from "lucide-react";
export function LooperDeck() {
  return <Card>
    <CardHeader className="py-1.5"><CardTitle className="flex items-center gap-2"><Repeat className="h-3.5 w-3.5 text-amber-400" /> Looper Deck — 8 tracks · 1-bar loops</CardTitle>
      <span className="font-mono text-[10px] text-zinc-600">Arm → play a bar → auto-plays · Overdub layers a pass · demo: MediaRecorder tap</span></CardHeader>
    <CardContent className="p-2"><div className="grid grid-cols-2 gap-2 xl:grid-cols-4">{Array.from({ length: 8 }, (_, i) => <LoopTrackCard key={i} index={i} />)}</div></CardContent>
  </Card>;
}
