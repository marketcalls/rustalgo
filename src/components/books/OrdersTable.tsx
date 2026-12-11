// Orderbook table with Modify and Cancel on working orders. In LIVE both
// actions confirm; in PAPER cancel is immediate and modify opens the dialog.
// Cover orders (variety co) are not handled in Phase 1: they show no actions
// and a short note instead (manage them in Kite).

import { useState } from "react";

import { ChartAction, ChartSymbol, chartRowHandlers } from "@/components/books/ChartLaunch";
import { OrderStatusChip, SideText } from "@/components/common/Chip";
import { Count, Money, Num } from "@/components/common/Num";
import { EmptyState } from "@/components/common/States";
import { ConfirmDialog, SummaryList } from "@/components/orders/ConfirmDialog";
import { ModifyOrderDialog } from "@/components/orders/ModifyOrderDialog";
import { Button } from "@/components/ui/button";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { formatCount, formatPaise, formatTimeIst } from "@/lib/format";
import { cancelOrder, toAppError } from "@/lib/ipc";
import { toastPlaceResult } from "@/lib/orderResult";
import type { Mode, OrderRow } from "@/lib/types";
import { useApp } from "@/stores/app";
import { isWorkingStatus } from "@/stores/books";
import { toast, toastError } from "@/stores/toasts";

export function OrdersTable({ rows, mode, compact }: { rows: OrderRow[]; mode: Mode; compact?: boolean }) {
  const [modifying, setModifying] = useState<OrderRow | null>(null);
  const [cancelling, setCancelling] = useState<OrderRow | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);

  async function doCancel(row: OrderRow) {
    if (useApp.getState().mode !== mode) {
      toast("warning", "Cancellation not sent", "The mode changed. Check the Orders page again.");
      setCancelling(null);
      return;
    }
    setBusyId(row.orderId);
    try {
      const r = await cancelOrder(mode, row.orderId);
      toastPlaceResult("cancel", mode, r);
    } catch (err) {
      toastError("The order was not cancelled", toAppError(err));
    } finally {
      setBusyId(null);
      setCancelling(null);
    }
  }

  if (rows.length === 0) {
    return (
      <EmptyState
        sentence={
          mode === "live" ? "No orders at Zerodha today." : "No paper orders yet. Place one from the Dashboard order ticket."
        }
      />
    );
  }

  const sorted = [...rows].sort((a, b) => (b.orderTimeMs ?? 0) - (a.orderTimeMs ?? 0));

  return (
    <>
      <Table>
        <TableHeader>
          <TableRow>
            <TableHead>Time</TableHead>
            <TableHead>Symbol</TableHead>
            {!compact && <TableHead>Exchange</TableHead>}
            <TableHead>Side</TableHead>
            <TableHead>Type</TableHead>
            <TableHead>Product</TableHead>
            <TableHead className="text-right">Qty</TableHead>
            <TableHead className="text-right">Filled</TableHead>
            <TableHead className="text-right">Price</TableHead>
            <TableHead className="text-right">Trigger</TableHead>
            <TableHead className="text-right">Avg</TableHead>
            <TableHead>Status</TableHead>
            {!compact && <TableHead>Message</TableHead>}
            <TableHead>Order id</TableHead>
            {!compact && <TableHead>Tag</TableHead>}
            <TableHead>Actions</TableHead>
          </TableRow>
        </TableHeader>
        <TableBody>
          {sorted.map((r) => {
            const working = r.working || isWorkingStatus(r.status);
            return (
              <TableRow key={r.orderId} {...chartRowHandlers(r)}>
                <TableCell className="tabular-nums">
                  <Num text={formatTimeIst(r.orderTimeMs)} />
                </TableCell>
                <TableCell className="font-medium">
                  <ChartSymbol row={r} />
                  {!r.symbolMapped && (
                    <span className="ml-1 text-xs text-muted-foreground" title="Not found in the master contract">
                      (Kite symbol)
                    </span>
                  )}
                </TableCell>
                {!compact && <TableCell>{r.exchange}</TableCell>}
                <TableCell>
                  <SideText action={r.action} />
                </TableCell>
                <TableCell>{r.priceType}</TableCell>
                <TableCell>{r.product}</TableCell>
                <TableCell className="text-right">
                  <Count n={r.quantity} />
                </TableCell>
                <TableCell className="text-right">
                  <Count n={r.filledQuantity} />
                </TableCell>
                <TableCell className="text-right">
                  <Money paise={r.pricePaise || undefined} missingReason="Market order" />
                </TableCell>
                <TableCell className="text-right">
                  <Money paise={r.triggerPricePaise || undefined} missingReason="No trigger" />
                </TableCell>
                <TableCell className="text-right">
                  <Money paise={r.averagePricePaise || undefined} missingReason="Not filled" />
                </TableCell>
                <TableCell>
                  <OrderStatusChip status={r.status} />
                </TableCell>
                {!compact && (
                  <TableCell className="max-w-64 truncate text-xs text-muted-foreground" title={r.statusMessage}>
                    {r.statusMessage ?? "--"}
                  </TableCell>
                )}
                <TableCell className="font-mono text-xs">{r.orderId}</TableCell>
                {!compact && (
                  <TableCell className="font-mono text-xs">
                    {r.tag ?? "--"}
                    {r.appOrder && <span className="ml-1 font-sans text-muted-foreground">(App)</span>}
                  </TableCell>
                )}
                <TableCell>
                  <div className="flex items-center gap-1">
                    <ChartAction row={r} />
                    {working && r.variety === "co" ? (
                      <span className="text-xs text-muted-foreground">Cover order: manage it in Kite</span>
                    ) : working ? (
                      <div className="flex gap-1">
                        <Button size="sm" variant="outline" className="h-7" disabled={busyId === r.orderId} onClick={() => setModifying(r)}>
                          Modify
                        </Button>
                        <Button
                          size="sm"
                          variant="outline"
                          className="h-7 text-loss"
                          disabled={busyId === r.orderId}
                          onClick={() => (mode === "live" ? setCancelling(r) : void doCancel(r))}
                        >
                          {busyId === r.orderId ? "Cancelling" : "Cancel"}
                        </Button>
                      </div>
                    ) : null}
                  </div>
                </TableCell>
              </TableRow>
            );
          })}
        </TableBody>
      </Table>

      {modifying && <ModifyOrderDialog row={modifying} mode={mode} onClose={() => setModifying(null)} />}

      <ConfirmDialog
        open={cancelling !== null}
        onOpenChange={(o) => !o && setCancelling(null)}
        title="Cancel LIVE order?"
        tone="live"
        description="LIVE: this sends a real cancellation to Zerodha."
        confirmLabel="Cancel LIVE order"
        busyLabel="Cancelling"
        busy={busyId !== null}
        onConfirm={() => cancelling && void doCancel(cancelling)}
      >
        {cancelling && (
          <SummaryList
            rows={[
              ["Order id", cancelling.orderId],
              ["Symbol", `${cancelling.symbol} (${cancelling.exchange})`],
              ["Side", cancelling.action],
              ["Quantity", formatCount(cancelling.quantity)],
              ["Pending", formatCount(cancelling.pendingQuantity)],
              ["Price", cancelling.pricePaise ? formatPaise(cancelling.pricePaise) : "Market"],
            ]}
          />
        )}
      </ConfirmDialog>
    </>
  );
}
