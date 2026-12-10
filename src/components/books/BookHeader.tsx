// Header for every book table: title, mode chip, source, as-of time, the
// "unavailable" warning with the age of the last good data, and Refresh.
// Refresh is a one-shot refresh_books call; the new data arrives as a
// books:snapshot event. The button shows "Refreshing" until any later
// snapshot of this view arrives (a failed read also publishes one, as
// unavailable), or a one-shot 15 s fallback timer armed by the click fires.

import { useEffect, useRef, useState, type ReactNode } from "react";

import { Chip, ModeChip } from "@/components/common/Chip";
import { Button } from "@/components/ui/button";
import { formatDuration, formatTimeIst } from "@/lib/format";
import { refreshBooks, toAppError } from "@/lib/ipc";
import type { BookSource, BookStatus, BookView, Mode } from "@/lib/types";

/** The parts of a BookSnapshot the header shows (any view). */
export interface SnapshotMeta {
  version: number;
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
  // Snapshot version shown when Refresh was pressed (-1: none yet); null when idle.
  const [pendingFrom, setPendingFrom] = useState<number | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const asOf = snapshot?.asOfMs;
  const version = snapshot?.version;
  const neverLoaded = snapshot?.status === "unavailable" && snapshot.ageMs === undefined;

  // Any later snapshot (ok or unavailable) ends the pending state. Its asOfMs
  // can be older than the click when the read failed, so the version decides.
  useEffect(() => {
    if (pendingFrom !== null && version !== undefined && version > pendingFrom) {
      setPendingFrom(null);
      if (timer.current) clearTimeout(timer.current);
    }
  }, [version, pendingFrom]);

  useEffect(
    () => () => {
      if (timer.current) clearTimeout(timer.current);
    },
    [],
  );

  async function onRefresh() {
    setPendingFrom(version ?? -1);
    if (timer.current) clearTimeout(timer.current);
    timer.current = setTimeout(() => setPendingFrom(null), REFRESH_FALLBACK_MS);
    try {
      await refreshBooks(mode, [view, ...(alsoRefresh ?? [])]);
    } catch (err) {
      setPendingFrom(null);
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
          as of {asOf !== undefined && !neverLoaded ? formatTimeIst(asOf) : "--"}
        </span>
        {snapshot?.status === "unavailable" && (
          <Chip tone="warning" dot>
            {neverLoaded ? "Unavailable" : "Stale"}
          </Chip>
        )}
        <div className="ml-auto flex items-center gap-2">
          {children}
          <Button size="sm" variant="outline" disabled={pendingFrom !== null} onClick={() => void onRefresh()}>
            {pendingFrom !== null ? "Refreshing" : "Refresh"}
          </Button>
        </div>
      </div>
      {snapshot?.status === "unavailable" && !neverLoaded && (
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
