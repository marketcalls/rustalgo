// Header for every book table: title, mode chip, source, as-of time, the
// "unavailable" warning with the age of the last good data, and Refresh.
// Refresh is a one-shot refresh_books call; the new data arrives as a
// books:snapshot event. The button shows "Refreshing" until that snapshot
// arrives (or a one-shot 15 s fallback timer armed by the click fires).

import { useEffect, useRef, useState, type ReactNode } from "react";

import { Chip, ModeChip } from "@/components/common/Chip";
import { Button } from "@/components/ui/button";
import { formatDuration, formatTimeIst } from "@/lib/format";
import { refreshBooks, toAppError } from "@/lib/ipc";
import type { BookSource, BookStatus, BookView, Mode } from "@/lib/types";

/** The parts of a BookSnapshot the header shows (any view). */
export interface SnapshotMeta {
  asOfMs: number;
  source: BookSource;
  status: BookStatus;
  error?: string;
  ageMs?: number;
}
import { toastError } from "@/stores/toasts";

const REFRESH_FALLBACK_MS = 15_000;

interface BookHeaderProps {
  title: string;
  mode: Mode;
  view: BookView;
  snapshot?: SnapshotMeta;
  /** Extra views refreshed together with this one. */
  alsoRefresh?: BookView[];
  children?: ReactNode;
}

export function BookHeader({ title, mode, view, snapshot, alsoRefresh, children }: BookHeaderProps) {
  const [pendingSince, setPendingSince] = useState<number | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const asOf = snapshot?.asOfMs;

  // A newer snapshot ends the pending state.
  useEffect(() => {
    if (pendingSince !== null && asOf !== undefined && asOf >= pendingSince) {
      setPendingSince(null);
      if (timer.current) clearTimeout(timer.current);
    }
  }, [asOf, pendingSince]);

  useEffect(
    () => () => {
      if (timer.current) clearTimeout(timer.current);
    },
    [],
  );

  async function onRefresh() {
    const now = Date.now();
    setPendingSince(now);
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => setPendingSince(null), REFRESH_FALLBACK_MS);
    try {
      await refreshBooks(mode, [view, ...(alsoRefresh ?? [])]);
    } catch (err) {
      setPendingSince(null);
      toastError(`${title} was not refreshed`, toAppError(err));
    }
  }

  const source = snapshot?.source ?? (mode === "live" ? "Zerodha" : "Paper engine");

  return (
    <div className="flex flex-col gap-2">
      <div className="flex flex-wrap items-center gap-3">
        <h1 className="text-lg font-semibold">{title}</h1>
        <ModeChip mode={mode} />
        <span className="text-xs text-muted-foreground">Source: {source}</span>
        <span className="text-xs text-muted-foreground tabular-nums">
          as of {asOf !== undefined ? formatTimeIst(asOf) : "--"}
        </span>
        {snapshot?.status === "unavailable" && (
          <Chip tone="warning" dot>
            Stale
          </Chip>
        )}
        <div className="ml-auto flex items-center gap-2">
          {children}
          <Button size="sm" variant="outline" disabled={pendingSince !== null} onClick={() => void onRefresh()}>
            {pendingSince !== null ? "Refreshing" : "Refresh"}
          </Button>
        </div>
      </div>
      {snapshot?.status === "unavailable" && (
        <div className="rounded-md border border-l-4 border-l-warning bg-card px-3 py-2 text-sm">
          <p>
            The latest read failed, so the table shows the last good data
            {snapshot.ageMs !== undefined ? ` (${formatDuration(snapshot.ageMs)} old)` : ""}. Press Refresh to try again.
          </p>
          {snapshot.error && <p className="text-xs text-muted-foreground">{snapshot.error}</p>}
        </div>
      )}
    </div>
  );
}
