// Trading hours per exchange for the charts (spec section 3.7): market status
// in the bottom bar, preset ranges in sessions, pre-open shading, and the
// live builder's session filter. Holidays are not known: on an exchange
// holiday the status says open. Day numbers follow the library (1 is Sunday).

import { SessionCalendar } from "openalgo-charts";

import { IST_OFFSET_MS } from "@/lib/format";

const DAY_MS = 86_400_000;
const WEEKDAYS = "23456";

/** Day of month of the nth given weekday (0 Sunday) in a month (1-based month). */
function nthWeekday(year: number, month: number, weekday: number, n: number): number {
  const first = new Date(Date.UTC(year, month - 1, 1)).getUTCDay();
  return 1 + ((weekday - first + 7) % 7) + (n - 1) * 7;
}

/**
 * True when the United States is on standard time on this IST calendar date
 * ("YYYY-MM-DD"): from the first Sunday of November until the day before the
 * second Sunday of March. Same arithmetic as Rust clock::us_on_standard_time.
 */
export function usOnStandardTime(dateIst: string): boolean {
  const [y, m, d] = dateIst.split("-").map(Number);
  const day = Date.UTC(y, m - 1, d);
  const dstStart = Date.UTC(y, 2, nthWeekday(y, 3, 0, 2));
  const dstEnd = Date.UTC(y, 10, nthWeekday(y, 11, 0, 1));
  return !(day >= dstStart && day < dstEnd);
}

const pad2 = (n: number) => n.toString().padStart(2, "0");

function istDateString(ms: number): string {
  const d = new Date(ms + IST_OFFSET_MS);
  return `${d.getUTCFullYear()}-${pad2(d.getUTCMonth() + 1)}-${pad2(d.getUTCDate())}`;
}

/**
 * MCX late close: every weekday from three years before nowMs to one year
 * after on which the US is on standard time closes at 23:55 instead of 23:30.
 */
export function mcxExceptions(nowMs: number): Record<string, readonly string[]> {
  const out: Record<string, readonly string[]> = {};
  const start = nowMs - 3 * 366 * DAY_MS;
  const end = nowMs + 366 * DAY_MS;
  for (let t = start; t <= end; t += DAY_MS) {
    const weekday = new Date(t + IST_OFFSET_MS).getUTCDay();
    if (weekday === 0 || weekday === 6) continue;
    const date = istDateString(t);
    if (usOnStandardTime(date)) out[date] = ["0900-2355"];
  }
  return out;
}

interface CalendarRule {
  sessions: string[];
  preMarketMinutes?: number;
  mcx?: boolean;
}

function ruleFor(exchange: string): CalendarRule | null {
  switch (exchange.toUpperCase()) {
    case "NSE":
    case "BSE":
      return { sessions: [`0915-1530:${WEEKDAYS}`], preMarketMinutes: 15 };
    case "NFO":
    case "BFO":
    case "NSE_INDEX":
    case "BSE_INDEX":
      return { sessions: [`0915-1530:${WEEKDAYS}`] };
    case "MCX":
    case "MCX_INDEX":
      return { sessions: [`0900-2330:${WEEKDAYS}`], mcx: true };
    case "CDS":
    case "BCD":
      return { sessions: [`0900-1700:${WEEKDAYS}`] };
    default:
      return null;
  }
}

/** Builds a calendar for an exchange, or null when its hours are not known. */
export function buildCalendar(exchange: string, nowMs: number = Date.now()): SessionCalendar | null {
  const rule = ruleFor(exchange);
  if (!rule) return null;
  return new SessionCalendar({
    timezone: "Asia/Kolkata",
    sessions: rule.sessions,
    ...(rule.preMarketMinutes ? { preMarketMinutes: rule.preMarketMinutes } : {}),
    ...(rule.mcx ? { exceptions: mcxExceptions(nowMs) } : {}),
  });
}

const cache = new Map<string, SessionCalendar | null>();

/** One cached calendar per exchange per window; null for exchanges without known hours. */
export function calendarFor(exchange: string): SessionCalendar | null {
  const key = exchange.toUpperCase();
  if (!cache.has(key)) cache.set(key, buildCalendar(key));
  return cache.get(key) ?? null;
}

let fallback: SessionCalendar | null = null;

/**
 * The calendar derived intervals are bucketed on (spec section 3.0): the
 * exchange's own, or for an exchange without known hours a 09:15 to 15:30
 * IST weekday calendar.
 */
export function marketCalendarFor(exchange: string): SessionCalendar {
  const own = calendarFor(exchange);
  if (own) return own;
  fallback ??= new SessionCalendar({ timezone: "Asia/Kolkata", sessions: [`0915-1530:${WEEKDAYS}`] });
  return fallback;
}
