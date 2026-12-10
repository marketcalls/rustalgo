// Shared frame for the books pages: the logged-out gate, header, loading
// skeleton, error with Retry, then the view's table.
//
// A view whose read failed before any good read has no data to show: the
// page then says the book could not be read (never an empty table, which
// would read as "no positions"). A LIVE page while the saved session is
// still unverified shows the session's own explanation.

import type { ReactNode } from "react";

import { BookHeader } from "@/components/books/BookHeader";
import { ErrorState, SessionGate, TableSkeleton } from "@/components/common/States";
import { Button } from "@/components/ui/button";
import { toAppError } from "@/lib/ipc";
import type { BookSnapshotOf, BookView, Mode } from "@/lib/types";
import { isSessionGated, useApp } from "@/stores/app";
import { neverLoaded, useBook } from "@/stores/books";
import { errorSentence } from "@/stores/toasts";

export function PageFrame({ children }: { children: ReactNode }) {
  return <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-auto p-4">{children}</div>;
}

/** Shown on LIVE data pages while the saved Kite session is not checked yet. */
export function UnverifiedNotice({ message }: { message?: string }) {
  const setPage = useApp((s) => s.setPage);
  return (
    <div className="flex flex-col gap-2 rounded-md border border-l-4 border-l-warning bg-card px-4 py-3" role="status">
      <p className="text-sm font-medium">The saved Kite session could not be checked yet.</p>
      <p className="text-sm text-muted-foreground">
        {message ?? "It is checked again on your next action. You can also log in again from Settings."}
      </p>
      <div>
        <Button size="sm" variant="outline" onClick={() => setPage("settings")}>
          Go to Settings
        </Button>
      </div>
    </div>
  );
}

interface BookPageProps<V extends BookView> {
  view: V;
  title: string;
  alsoRefresh?: BookView[];
  children: (snap: BookSnapshotOf<V>, mode: Mode) => ReactNode;
}

export function BookPage<V extends BookView>({ view, title, alsoRefresh, children }: BookPageProps<V>) {
  const mode = useApp((s) => s.mode);
  const session = useApp((s) => s.session);
  const gated = isSessionGated(session);
  const unverified = mode === "live" && session.state === "unverified";
  const q = useBook(mode, view, !gated && !unverified);

  if (gated) return <SessionGate session={session} />;

  if (unverified) {
    return (
      <PageFrame>
        <h1 className="text-lg font-semibold">{title}</h1>
        <UnverifiedNotice message={session.message} />
      </PageFrame>
    );
  }

  const source = mode === "live" ? "Zerodha" : "the paper engine";

  return (
    <PageFrame>
      <BookHeader title={title} mode={mode} view={view} snapshot={q.data} alsoRefresh={alsoRefresh} />
      <div className="rounded-lg border bg-card">
        {q.isPending ? (
          <TableSkeleton />
        ) : q.isError ? (
          <ErrorState
            className="m-3"
            title={`${title} could not be loaded.`}
            detail={`${errorSentence(toAppError(q.error))}${toAppError(q.error).detail ? ` ${toAppError(q.error).detail}` : ""}`}
            onRetry={() => void q.refetch()}
          />
        ) : neverLoaded(q.data) ? (
          <ErrorState
            className="m-3"
            title={`${title} could not be read from ${source} and there is no earlier data to show.`}
            detail={`${q.data.error ? `${q.data.error} ` : ""}Press Refresh to try again.`}
          />
        ) : (
          children(q.data, mode)
        )}
      </div>
    </PageFrame>
  );
}
