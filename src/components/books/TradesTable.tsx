import { SideText } from "@/components/common/Chip";
import { Count, Money, Num } from "@/components/common/Num";
import { EmptyState } from "@/components/common/States";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { formatTimeIst } from "@/lib/format";
import type { Mode, TradeRow } from "@/lib/types";

export function TradesTable({ rows, mode }: { rows: TradeRow[]; mode: Mode }) {
  if (rows.length === 0) {
    return <EmptyState sentence={mode === "live" ? "No trades at Zerodha today." : "No paper trades yet."} />;
  }
  const sorted = [...rows].sort((a, b) => (b.filledAtMs ?? 0) - (a.filledAtMs ?? 0));
  return (
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>Time</TableHead>
          <TableHead>Symbol</TableHead>
          <TableHead>Exchange</TableHead>
          <TableHead>Product</TableHead>
          <TableHead>Side</TableHead>
          <TableHead className="text-right">Qty</TableHead>
          <TableHead className="text-right">Price (Rs)</TableHead>
          <TableHead className="text-right">Value (Rs)</TableHead>
          <TableHead>Order id</TableHead>
          <TableHead>Trade id</TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {sorted.map((t) => (
          <TableRow key={`${t.orderId}:${t.tradeId}`}>
            <TableCell>
              <Num text={formatTimeIst(t.filledAtMs)} />
            </TableCell>
            <TableCell className="font-medium">
              {t.symbol}
              {!t.symbolMapped && <span className="ml-1 text-xs text-muted-foreground">(Kite symbol)</span>}
            </TableCell>
            <TableCell>{t.exchange}</TableCell>
            <TableCell>{t.product}</TableCell>
            <TableCell>
              <SideText action={t.action} />
            </TableCell>
            <TableCell className="text-right">
              <Count n={t.quantity} />
            </TableCell>
            <TableCell className="text-right">
              <Money paise={t.pricePaise} />
            </TableCell>
            <TableCell className="text-right" title="Price times quantity (multiplier not applied)">
              <Money paise={t.pricePaise * t.quantity} />
            </TableCell>
            <TableCell className="font-mono text-xs">{t.orderId}</TableCell>
            <TableCell className="font-mono text-xs">{t.tradeId}</TableCell>
          </TableRow>
        ))}
      </TableBody>
    </Table>
  );
}
