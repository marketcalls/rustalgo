// Books: TanStack Query cache keyed by (mode, view), filled by get_book on
// first use and replaced by books:snapshot events (setQueryData, newest
// version wins). Live MTM from books:mtm is kept in a small zustand overlay
// and merged into the positions table at render time.

import { useQuery } from "@tanstack/react-query";
import { create } from "zustand";

import { getBook } from "@/lib/ipc";
import { queryClient } from "@/lib/queryClient";
import type {
  BookSnapshot,
  BookSnapshotOf,
  BookView,
  Mode,
  MtmRow,
  MtmUpdate,
  OrderRow,
  OrderUpdateView,
} from "@/lib/types";

export const ALL_VIEWS: BookView[] = ["funds", "orders", "trades", "positions", "holdings"];

export function bookKey(mode: Mode, view: BookView) {
  return ["book", mode, view] as const;
}

/**
 * One-shot get_book for (mode, view); refetched only when an event invalidates
 * it. A books:snapshot event applied while the call was in flight may be newer
 * than the reply: the higher version wins, as in applyBookSnapshot.
 */
export function useBook<V extends BookView>(mode: Mode, view: V, enabled = true) {
  return useQuery<BookSnapshotOf<V>>({
    queryKey: bookKey(mode, view),
    queryFn: async () => {
      const s = await getBook(mode, view);
      const cur = queryClient.getQueryData<BookSnapshotOf<V>>(bookKey(mode, view));
      return cur && cur.version > s.version ? cur : s;
    },
    enabled,
  });
}

/** True when the view failed and there has never been a good read to show. */
export function neverLoaded(snap: { status: string; ageMs?: number }): boolean {
  return snap.status === "unavailable" && snap.ageMs === undefined;
}

/** Applies a books:snapshot event. An older version never replaces a newer one. */
export function applyBookSnapshot(snap: BookSnapshot): void {
  queryClient.setQueryData<BookSnapshot>(bookKey(snap.mode, snap.view), (prev) => {
    if (prev && prev.version > snap.version) return prev;
    return snap;
  });
  if (snap.view === "positions") useMtm.getState().pruneOlderThan(snap.mode, snap.asOfMs);
}

/**
 * Marks every book view for a reload: views on screen refetch now, the others
 * when they are opened next (refetchOnMount).
 */
export function invalidateAllBooks(): void {
  void queryClient.invalidateQueries({ queryKey: ["book"] });
}

/**
 * Folds an order:update into the cached orderbook so the row changes at once.
 * The backend follows with a books:snapshot that replaces it.
 */
export function foldOrderUpdate(u: OrderUpdateView): void {
  queryClient.setQueryData<BookSnapshot>(bookKey(u.mode, "orders"), (prev) => {
    if (!prev || prev.view !== "orders") return prev;
    const rows = prev.data as OrderRow[];
    const i = rows.findIndex((r) => r.orderId === u.orderId);
    if (i < 0) return prev;
    const row = rows[i];
    const filled = u.filledQuantity;
    const updated: OrderRow = {
      ...row,
      status: u.status,
      statusMessage: u.statusMessage ?? row.statusMessage,
      quantity: u.quantity,
      filledQuantity: filled,
      pendingQuantity: Math.max(0, u.quantity - filled),
      averagePricePaise: u.averagePricePaise ?? row.averagePricePaise,
      working: isWorkingStatus(u.status),
    };
    const next = rows.slice();
    next[i] = updated;
    return { ...prev, data: next };
  });
}

/** Modify and Cancel are offered for OPEN, TRIGGER PENDING and any status ending in PENDING. */
export function isWorkingStatus(status: string): boolean {
  const s = status.toUpperCase();
  return s === "OPEN" || s === "TRIGGER PENDING" || s.endsWith("PENDING");
}

interface MtmEntry {
  row: MtmRow;
  atMs: number;
}

interface MtmState {
  byMode: Record<Mode, Record<string, MtmEntry>>;
  apply: (u: MtmUpdate, atMs: number) => void;
  pruneOlderThan: (mode: Mode, asOfMs: number) => void;
  clear: () => void;
}

export const useMtm = create<MtmState>((set) => ({
  byMode: { live: {}, paper: {} },
  apply: (u, atMs) =>
    set((s) => {
      const cur = { ...s.byMode[u.mode] };
      for (const row of u.rows) cur[row.key] = { row, atMs };
      return { byMode: { ...s.byMode, [u.mode]: cur } };
    }),
  // A newer positions snapshot supersedes MTM values computed before it.
  pruneOlderThan: (mode, asOfMs) =>
    set((s) => {
      const cur: Record<string, MtmEntry> = {};
      for (const [k, v] of Object.entries(s.byMode[mode])) if (v.atMs > asOfMs) cur[k] = v;
      return { byMode: { ...s.byMode, [mode]: cur } };
    }),
  clear: () => set({ byMode: { live: {}, paper: {} } }),
}));
