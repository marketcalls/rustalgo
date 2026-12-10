// Journal rows (Activity page and the dashboard's last 20 entries).

import { Chip, ModeChip, type ChipTone } from "@/components/common/Chip";
import { EmptyState } from "@/components/common/States";
import { formatTimeIst } from "@/lib/format";
import type { JournalEntry, Severity } from "@/lib/types";
import { cn } from "@/lib/utils";

const SEVERITY: Record<Severity, { tone: ChipTone; label: string }> = {
  info: { tone: "info", label: "Info" },
  warning: { tone: "warning", label: "Warning" },
  critical: { tone: "danger", label: "Critical" },
};

export function JournalList({ entries, showDate, emptySentence }: { entries: JournalEntry[]; showDate?: boolean; emptySentence?: string }) {
  if (entries.length === 0) {
    return <EmptyState sentence={emptySentence ?? "No activity yet."} />;
  }
  return (
    <ul className="divide-y">
      {entries.map((e) => {
        const sev = SEVERITY[e.severity] ?? SEVERITY.info;
        return (
          <li
            key={e.seq}
            className={cn("flex items-start gap-3 px-3 py-2 text-sm", e.severity === "critical" && "border-l-4 border-l-loss")}
          >
            <span className="w-36 shrink-0 text-xs text-muted-foreground tabular-nums" title={e.atIst}>
              {showDate ? e.atIst : formatTimeIst(e.atMs)}
            </span>
            <Chip tone={sev.tone} dot className="w-20 shrink-0">
              {sev.label}
            </Chip>
            <span className="w-16 shrink-0">{e.mode ? <ModeChip mode={e.mode} /> : null}</span>
            <span className="flex min-w-0 flex-1 flex-col">
              <span className="break-words">{e.message}</span>
              <span className="text-xs text-muted-foreground">
                {e.kind} | {e.source}
              </span>
            </span>
          </li>
        );
      })}
    </ul>
  );
}
