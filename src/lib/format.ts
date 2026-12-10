// Display formatting. Every money input is integer paise; nothing here does
// float arithmetic on money except the final chart conversion (rupeesFloat),
// which is display only.
//
// Rules (spec section 13): Indian digit grouping (1,00,00,000.00) done by hand
// on the integer string; P&L with an explicit + or - sign (zero shows 0.00
// without a sign); missing values show "--" (rendered in muted text by the
// caller, see components/common/Num.tsx), never 0; times HH:MM:SS in IST
// regardless of the OS time zone (IST is a fixed +05:30 with no DST); only
// plain hyphens, never en or em dashes.

import type { EpochMs, Paise } from "./types";

/** Text shown for a missing value. */
export const MISSING = "--";

/** IST offset from UTC in milliseconds (+05:30, no daylight saving). */
export const IST_OFFSET_MS = 330 * 60 * 1000;

function isMissing(v: number | null | undefined): v is null | undefined {
  return v === null || v === undefined || !Number.isFinite(v);
}

/** Groups a string of digits the Indian way: last three, then pairs. */
export function groupIndian(digits: string): string {
  if (digits.length <= 3) return digits;
  const last3 = digits.slice(-3);
  let rest = digits.slice(0, -3);
  const parts: string[] = [];
  while (rest.length > 2) {
    parts.unshift(rest.slice(-2));
    rest = rest.slice(0, -2);
  }
  if (rest.length > 0) parts.unshift(rest);
  return `${parts.join(",")},${last3}`;
}

/** Absolute paise as "1,23,456.78" without a sign. Uses BigInt so large values stay exact. */
function absPaiseText(paise: number): string {
  const big = BigInt(Math.trunc(paise));
  const abs = big < 0n ? -big : big;
  const rupees = abs / 100n;
  const rem = abs % 100n;
  return `${groupIndian(rupees.toString())}.${rem.toString().padStart(2, "0")}`;
}

/** 1234567890 paise gives "1,23,45,678.90". Negative values get a leading "-". Missing gives "--". */
export function formatPaise(paise: Paise | null | undefined): string {
  if (isMissing(paise)) return MISSING;
  const text = absPaiseText(paise);
  return paise < 0 ? `-${text}` : text;
}

/** Alias used for prices: same as formatPaise (Kite prices have two decimals). */
export function formatPrice(paise: Paise | null | undefined): string {
  return formatPaise(paise);
}

/** Like formatPaise with a leading "+" or "-" (zero has no sign). */
export function formatPnl(paise: Paise | null | undefined): string {
  if (isMissing(paise)) return MISSING;
  const text = absPaiseText(paise);
  if (paise > 0) return `+${text}`;
  if (paise < 0) return `-${text}`;
  return text;
}

/** Indian digit grouping for an integer quantity or count: 127375 gives "1,27,375". */
export function formatCount(n: number | null | undefined): string {
  if (isMissing(n)) return MISSING;
  const whole = Math.trunc(n);
  const text = groupIndian(Math.abs(whole).toString());
  return whole < 0 ? `-${text}` : text;
}

/** Signed integer count: +3, -2, 0. Used for net quantities. */
export function formatSignedCount(n: number | null | undefined): string {
  if (isMissing(n)) return MISSING;
  const text = formatCount(Math.abs(n));
  if (n > 0) return `+${text}`;
  if (n < 0) return `-${text}`;
  return text;
}

/** Percent with sign and two decimals: 1.234 gives "+1.23%". Zero gives "0.00%". */
export function formatPct(pct: number | null | undefined): string {
  if (isMissing(pct)) return MISSING;
  const rounded = Math.round(pct * 100);
  if (rounded === 0) return "0.00%";
  const abs = Math.abs(rounded);
  const text = `${groupIndian(Math.trunc(abs / 100).toString())}.${(abs % 100).toString().padStart(2, "0")}%`;
  return rounded > 0 ? `+${text}` : `-${text}`;
}

interface IstParts {
  year: number;
  month: number;
  day: number;
  hour: number;
  minute: number;
  second: number;
  /** 0 Sunday to 6 Saturday. */
  weekday: number;
}

/** Calendar parts of an instant in IST, independent of the OS time zone. */
export function istParts(ms: EpochMs): IstParts {
  const d = new Date(ms + IST_OFFSET_MS);
  return {
    year: d.getUTCFullYear(),
    month: d.getUTCMonth() + 1,
    day: d.getUTCDate(),
    hour: d.getUTCHours(),
    minute: d.getUTCMinutes(),
    second: d.getUTCSeconds(),
    weekday: d.getUTCDay(),
  };
}

const pad2 = (n: number) => n.toString().padStart(2, "0");

