// Symbol search box with a result list. Typing arms one 250 ms debounce
// timer; when it fires, one search_symbols call runs. No polling.

import { useEffect, useRef, useState } from "react";

import { NativeSelect } from "@/components/common/NativeSelect";
import { Input } from "@/components/ui/input";
import { searchSymbols, toAppError } from "@/lib/ipc";
import type { SymbolRow } from "@/lib/types";
import { cn } from "@/lib/utils";
import { errorSentence } from "@/stores/toasts";

export const SEARCH_EXCHANGES = ["", "MCX", "NFO", "NSE", "BFO", "BSE", "CDS", "NCO", "NSE_INDEX", "BSE_INDEX", "MCX_INDEX"];
const DEBOUNCE_MS = 250;

/** Debounced search state shared by the dropdown and the Instruments page table. */
export function useSymbolSearch(query: string, exchange: string, limit = 50, enabled = true) {
  const [rows, setRows] = useState<SymbolRow[]>([]);
  const [error, setError] = useState<string | undefined>();
  const [busy, setBusy] = useState(false);
  const reqId = useRef(0);

  useEffect(() => {
    const q = query.trim();
    if (!enabled || q.length === 0) {
      reqId.current++;
      setRows([]);
      setError(undefined);
      setBusy(false);
      return;
    }
    const id = ++reqId.current;
    setBusy(true);
    const h = setTimeout(() => {
      searchSymbols(q, exchange || undefined, limit)
        .then((r) => {
          if (id !== reqId.current) return;
          setRows(r);
          setError(undefined);
        })
        .catch((e) => {
          if (id !== reqId.current) return;
          setRows([]);
          setError(errorSentence(toAppError(e)));
        })
        .finally(() => {
          if (id === reqId.current) setBusy(false);
        });
    }, DEBOUNCE_MS);
    return () => clearTimeout(h);
  }, [query, exchange, limit, enabled]);

  return { rows, error, busy };
}

interface SymbolSearchProps {
  onSelect: (row: SymbolRow) => void;
  placeholder?: string;
  disabled?: boolean;
  className?: string;
  autoFocus?: boolean;
  /** Only tradable rows are offered (order ticket). */
  tradableOnly?: boolean;
  /** Id of the search input, for an outside label. */
  id?: string;
}

export function SymbolSearch({ onSelect, placeholder, disabled, className, autoFocus, tradableOnly, id }: SymbolSearchProps) {
  const [query, setQuery] = useState("");
  const [exchange, setExchange] = useState("");
  const [open, setOpen] = useState(false);
  const { rows, error, busy } = useSymbolSearch(query, exchange, 20, open);
  const shown = tradableOnly ? rows.filter((r) => r.tradable) : rows;
  const box = useRef<HTMLDivElement>(null);

  function choose(r: SymbolRow) {
    onSelect(r);
    setQuery("");
    setOpen(false);
  }

  return (
    <div
      ref={box}
      className={cn("relative", className)}
      onBlur={(e) => {
        if (!box.current?.contains(e.relatedTarget as Node | null)) setOpen(false);
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") setOpen(false);
      }}
    >
      <div className="flex gap-2">
        <Input
          id={id}
          value={query}
          disabled={disabled}
          autoFocus={autoFocus}
          placeholder={placeholder ?? "Search symbol, name or token"}
          aria-label="Search symbol"
          onChange={(e) => {
            setQuery(e.target.value);
            setOpen(true);
          }}
          onFocus={() => setOpen(true)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && shown.length > 0) {
              e.preventDefault();
              choose(shown[0]);
            }
          }}
        />
        <NativeSelect
          className="w-32 shrink-0"
          aria-label="Exchange filter"
          value={exchange}
          disabled={disabled}
          onChange={(e) => setExchange(e.target.value)}
        >
          {SEARCH_EXCHANGES.map((x) => (
            <option key={x} value={x}>
              {x === "" ? "All" : x}
            </option>
          ))}
        </NativeSelect>
      </div>
      {open && query.trim().length > 0 && (
        <div className="absolute top-full right-0 left-0 z-40 mt-1 max-h-80 overflow-y-auto rounded-md border bg-popover p-1 shadow-lg">
          {busy && shown.length === 0 && <p className="px-2 py-1.5 text-xs text-muted-foreground">Searching</p>}
          {error && <p className="px-2 py-1.5 text-xs text-loss">{error}</p>}
          {!busy && !error && shown.length === 0 && (
            <p className="px-2 py-1.5 text-xs text-muted-foreground">
              {rows.length > 0 ? "Matches found, but none is tradable in Phase 1." : "No instrument matches this search."}
            </p>
          )}
          {shown.map((r) => (
            <button
              key={`${r.exchange}:${r.symbol}`}
              type="button"
              onClick={() => choose(r)}
              className="flex w-full items-center gap-3 rounded px-2 py-1.5 text-left text-sm outline-none hover:bg-accent focus-visible:bg-accent"
            >
              <span className="font-medium">{r.symbol}</span>
              <span className="text-xs text-muted-foreground">{r.exchange}</span>
              <span className="ml-auto truncate text-xs text-muted-foreground">
                {r.instrumentType}
                {r.expiry ? ` ${r.expiry}` : ""}
                {r.tradable ? "" : " (not tradable)"}
              </span>
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
