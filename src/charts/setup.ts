// One-time chart setup per window: the indicator and transform tiers register
// themselves on import (loadChartTiers), and our interval codes are registered
// here (spec sections 2.1 and 3.3). ensureChartSetup() is idempotent.
//
// The two tiers are loaded with import() so each becomes its own chunk; with
// static imports the chart chunk passes Vite's 1500 kB warning limit. A grid
// or a pop-out awaits loadChartTiers() before it is created, so the indicator
// picker and a restored layout see every built-in indicator.
//
// The built-in grammar reads a bare "M" as minutes, so the monthly code must
// be registered. Daily and weekly are registered so their engine buckets open
// at IST midnight and on Mondays instead of at the epoch. 1m to 1h use the
// built-in tokens.

import { isKnownInterval, registerInterval, resolveInterval, tryResolveInterval, type IntervalDescriptor } from "openalgo-charts";

/** 1970-01-01 00:00 IST in UTC seconds. */
const IST_EPOCH_MIDNIGHT_SEC = -19_800;
/** Monday 1970-01-05 00:00 IST in UTC seconds. */
const IST_FIRST_MONDAY_SEC = 325_800;

export const CHART_INTERVAL_DESCRIPTORS: readonly IntervalDescriptor[] = [
  { code: "1d", bucketing: { mode: "interval", seconds: 86_400, anchorSec: IST_EPOCH_MIDNIGHT_SEC } },
  { code: "1w", bucketing: { mode: "interval", seconds: 604_800, anchorSec: IST_FIRST_MONDAY_SEC } },
  { code: "1MO", bucketing: { mode: "calendar", unit: "month", timezone: "Asia/Kolkata" } },
];

let done = false;

function registered(d: IntervalDescriptor): boolean {
  if (!isKnownInterval(d.code)) return false;
  return JSON.stringify(resolveInterval(d.code).bucketing) === JSON.stringify(d.bucketing);
}

/** Registers our interval codes once per window. Safe to call again. */
export function ensureChartSetup(): void {
  if (done) return;
  for (const d of CHART_INTERVAL_DESCRIPTORS) {
    if (!registered(d)) registerInterval(d);
  }
  done = true;
}

/**
 * Registers a multi-month code ("3MO", "6MO") on first use as IST calendar
 * months, as 1MO is. Rust is_chart_interval_code accepts these, so a saved
 * layout or a pop-out may carry one. Other codes are left to the registry.
 */
export function ensureIntervalCode(code: string): void {
  ensureChartSetup();
  const m = /^([1-9][0-9]?)MO$/.exec(code);
  if (!m || tryResolveInterval(code) !== null) return;
  registerInterval({ code, bucketing: { mode: "calendar", unit: "month", count: Number(m[1]), timezone: "Asia/Kolkata" } });
}

let tiers: Promise<void> | null = null;

/**
 * Loads the indicator tier (the 113 built-in indicators) and the transform
 * tier (Heikin Ashi, Renko, range bars, line break, point and figure, Kagi)
 * once per window. A failed load is tried again on the next call.
 */
export function loadChartTiers(): Promise<void> {
  tiers ??= Promise.all([import("openalgo-charts/indicators"), import("openalgo-charts/transform")]).then(
    () => undefined,
    (e: unknown) => {
      tiers = null;
      throw e;
    },
  );
  return tiers;
}

ensureChartSetup();
