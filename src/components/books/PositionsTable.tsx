// Positions with live MTM: values from the last snapshot, overlaid with the
// latest books:mtm row for the same key (LTP, P&L, unrealised).

import { ChartAction, ChartSymbol, chartRowHandlers } from "@/components/books/ChartLaunch";
import { Count, Money, Pnl } from "@/components/common/Num";
import { EmptyState } from "@/components/common/States";
import { Table, TableBody, TableCell, TableFooter, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { formatSignedCount } from "@/lib/format";
import type { Mode, PositionRow } from "@/lib/types";
import { cn } from "@/lib/utils";
import { useMtm } from "@/stores/books";

export function usePositionsWithMtm(rows: PositionRow[], mode: Mode): PositionRow[] {
  const mtm = useMtm((s) => s.byMode[mode]);
  return rows.map((r) => {
    const m = mtm[r.key];
    if (!m) return r;
    return { ...r, ltpPaise: m.row.ltpPaise, pnlPaise: m.row.pnlPaise, unrealisedPaise: m.row.unrealisedPaise };
  });
}

export function PositionsTable({ rows, mode }: { rows: PositionRow[]; mode: Mode }) {
  const live = usePositionsWithMtm(rows, mode);
  if (live.length === 0) {
    return <EmptyState sentence={mode === "live" ? "No positions at Zerodha today." : "No paper positions yet."} />;
  }
  const sum = (f: (r: PositionRow) => number | undefined) => {
    let total = 0;
    for (const r of live) {
      const v = f(r);
      if (v === undefined) return undefined;
      total += v;
    }
    return total;
  };
  return (
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>Symbol</TableHead>
          <TableHead>Exchange</TableHead>
          <TableHead>Product</TableHead>
          <TableHead className="text-right">Net qty</TableHead>
          <TableHead className="text-right">Overnight</TableHead>
          <TableHead className="text-right">Buy qty</TableHead>
          <TableHead className="text-right">Buy avg</TableHead>
          <TableHead className="text-right">Sell qty</TableHead>
          <TableHead className="text-right">Sell avg</TableHead>
          <TableHead className="text-right">LTP</TableHead>
          <TableHead className="text-right">Multiplier</TableHead>
          <TableHead className="text-right">Realised (Rs)</TableHead>
          <TableHead className="text-right">Unrealised (Rs)</TableHead>
          <TableHead className="text-right">P&amp;L (Rs)</TableHead>
          <TableHead>Chart</TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {live.map((r) => (
          <TableRow key={r.key} className={cn(r.netQty === 0 && "text-muted-foreground")} {...chartRowHandlers(r)}>
            <TableCell className="font-medium">
              <ChartSymbol row={r} />
              {!r.symbolMapped && <span className="ml-1 text-xs text-muted-foreground">(Kite symbol)</span>}
            </TableCell>
            <TableCell>{r.exchange}</TableCell>
            <TableCell>{r.product}</TableCell>
            <TableCell className={cn("text-right font-medium tabular-nums", r.netQty > 0 ? "text-buy" : r.netQty < 0 ? "text-sell" : "")}>
              {formatSignedCount(r.netQty)}
            </TableCell>
            <TableCell className="text-right">
              <Count n={r.overnightQty} />
            </TableCell>
            <TableCell className="text-right">
              <Count n={r.buyQty} />
            </TableCell>
            <TableCell className="text-right">
              <Money paise={r.buyAvgPaise} missingReason="No buys" />
            </TableCell>
            <TableCell className="text-right">
              <Count n={r.sellQty} />
            </TableCell>
            <TableCell className="text-right">
              <Money paise={r.sellAvgPaise} missingReason="No sells" />
            </TableCell>
            <TableCell className="text-right">
              <Money paise={r.ltpPaise} missingReason="No price yet" />
            </TableCell>
            <TableCell className="text-right tabular-nums">
              {r.multiplierMissing ? (
                <span className="text-xs text-warning" title="The contract multiplier is not set; 1 is used.">
                  multiplier not set
                </span>
              ) : (
                <Count n={r.multiplier} />
              )}
            </TableCell>
            <TableCell className="text-right">
              <Pnl paise={r.realisedPaise} />
            </TableCell>
            <TableCell className="text-right">
              <Pnl paise={r.unrealisedPaise} />
            </TableCell>
            <TableCell className="text-right font-semibold">
              <Pnl paise={r.pnlPaise} />
            </TableCell>
            <TableCell>
              <ChartAction row={r} />
            </TableCell>
          </TableRow>
        ))}
      </TableBody>
      <TableFooter>
        <TableRow>
          <TableCell colSpan={11}>Total</TableCell>
          <TableCell className="text-right">
            <Pnl paise={sum((r) => r.realisedPaise)} missingReason="A row has no value" />
          </TableCell>
          <TableCell className="text-right">
            <Pnl paise={sum((r) => r.unrealisedPaise)} missingReason="A row has no value" />
          </TableCell>
          <TableCell className="text-right font-semibold">
            <Pnl paise={sum((r) => r.pnlPaise)} missingReason="A row has no value" />
          </TableCell>
          <TableCell />
        </TableRow>
      </TableFooter>
    </Table>
  );
}