/** HH:MM:SS in IST. */
export function formatTimeIst(ms: EpochMs | null | undefined): string {
  if (isMissing(ms)) return MISSING;
  const p = istParts(ms);
  return `${pad2(p.hour)}:${pad2(p.minute)}:${pad2(p.second)}`;
}

/** HH:MM in IST. */
export function formatHmIst(ms: EpochMs | null | undefined): string {
  if (isMissing(ms)) return MISSING;
  const p = istParts(ms);
  return `${pad2(p.hour)}:${pad2(p.minute)}`;
}

/** YYYY-MM-DD in IST. */
export function formatDateIst(ms: EpochMs | null | undefined): string {
  if (isMissing(ms)) return MISSING;
  const p = istParts(ms);
  return `${p.year}-${pad2(p.month)}-${pad2(p.day)}`;
}

/** YYYY-MM-DD HH:MM:SS in IST. */
export function formatDateTimeIst(ms: EpochMs | null | undefined): string {
  if (isMissing(ms)) return MISSING;
  return `${formatDateIst(ms)} ${formatTimeIst(ms)}`;
}

/** UTC epoch ms of 00:00:00 IST on the IST calendar day that contains ms. */
export function istMidnightMs(ms: EpochMs): EpochMs {
  const p = istParts(ms);
  return Date.UTC(p.year, p.month - 1, p.day) - IST_OFFSET_MS;
}

/** Duration in ms as "850 ms", "12.4 s" or "2 min 05 s". */
export function formatDuration(ms: number | null | undefined): string {
  if (isMissing(ms)) return MISSING;
  if (ms < 1000) return `${Math.round(ms)} ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)} s`;
  const totalS = Math.round(ms / 1000);
  return `${Math.floor(totalS / 60)} min ${pad2(totalS % 60)} s`;
}

/** Byte count as "9.8 MB" or "512 KB". */
export function formatBytes(bytes: number | null | undefined): string {
  if (isMissing(bytes)) return MISSING;
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/**
 * Parses a rupee string typed by the user ("5123.4", "5,123.40") into paise,
 * or null when invalid. At most two decimals; negative values are invalid.
 */
export function parseRupeesToPaise(text: string): Paise | null {
  const t = text.trim().replace(/,/g, "");
  const m = /^(\d+)(?:\.(\d{0,2}))?$/.exec(t);
  if (!m) {
    const bare = /^\.(\d{1,2})$/.exec(t);
    if (!bare) return null;
    return Number.parseInt(bare[1].padEnd(2, "0"), 10);
  }
  const rupees = Number.parseInt(m[1], 10);
  const frac = m[2] ? Number.parseInt(m[2].padEnd(2, "0"), 10) : 0;
  const paise = rupees * 100 + frac;
  return Number.isSafeInteger(paise) ? paise : null;
}

/** Paise to a plain rupee string for input fields: 512340 gives "5123.40" (no grouping). */
export function paiseToInput(paise: Paise | null | undefined): string {
  if (isMissing(paise)) return "";
  const sign = paise < 0 ? "-" : "";
  const abs = Math.abs(Math.trunc(paise));
  return `${sign}${Math.trunc(abs / 100)}.${(abs % 100).toString().padStart(2, "0")}`;
}

/** Rupees as a float for chart libraries only (display, never arithmetic on money). */
export function rupeesFloat(paise: Paise): number {
  return paise / 100;
}

/** Rounds paise to a tick: nearest, down or up. A missing or zero tick returns the input. */
export function roundToTick(paise: Paise, tickPaise: Paise | null | undefined, how: "nearest" | "down" | "up" = "nearest"): Paise {
  if (!tickPaise || tickPaise <= 0) return paise;
  const q = paise / tickPaise;
  const n = how === "down" ? Math.floor(q) : how === "up" ? Math.ceil(q) : Math.round(q);
  return n * tickPaise;
}

/** True when paise is a whole multiple of the tick (a missing tick accepts anything). */
export function isTickMultiple(paise: Paise, tickPaise: Paise | null | undefined): boolean {
  if (!tickPaise || tickPaise <= 0) return true;
  return paise % tickPaise === 0;
}

/** Sign class helper: "profit", "loss" or "neutral" for a P&L value. Missing is neutral. */
export function pnlTone(paise: Paise | null | undefined): "profit" | "loss" | "neutral" {
  if (isMissing(paise) || paise === 0) return "neutral";
  return paise > 0 ? "profit" : "loss";
}

/** Text class for a P&L tone, using our token utilities. */
export function toneClass(tone: "profit" | "loss" | "neutral"): string {
  if (tone === "profit") return "text-profit";
  if (tone === "loss") return "text-loss";
  return "";
}

/** IST "YYYY-MM-DD HH:MM:SS" for an instant (get_history arguments). */
export function istArg(ms: EpochMs): string {
  return formatDateTimeIst(ms);
}
