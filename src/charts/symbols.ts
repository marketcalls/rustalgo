// Symbol search rows (OpenAlgo symbols from the Rust index) mapped to the
// chart library's SymbolMatch (spec section 3.2).

import type { SymbolMatch } from "openalgo-charts";

import type { SymbolRow } from "@/lib/types";

const MONTHS = ["JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC"];

/** "2026-12-18" gives "18 DEC 2026". Anything else is returned as it is. */
export function formatExpiry(iso: string): string {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso);
  if (!m) return iso;
  const month = MONTHS[Number(m[2]) - 1];
  return month ? `${m[3]} ${month} ${m[1]}` : iso;
}

export function assetClassOf(row: SymbolRow): string {
  if (row.exchange.toUpperCase().endsWith("_INDEX")) return "Index";
  const t = row.instrumentType.toUpperCase();
  if (t === "FUT") return "Futures";
  if (t === "CE" || t === "PE") return "Options";
  return "Equity";
}

export function symbolMatch(row: SymbolRow): SymbolMatch {
  const parts: string[] = [];
  if (row.name) parts.push(row.name);
  if (row.expiry) parts.push(formatExpiry(row.expiry));
  const t = row.instrumentType.toUpperCase();
  if (t === "CE" || t === "PE") {
    if (row.strikeText) parts.push(row.strikeText);
    parts.push(t);
  }
  const match: SymbolMatch = { symbol: row.symbol, exchange: row.exchange, assetClass: assetClassOf(row) };
  if (parts.length > 0) match.name = parts.join(" ");
  return match;
}
