// Latest tick per instrument, fed by md:ticks batches and the one-shot
// get_latest_ticks call. Each fresh tick arms one one-shot timer that marks
// the instrument stale 10 s after it was received unless a newer tick arrives
// first (an event-armed timer, not a poll).

import { create } from "zustand";

import type { InstrumentRef, TickView } from "@/lib/types";

export const STALE_AFTER_MS = 10_000;

export function instrumentKey(r: InstrumentRef): string {
  return `${r.exchange}:${r.symbol}`;
}

interface TickState {
  ticks: Record<string, TickView>;
  apply: (batch: TickView[]) => void;
  markStale: (key: string, receivedAtMs: number) => void;
}

const staleTimers = new Map<string, ReturnType<typeof setTimeout>>();

function armStaleTimer(key: string, tick: TickView) {
  const prev = staleTimers.get(key);
  if (prev) clearTimeout(prev);
  staleTimers.delete(key);
  if (tick.stale) return;
  const wait = Math.max(0, tick.receivedAtMs + STALE_AFTER_MS - Date.now());
  staleTimers.set(
    key,
    setTimeout(() => {
      staleTimers.delete(key);
      useTicks.getState().markStale(key, tick.receivedAtMs);
    }, wait),
  );
}

export const useTicks = create<TickState>((set) => ({
  ticks: {},
  apply: (batch) => {
    if (batch.length === 0) return;
    set((s) => {
      const next = { ...s.ticks };
      for (const t of batch) {
        const key = instrumentKey(t);
        const prev = next[key];
        // Keep the newer value when a late snapshot reply races a live batch.
        if (prev && prev.receivedAtMs > t.receivedAtMs) continue;
        next[key] = t;
        armStaleTimer(key, t);
      }
      return { ticks: next };
    });
  },
  markStale: (key, receivedAtMs) =>
    set((s) => {
      const t = s.ticks[key];
      if (!t || t.receivedAtMs !== receivedAtMs || t.stale) return s;
      return { ticks: { ...s.ticks, [key]: { ...t, stale: true } } };
    }),
}));

/** Latest tick for one instrument (undefined until the first value). */
export function useTick(ref: InstrumentRef | undefined): TickView | undefined {
  return useTicks((s) => (ref ? s.ticks[instrumentKey(ref)] : undefined));
}
