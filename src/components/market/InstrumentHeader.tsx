// Dashboard instrument header: identity fields and "Change instrument".

import { useState } from "react";

import { Num } from "@/components/common/Num";
import { SymbolSearch } from "@/components/market/SymbolSearch";
import { Button } from "@/components/ui/button";
import { formatCount, formatPaise } from "@/lib/format";
import type { SymbolRow } from "@/lib/types";

function Field({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex flex-col gap-0.5">
      <span className="text-xs text-muted-foreground">{label}</span>
      <Num text={value} className="text-sm" />
    </div>
  );
}

export function InstrumentHeader({
  instrument,
  onChange,
  canSearch,
}: {
  instrument?: SymbolRow;
  onChange: (r: SymbolRow) => void;
  canSearch: boolean;
}) {
  const [searching, setSearching] = useState(false);
  return (
    <div className="flex flex-wrap items-end gap-x-8 gap-y-3 rounded-lg border bg-card px-4 py-3">
      <div className="flex flex-col gap-0.5">
        <span className="text-xs text-muted-foreground">Instrument</span>
        <span className="text-xl font-semibold">{instrument?.symbol ?? "--"}</span>
      </div>
      <Field label="Exchange" value={instrument?.exchange ?? "--"} />
      <Field label="Expiry" value={instrument?.expiry ?? "--"} />
      <Field label="Lot size" value={formatCount(instrument?.lotSize)} />
      <Field label="Tick size" value={formatPaise(instrument?.tickSizePaise)} />
      <Field label="Kite symbol" value={instrument ? `${instrument.brexchange}:${instrument.brsymbol}` : "--"} />
      <Field label="Token" value={instrument ? String(instrument.token) : "--"} />
      <div className="ml-auto flex min-w-96 flex-col items-end gap-2">
        {searching ? (
          <div className="flex w-full items-start gap-2">
            <SymbolSearch
              className="flex-1"
              autoFocus
              placeholder="Search a symbol to show on the dashboard"
              onSelect={(r) => {
                onChange(r);
                setSearching(false);
              }}
            />
            <Button variant="ghost" size="sm" onClick={() => setSearching(false)}>
              Close
            </Button>
          </div>
        ) : (
          <Button variant="outline" size="sm" disabled={!canSearch} onClick={() => setSearching(true)}>
            Change instrument
          </Button>
        )}
      </div>
    </div>
  );
}
