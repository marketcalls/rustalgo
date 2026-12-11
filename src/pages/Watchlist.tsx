// Watchlist page (spec section 5.8): several named lists kept in SQLite,
// instruments added through the instrument search, live LTP, change and
// change % from md:ticks. Data comes from one-shot commands (no refetch
// interval); every command returns the new state, which replaces the cache.
// The page is not gated on the session: lists stay useful while logged out.

import { useQuery } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";

import { NativeSelect } from "@/components/common/NativeSelect";
import { EmptyState, ErrorState, TableSkeleton } from "@/components/common/States";
import { SymbolSearch } from "@/components/market/SymbolSearch";
import { ConfirmDialog } from "@/components/orders/ConfirmDialog";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { WatchlistTable, type WatchlistRowActions } from "@/components/watchlist/WatchlistTable";
import { useWatchlistPrices } from "@/components/watchlist/useWatchlistPrices";
import {
  addWatchlistItem,
  createWatchlist,
  deleteWatchlist,
  getWatchlist,
  listWatchlists,
  removeWatchlistItem,
  renameWatchlist,
  reorderWatchlistItems,
  toAppError,
} from "@/lib/ipc";
import { queryClient } from "@/lib/queryClient";
import type { WatchlistItemView, WatchlistSummary, WatchlistView } from "@/lib/types";
import { instrumentsReady, isSessionGated, useApp } from "@/stores/app";
import { popOutChart, useCharts } from "@/stores/charts";
import { errorSentence, toastError } from "@/stores/toasts";
import { PageFrame } from "./BookPage";

const LISTS_KEY = ["watchlists"] as const;
const listKey = (id: number) => ["watchlist", id] as const;
const NAME_SENTENCE = "Give the watchlist a name of 1 to 40 characters.";

// The list shown last, kept while the page is closed.
let lastSelected: number | null = null;

function setView(view: WatchlistView) {
  queryClient.setQueryData(listKey(view.id), view);
  queryClient.setQueryData<WatchlistSummary[]>(LISTS_KEY, (old) =>
    old?.map((s) => (s.id === view.id ? { ...s, name: view.name, itemCount: view.items.length } : s)),
  );
}

function validName(name: string): boolean {
  const t = name.trim();
  // eslint-disable-next-line no-control-regex
  return t.length >= 1 && t.length <= 40 && !/[\u0000-\u001f\u007f]/.test(t);
}

function NameDialog({
  open,
  title,
  initial,
  confirmLabel,
  busy,
  onClose,
  onSave,
}: {
  open: boolean;
  title: string;
  initial: string;
  confirmLabel: string;
  busy: boolean;
  onClose: () => void;
  onSave: (name: string) => void;
}) {
  const [name, setName] = useState(initial);
  const [error, setError] = useState<string | null>(null);
  const submit = () => {
    if (!validName(name)) {
      setError(NAME_SENTENCE);
      return;
    }
    onSave(name.trim());
  };
  return (
    <Dialog open={open} onOpenChange={(o) => !o && !busy && onClose()}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          <DialogDescription>{NAME_SENTENCE}</DialogDescription>
        </DialogHeader>
        <div className="flex flex-col gap-2">
          <Label htmlFor="watchlist-name">Name</Label>
          <Input
            id="watchlist-name"
            autoFocus
            maxLength={40}
            value={name}
            onChange={(e) => {
              setName(e.target.value);
              setError(null);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                submit();
              }
            }}
          />
          {error && <p className="text-xs text-loss">{error}</p>}
        </div>
        <DialogFooter>
          <Button variant="outline" disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button disabled={busy} onClick={submit}>
            {busy ? "Saving" : confirmLabel}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}

