// Looks up one instrument by (exchange, symbol) through search_symbols and
// an exact match (there is no single-instrument command). Cached per
// instrument and per master contract load; fetched once, never polled.

import { useQuery } from "@tanstack/react-query";

import { searchSymbols } from "@/lib/ipc";
import type { SymbolRow } from "@/lib/types";
import { instrumentsReady, useApp } from "@/stores/app";

export async function lookupInstrument(symbol: string, exchange: string): Promise<SymbolRow | null> {
  const rows = await searchSymbols(symbol, exchange, 20);
  return rows.find((r) => r.symbol === symbol && r.exchange === exchange) ?? null;
}

export function useInstrument(symbol: string | undefined, exchange: string | undefined) {
  const instruments = useApp((s) => s.instruments);
  const ready = instrumentsReady(instruments);
  return useQuery({
    queryKey: ["instrument", exchange, symbol, instruments.lastSuccessAtMs],
    queryFn: () => lookupInstrument(symbol ?? "", exchange ?? ""),
    enabled: ready && !!symbol && !!exchange,
  });
}
