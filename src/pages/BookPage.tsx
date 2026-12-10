// Shared frame for the books pages: the logged-out gate, header, loading
// skeleton, error with Retry, then the view's table.

import type { ReactNode } from "react";

import { BookHeader } from "@/components/books/BookHeader";
import { ErrorState, SessionGate, TableSkeleton } from "@/components/common/States";
import { toAppError } from "@/lib/ipc";
import type { BookSnapshotOf, BookView, Mode } from "@/lib/types";
import { isSessionGated, useApp } from "@/stores/app";
import { useBook } from "@/stores/books";
import { errorSentence } from "@/stores/toasts";

export function PageFrame({ children }: { children: ReactNode }) {
  return <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-auto p-4">{children}</div>;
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
  const q = useBook(mode, view, !gated);

  if (gated) return <SessionGate session={session} />;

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
        ) : (
          children(q.data, mode)
        )}
      </div>
    </PageFrame>
  );
}
