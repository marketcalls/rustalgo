import { Count, Money, Pct, Pnl } from "@/components/common/Num";
import { EmptyState } from "@/components/common/States";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import type { HoldingRow, Mode } from "@/lib/types";

export const PAPER_HOLDINGS_EMPTY = "Paper holdings appear the day after a CNC buy fills.";

export function HoldingsTable({ rows, mode }: { rows: HoldingRow[]; mode: Mode }) {
  if (rows.length === 0) {
    return <EmptyState sentence={mode === "paper" ? PAPER_HOLDINGS_EMPTY : "No holdings in this Zerodha account."} />;
  }
  return (
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>Symbol</TableHead>
          <TableHead>Exchange</TableHead>
          <TableHead>ISIN</TableHead>
          <TableHead className="text-right">Qty</TableHead>
          <TableHead className="text-right">T1 qty</TableHead>
          <TableHead className="text-right">Avg cost</TableHead>
          <TableHead className="text-right">LTP</TableHead>
          <TableHead className="text-right">Invested (Rs)</TableHead>
          <TableHead className="text-right">Current (Rs)</TableHead>
          <TableHead className="text-right">P&amp;L (Rs)</TableHead>
          <TableHead className="text-right">Day change</TableHead>
          <TableHead className="text-right">Day %</TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {rows.map((h) => {
          const qty = h.quantity + h.t1Quantity;
          const invested = h.averagePricePaise * qty;
          const current = h.ltpPaise !== undefined ? h.ltpPaise * qty : undefined;
          return (
            <TableRow key={`${h.exchange}:${h.symbol}`}>
              <TableCell className="font-medium">
                {h.symbol}
                {!h.symbolMapped && <span className="ml-1 text-xs text-muted-foreground">(Kite symbol)</span>}
              </TableCell>
              <TableCell>{h.exchange}</TableCell>
              <TableCell className="font-mono text-xs">{h.isin ?? "--"}</TableCell>
              <TableCell className="text-right">
                <Count n={h.quantity} />
              </TableCell>
              <TableCell className="text-right">
                <Count n={h.t1Quantity} />
              </TableCell>
              <TableCell className="text-right">
                <Money paise={h.averagePricePaise} />
              </TableCell>
              <TableCell className="text-right">
                <Money paise={h.ltpPaise} missingReason="No price yet" />
              </TableCell>
              <TableCell className="text-right">
                <Money paise={invested} />
              </TableCell>
              <TableCell className="text-right">
                <Money paise={current} missingReason="No price yet" />
              </TableCell>
              <TableCell className="text-right font-semibold">
                <Pnl paise={h.pnlPaise} />
              </TableCell>
              <TableCell className="text-right">
                <Pnl paise={h.dayChangePaise} />
              </TableCell>
              <TableCell className="text-right">
                <Pct pct={h.dayChangePct} />
              </TableCell>
            </TableRow>
          );
        })}
      </TableBody>
    </Table>
  );
}
