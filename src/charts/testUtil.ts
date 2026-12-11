// Test helpers for the chart modules (not imported by app code).

import type { TickView } from "@/lib/types";

/** UTC ms of a wall-clock time in IST. */
export function ist(y: number, mo: number, d: number, h = 0, mi = 0, s = 0): number {
  return Date.UTC(y, mo - 1, d, h, mi, s) - 330 * 60_000;
}

export function tick(p: Partial<TickView> & { ltpPaise: number; t: number }): TickView {
  const { t, ...rest } = p;
  return {
    symbol: "X",
    exchange: "NSE",
    token: 1,
    mode: "full",
    lastTradeTimeMs: t,
    receivedAtMs: t,
    stale: false,
    ...rest,
  };
}
