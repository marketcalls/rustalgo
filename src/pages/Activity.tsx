// Activity: the journal, newest first, with live updates from
// journal:appended and "Load older" pages through get_journal(beforeSeq).

import { useMemo, useState } from "react";

import { JournalList } from "@/components/common/JournalList";
import { NativeSelect } from "@/components/common/NativeSelect";
import { ErrorState } from "@/components/common/States";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { JOURNAL_PAGE, loadJournal } from "@/lib/events";
import { getJournal, toAppError } from "@/lib/ipc";
import type { Severity } from "@/lib/types";
import { useJournal } from "@/stores/journal";
import { toastError } from "@/stores/toasts";
import { PageFrame } from "./BookPage";

export function ActivityPage() {
  const entries = useJournal((s) => s.entries);
  const loaded = useJournal((s) => s.loaded);
  const loadError = useJournal((s) => s.loadError);
  const reachedStart = useJournal((s) => s.reachedStart);
  const [severity, setSeverity] = useState<"" | Severity>("");
  const [mode, setMode] = useState<"" | "live" | "paper" | "none">("");
  const [text, setText] = useState("");
  const [loadingOlder, setLoadingOlder] = useState(false);

  const shown = useMemo(() => {
    const t = text.trim().toLowerCase();
    return entries.filter(
      (e) =>
        (!severity || e.severity === severity) &&
        (!mode || (mode === "none" ? !e.mode : e.mode === mode)) &&
        (!t || e.message.toLowerCase().includes(t) || e.kind.toLowerCase().includes(t) || e.source.toLowerCase().includes(t)),
    );
  }, [entries, severity, mode, text]);

  async function loadOlder() {
    const oldest = entries[entries.length - 1];
    if (!oldest) return;
    setLoadingOlder(true);
    try {
      const list = await getJournal(JOURNAL_PAGE, oldest.seq);
      useJournal.getState().merge(list, { older: true, requested: JOURNAL_PAGE });
    } catch (err) {
      toastError("Older activity could not be loaded", toAppError(err));
    } finally {
      setLoadingOlder(false);
    }
  }

  return (
    <PageFrame>
      <div className="flex flex-wrap items-center gap-3">
        <h1 className="text-lg font-semibold">Activity</h1>
        <span className="text-xs text-muted-foreground">Newest first. New entries appear as they happen.</span>
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <Input className="max-w-xs" placeholder="Filter text" aria-label="Filter text" value={text} onChange={(e) => setText(e.target.value)} />
        <NativeSelect className="w-40" aria-label="Severity" value={severity} onChange={(e) => setSeverity(e.target.value as "" | Severity)}>
          <option value="">All severities</option>
          <option value="info">Info</option>
          <option value="warning">Warning</option>
          <option value="critical">Critical</option>
        </NativeSelect>
        <NativeSelect className="w-40" aria-label="Mode" value={mode} onChange={(e) => setMode(e.target.value as typeof mode)}>
          <option value="">All modes</option>
          <option value="live">LIVE</option>
          <option value="paper">PAPER</option>
          <option value="none">No mode</option>
        </NativeSelect>
        <span className="ml-auto text-xs text-muted-foreground tabular-nums">
          {shown.length} of {entries.length} entries loaded
        </span>
      </div>
      {loadError && (
        <ErrorState title="The activity journal could not be loaded." detail={loadError} onRetry={() => void loadJournal()} />
      )}
      <section className="rounded-lg border bg-card">
        <JournalList
          entries={shown}
          showDate
          emptySentence={loaded ? "No activity matches." : "Loading activity."}
        />
        {entries.length > 0 && !reachedStart && (
          <div className="border-t p-2 text-center">
            <Button size="sm" variant="outline" disabled={loadingOlder} onClick={() => void loadOlder()}>
              {loadingOlder ? "Loading" : "Load older"}
            </Button>
          </div>
        )}
      </section>
    </PageFrame>
  );
}
