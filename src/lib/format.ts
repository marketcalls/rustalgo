// Display formatting (owner: AGENT UI). Stub signatures from the foundation;
// AGENT UI implements the bodies.
//
// Rules (spec section 13): input money is integer paise; Indian digit grouping
// (1,00,00,000.00) done by hand; P&L with an explicit + or - sign (zero shows
// 0.00 without a sign); missing values show "--" (rendered in muted text by the
// caller), never 0; times HH:MM:SS in IST regardless of the OS time zone; only
// plain hyphens, never en or em dashes.

import type { EpochMs, Paise } from "./types";

/** Text shown for a missing value. */
export const MISSING = "--";

function notImplemented(name: string): never {
  throw new Error(`format.${name} is not implemented yet`);
}

/** 1234567890 paise gives "1,23,45,678.90". Missing gives "--". */
export function formatPaise(paise: Paise | null | undefined): string {
  void paise;
  return notImplemented("formatPaise");
}

/** Like formatPaise with a leading "+" or "-" (zero has no sign). */
export function formatPnl(paise: Paise | null | undefined): string {
  void paise;
  return notImplemented("formatPnl");
}

/** Indian digit grouping for an integer quantity or count: 127375 gives "1,27,375". */
export function formatCount(n: number | null | undefined): string {
  void n;
  return notImplemented("formatCount");
}

/** Percent with sign and two decimals: 1.234 gives "+1.23%". */
export function formatPct(pct: number | null | undefined): string {
  void pct;
  return notImplemented("formatPct");
}

/** HH:MM:SS in IST. */
export function formatTimeIst(ms: EpochMs | null | undefined): string {
  void ms;
  return notImplemented("formatTimeIst");
}

/** YYYY-MM-DD HH:MM:SS in IST. */
export function formatDateTimeIst(ms: EpochMs | null | undefined): string {
  void ms;
  return notImplemented("formatDateTimeIst");
}

/** Parses a rupee string typed by the user ("5123.4") into paise, or null when invalid. */
export function parseRupeesToPaise(text: string): Paise | null {
  void text;
  return notImplemented("parseRupeesToPaise");
}

/** Sign class helper: "profit", "loss" or "neutral" for a P&L value. */
export function pnlTone(paise: Paise | null | undefined): "profit" | "loss" | "neutral" {
  void paise;
  return notImplemented("pnlTone");
}
