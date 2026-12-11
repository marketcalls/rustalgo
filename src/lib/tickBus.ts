// The md:ticks batches of this window, handed on as they arrive (no copy, no
// timer). The event pipeline emits every gated batch here after the tick
// store has applied it; the chart live hub listens. Kept free of chart code
// so the main bundle does not load the chart library.

import type { TickView } from "./types";

type TickBatchListener = (batch: readonly TickView[]) => void;

const listeners = new Set<TickBatchListener>();

/** Listens to every md:ticks batch of this window. Returns the remover. */
export function onTickBatch(listener: TickBatchListener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** Called by the event pipeline for each md:ticks batch. */
export function emitTickBatch(batch: readonly TickView[]): void {
  if (batch.length === 0) return;
  for (const l of [...listeners]) {
    try {
      l(batch);
    } catch {
      // One chart cannot stop the others from receiving ticks.
    }
  }
}
