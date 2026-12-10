// Activity journal: newest first, deduplicated by journal seq. Loaded once
// with get_journal after the event listeners are in place, then extended by
// journal:appended events and by "Load older" (beforeSeq).

import { create } from "zustand";

import type { JournalEntry } from "@/lib/types";

// Live appends keep at most this many entries (or the current count, when the
// user loaded more with "Load older"). An explicit older page is never trimmed
// away, otherwise "Load older" would stop working past this size.
const MAX_KEPT = 2000;

interface JournalState {
  entries: JournalEntry[];
  loaded: boolean;
  loadError?: string;
  /** True when get_journal returned fewer rows than asked, so nothing older exists. */
  reachedStart: boolean;
  append: (e: JournalEntry) => void;
  merge: (list: JournalEntry[], opts?: { older?: boolean; requested?: number }) => void;
  setLoadError: (m: string | undefined) => void;
}

function sortDesc(list: JournalEntry[]): JournalEntry[] {
  return list.sort((a, b) => b.seq - a.seq);
}

export const useJournal = create<JournalState>((set) => ({
  entries: [],
  loaded: false,
  reachedStart: false,
  append: (e) =>
    set((s) => {
      if (s.entries.some((x) => x.seq === e.seq)) return s;
      const next = [e, ...s.entries];
      if (next.length > 1 && next[1].seq > e.seq) sortDesc(next);
      return { entries: next.slice(0, Math.max(MAX_KEPT, s.entries.length)) };
    }),
  merge: (list, opts) =>
    set((s) => {
      const bySeq = new Map<number, JournalEntry>();
      for (const e of s.entries) bySeq.set(e.seq, e);
      for (const e of list) bySeq.set(e.seq, e);
      const reachedStart =
        opts?.older && opts.requested !== undefined ? list.length < opts.requested : s.reachedStart;
      const all = sortDesc([...bySeq.values()]);
      return {
        entries: opts?.older ? all : all.slice(0, Math.max(MAX_KEPT, s.entries.length)),
        loaded: true,
        loadError: undefined,
        reachedStart,
      };
    }),
  setLoadError: (loadError) => set({ loadError, loaded: true }),
}));
