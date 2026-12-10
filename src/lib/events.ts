// Event pipeline. Startup order (spec section 12): subscribe to every event
// first, then load the app snapshot, then let pages call get_book and
// get_latest_ticks. Events that arrive while a snapshot request is in flight
// are buffered; once the snapshot is applied, buffered and later events with
// seq <= snapshot.lastSeq are dropped. ui:resync runs the same snapshot load
// again and invalidates every book view. Nothing here polls.

import { getAppSnapshot, getJournal, listenAll, type EventMeta } from "./ipc";
import { queryClient } from "./queryClient";
import type { PaperAccountView } from "./types";
import { useApp } from "@/stores/app";
import { applyBookSnapshot, foldOrderUpdate, invalidateAllBooks, useMtm } from "@/stores/books";
import { useJournal } from "@/stores/journal";
import { useTicks } from "@/stores/ticks";
import { toast } from "@/stores/toasts";

export const JOURNAL_PAGE = 200;
export const PAPER_ACCOUNT_KEY = ["paperAccount"] as const;

let buffer: { seq: number; run: () => void }[] | null = null;

function gated<T>(fn: (payload: T, meta: EventMeta) => void) {
  return (payload: T, meta: EventMeta) => {
    if (buffer) {
      buffer.push({ seq: meta.seq, run: () => fn(payload, meta) });
      return;
    }
    if (meta.seq <= useApp.getState().lastSeq) return;
    fn(payload, meta);
  };
}

async function loadSnapshot(): Promise<void> {
  buffer = [];
  try {
    const snap = await getAppSnapshot();
    useApp.getState().applySnapshot(snap);
  } catch (e) {
    const message = e && typeof e === "object" && "message" in e ? String((e as { message: unknown }).message) : String(e);
    useApp.getState().setBootFailed(message);
  } finally {
    const pending = buffer ?? [];
    buffer = null;
    const lastSeq = useApp.getState().lastSeq;
    for (const item of pending) if (item.seq > lastSeq) item.run();
  }
}

export async function loadJournal(): Promise<void> {
  try {
    const list = await getJournal(JOURNAL_PAGE);
    useJournal.getState().merge(list, { older: true, requested: JOURNAL_PAGE });
  } catch (e) {
    const message = e && typeof e === "object" && "message" in e ? String((e as { message: unknown }).message) : String(e);
    useJournal.getState().setLoadError(message);
  }
}

async function resync(): Promise<void> {
  await loadSnapshot();
  invalidateAllBooks();
  void queryClient.invalidateQueries({ queryKey: PAPER_ACCOUNT_KEY });
  await loadJournal();
}

/** Starts the pipeline. Returns the function that removes every listener. */
export async function startEventPipeline(): Promise<() => void> {
  let unlisten: () => void = () => {};
  try {
    unlisten = await listenAll({
      "session:changed": gated((s) => {
        const prev = useApp.getState().session;
        useApp.getState().setSession(s);
        // Views that failed while logged out load again once the session is active.
        if (s.state === "active" && (prev.state !== "active" || prev.generation !== s.generation)) {
          invalidateAllBooks();
        }
      }),
      "instruments:status": gated((s) => useApp.getState().setInstruments(s)),
      "md:status": gated((s) => useApp.getState().setMd(s)),
      "md:ticks": gated((batch) => useTicks.getState().apply(batch)),
      "mode:changed": gated(({ mode }) => {
        const app = useApp.getState();
        if (app.mode !== mode) {
          app.setMode(mode);
          invalidateAllBooks();
        }
      }),
      "books:snapshot": gated((snap) => {
        applyBookSnapshot(snap);
        if (snap.view === "funds" && snap.mode === "paper" && snap.data.paper) {
          queryClient.setQueryData<PaperAccountView>(PAPER_ACCOUNT_KEY, snap.data.paper);
        }
      }),
      "books:mtm": gated((u, meta) => useMtm.getState().apply(u, meta.atMs)),
      "order:update": gated((u) => foldOrderUpdate(u)),
      alert: gated((a) => {
        toast(a.severity, a.title, a.detail);
      }),
      "journal:appended": gated((e) => useJournal.getState().append(e)),
      resync: () => {
        void resync();
      },
    });
  } catch (e) {
    const message = e && typeof e === "object" && "message" in e ? String((e as { message: unknown }).message) : String(e);
    useApp.getState().setBootFailed(`Could not listen to app events: ${message}`);
    return unlisten;
  }
  await loadSnapshot();
  await loadJournal();
  return unlisten;
}

/** Loads the app snapshot again on request (the Retry button of the degraded banner). */
export function retrySnapshot(): Promise<void> {
  return resync();
}
