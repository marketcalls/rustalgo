// Event pipeline. Startup order (spec section 12): subscribe to every event
// first, then load the app snapshot, then let pages call get_book and
// get_latest_ticks. Events that arrive while a snapshot request is in flight
// are buffered; once the snapshot is applied, buffered and later events with
// seq <= snapshot.lastSeq are dropped. ui:resync runs the same snapshot load
// again and invalidates every book view. Nothing here polls.

import { getAppSnapshot, getChartWindowInit, getJournal, listenAll, mdReleaseWindowOwners, toAppError, type EventMeta } from "./ipc";
import { queryClient } from "./queryClient";
import type { AppError, ChartWindowView, PaperAccountView } from "./types";
import { emitTickBatch } from "./tickBus";
import { THEME_STORAGE_KEY } from "./utils";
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

/**
 * Follows the theme another window saves (the storage event fires only in the
 * other windows of the same origin, so nothing echoes). Returns the remover.
 */
export function startThemeSync(): () => void {
  const onStorage = (e: StorageEvent) => {
    if (e.key !== THEME_STORAGE_KEY) return;
    const theme = e.newValue === "dark" ? "dark" : "light";
    if (useApp.getState().theme !== theme) useApp.getState().adoptTheme(theme);
  };
  window.addEventListener("storage", onStorage);
  return () => window.removeEventListener("storage", onStorage);
}

/** Releases subscription owners a reloaded webview of this window may have left. */
async function releaseWindowOwners(): Promise<void> {
  try {
    await mdReleaseWindowOwners();
  } catch {
    // Nothing to release, or the backend is not ready: the next subscribe still works.
  }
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
      "md:ticks": gated((batch) => {
        useTicks.getState().apply(batch);
        emitTickBatch(batch);
      }),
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
  const stopTheme = startThemeSync();
  await loadSnapshot();
  await releaseWindowOwners();
  await loadJournal();
  return () => {
    stopTheme();
    unlisten();
  };
}

/** What a chart window's pipeline reports once it is running. */
export type ChartWindowStart = { ok: true; view: ChartWindowView } | { ok: false; error: AppError };

/**
 * The event pipeline of a pop-out chart window (spec section 5.3): listeners
 * first (session, instruments, feed status, ticks, alerts, resync) with the
 * same seq gating as the main window, then the snapshot, then the release of
 * owners a reloaded webview left, then what this window should show.
 */
export async function startChartWindowPipeline(): Promise<{ stop: () => void; start: ChartWindowStart }> {
  let unlisten: () => void = () => {};
  try {
    unlisten = await listenAll({
      "session:changed": gated((s) => useApp.getState().setSession(s)),
      "instruments:status": gated((s) => useApp.getState().setInstruments(s)),
      "md:status": gated((s) => useApp.getState().setMd(s)),
      "md:ticks": gated((batch) => {
        useTicks.getState().apply(batch);
        emitTickBatch(batch);
      }),
      "mode:changed": gated(({ mode }) => useApp.getState().setMode(mode)),
      alert: gated((a) => {
        toast(a.severity, a.title, a.detail);
      }),
      resync: () => {
        void loadSnapshot();
      },
    });
  } catch (e) {
    const message = e && typeof e === "object" && "message" in e ? String((e as { message: unknown }).message) : String(e);
    useApp.getState().setBootFailed(`Could not listen to app events: ${message}`);
  }
  const stopTheme = startThemeSync();
  await loadSnapshot();
  await releaseWindowOwners();
  let start: ChartWindowStart;
  try {
    start = { ok: true, view: await getChartWindowInit() };
  } catch (e) {
    start = { ok: false, error: toAppError(e) };
  }
  return {
    stop: () => {
      stopTheme();
      unlisten();
    },
    start,
  };
}

/** Loads the app snapshot again on request (the Retry button of the degraded banner). */
export function retrySnapshot(): Promise<void> {
  return resync();
}