export function WatchlistPage() {
  const session = useApp((s) => s.session);
  const ready = useApp((s) => instrumentsReady(s.instruments));
  const generation = useApp((s) => (s.session.state === "active" ? s.session.generation : -1));
  const openChart = useCharts((s) => s.openChart);
  const [selected, setSelected] = useState<number | null>(() => lastSelected);
  const [busy, setBusy] = useState(false);
  const [dialog, setDialog] = useState<"create" | "rename" | "delete" | null>(null);
  const [removing, setRemoving] = useState<WatchlistItemView | null>(null);
  const tableBox = useRef<HTMLDivElement>(null);

  const lists = useQuery({ queryKey: LISTS_KEY, queryFn: listWatchlists });
  const summaries = lists.data ?? [];
  const current = summaries.find((s) => s.id === selected) ?? summaries[0];
  const listId = current?.id;

  const list = useQuery({
    queryKey: listKey(listId ?? -1),
    queryFn: () => getWatchlist(listId as number),
    enabled: listId !== undefined,
  });
  const view = list.data;

  useWatchlistPrices(listId, view?.items);

  useEffect(() => {
    if (listId !== undefined) lastSelected = listId;
  }, [listId]);

  // Items may resolve once the master contract loads or a new session starts.
  const first = useRef(true);
  useEffect(() => {
    if (first.current) {
      first.current = false;
      return;
    }
    void queryClient.invalidateQueries({ queryKey: LISTS_KEY });
    void queryClient.invalidateQueries({ queryKey: ["watchlist"] });
  }, [ready, generation]);

  async function run<T>(title: string, fn: () => Promise<T>): Promise<T | undefined> {
    setBusy(true);
    try {
      return await fn();
    } catch (e) {
      toastError(title, toAppError(e));
      return undefined;
    } finally {
      setBusy(false);
    }
  }

  const focusRow = (itemId: number) => {
    requestAnimationFrame(() => {
      const row = tableBox.current?.querySelector<HTMLElement>(`[data-item-id="${itemId}"]`);
      row?.focus();
    });
  };

  const actions: WatchlistRowActions = {
    chart: (item) => openChart({ symbol: item.symbol, exchange: item.exchange }),
    popOut: (item) => void popOutChart({ symbol: item.symbol, exchange: item.exchange }),
    move: (item, dir) => {
      if (!view || busy) return;
      const ids = view.items.map((i) => i.id);
      const at = ids.indexOf(item.id);
      const to = at + dir;
      if (at < 0 || to < 0 || to >= ids.length) return;
      [ids[at], ids[to]] = [ids[to], ids[at]];
      void run("The watchlist was not reordered", () => reorderWatchlistItems(view.id, ids)).then((v) => {
        if (v) {
          setView(v);
          focusRow(item.id);
        }
      });
    },
    remove: (item) => {
      if (!view) return;
      void run("The instrument was not removed", () => removeWatchlistItem(view.id, item.id)).then((v) => v && setView(v));
    },
    askRemove: (item) => setRemoving(item),
  };

  const gated = isSessionGated(session);

  return (
    <PageFrame>
      <div className="flex flex-wrap items-center gap-2">
        <h1 className="mr-2 text-lg font-semibold">Watchlist</h1>
        <NativeSelect
          aria-label="Watchlist"
          className="w-56"
          value={listId !== undefined ? String(listId) : ""}
          disabled={summaries.length === 0}
          onChange={(e) => setSelected(Number(e.target.value))}
        >
          {summaries.map((s) => (
            <option key={s.id} value={String(s.id)}>
              {s.name} ({s.itemCount})
            </option>
          ))}
        </NativeSelect>
        <Button size="sm" variant="outline" disabled={busy || !lists.isSuccess} onClick={() => setDialog("create")}>
          New list
        </Button>
        <Button size="sm" variant="outline" disabled={busy || !current} onClick={() => setDialog("rename")}>
          Rename
        </Button>
        <Button
          size="sm"
          variant="outline"
          className="text-loss"
          disabled={busy || !current || summaries.length <= 1}
          title={summaries.length <= 1 ? "The last watchlist cannot be deleted." : undefined}
          onClick={() => setDialog("delete")}
        >
          Delete
        </Button>
      </div>

      <div className="max-w-xl">
        <SymbolSearch
          placeholder="Add an instrument: search symbol, name or token"
          disabled={!view || busy}
          onSelect={(row) => {
            if (!view) return;
            void run("The instrument was not added", () =>
              addWatchlistItem(view.id, { symbol: row.symbol, exchange: row.exchange }),
            ).then((v) => v && setView(v));
          }}
        />
      </div>

      {gated ? (
        <p className="text-sm text-muted-foreground">Log in to Kite for live prices.</p>
      ) : !ready ? (
        <p className="text-sm text-muted-foreground">Prices start once the master contract is loaded.</p>
      ) : null}

      <div ref={tableBox} className="rounded-lg border bg-card">
        {lists.isPending || (listId !== undefined && list.isPending) ? (
          <TableSkeleton />
        ) : lists.isError ? (
          <ErrorState
            className="m-3"
            title="The watchlists could not be loaded."
            detail={errorSentence(toAppError(lists.error))}
            onRetry={() => void lists.refetch()}
          />
        ) : list.isError ? (
          <ErrorState
            className="m-3"
            title="This watchlist could not be loaded."
            detail={errorSentence(toAppError(list.error))}
            onRetry={() => void list.refetch()}
          />
        ) : !view || view.items.length === 0 ? (
          <EmptyState sentence="This watchlist is empty. Search above to add instruments." />
        ) : (
          <WatchlistTable items={view.items} busy={busy} actions={actions} />
        )}
      </div>
      <p className="text-xs text-muted-foreground">
        Enter charts the focused row, Alt+Up and Alt+Down move it, Delete removes it. Double-click a row to chart it.
      </p>

      {dialog === "create" && (
        <NameDialog
          open
          title="New watchlist"
          initial=""
          confirmLabel="Create"
          busy={busy}
          onClose={() => setDialog(null)}
          onSave={(name) =>
            void run("The watchlist was not created", () => createWatchlist(name)).then((s) => {
              if (!s) return;
              queryClient.setQueryData<WatchlistSummary[]>(LISTS_KEY, (old) => [...(old ?? []), s]);
              setSelected(s.id);
              setDialog(null);
            })
          }
        />
      )}
      {dialog === "rename" && current && (
        <NameDialog
          open
          title="Rename watchlist"
          initial={current.name}
          confirmLabel="Rename"
          busy={busy}
          onClose={() => setDialog(null)}
          onSave={(name) =>
            void run("The watchlist was not renamed", () => renameWatchlist(current.id, name)).then((s) => {
              if (!s) return;
              queryClient.setQueryData<WatchlistSummary[]>(LISTS_KEY, (old) => old?.map((x) => (x.id === s.id ? s : x)));
              queryClient.setQueryData<WatchlistView>(listKey(s.id), (old) => (old ? { ...old, name: s.name } : old));
              setDialog(null);
            })
          }
        />
      )}
      <ConfirmDialog
        open={dialog === "delete" && current !== undefined}
        onOpenChange={(o) => !o && setDialog(null)}
        title="Delete watchlist?"
        tone="danger"
        description={`"${current?.name ?? ""}" and its instruments are removed. This cannot be undone.`}
        confirmLabel="Delete"
        busyLabel="Deleting"
        busy={busy}
        onConfirm={() => {
          if (!current) return;
          const id = current.id;
          void run("The watchlist was not deleted", () => deleteWatchlist(id)).then((rest) => {
            if (!rest) return;
            queryClient.setQueryData(LISTS_KEY, rest);
            queryClient.removeQueries({ queryKey: listKey(id) });
            setSelected(rest[0]?.id ?? null);
            setDialog(null);
          });
        }}
      />
      <ConfirmDialog
        open={removing !== null}
        onOpenChange={(o) => !o && setRemoving(null)}
        title="Remove instrument?"
        description={`${removing?.symbol ?? ""} ${removing?.exchange ?? ""} is removed from "${view?.name ?? ""}".`}
        confirmLabel="Remove"
        busyLabel="Removing"
        tone="danger"
        busy={busy}
        onConfirm={() => {
          const item = removing;
          setRemoving(null);
          if (item) actions.remove(item);
        }}
      />
    </PageFrame>
  );
}
