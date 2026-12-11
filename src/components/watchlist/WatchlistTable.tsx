// Watchlist rows with live LTP, change and change % (spec section 5.8).
// Text actions only. A click on the symbol, the "Chart" action, Enter or a
// double-click on the row loads the instrument in the active chart; "Pop
// out" opens it in its own chart window.

import { Count, Missing, Num, Pct, Pnl } from "@/components/common/Num";
import { Button } from "@/components/ui/button";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { formatPaise, formatTimeIst } from "@/lib/format";
import type { WatchlistItemView } from "@/lib/types";
import { cn } from "@/lib/utils";
import { useTick } from "@/stores/ticks";

export interface WatchlistRowActions {
  chart: (item: WatchlistItemView) => void;
  popOut: (item: WatchlistItemView) => void;
  move: (item: WatchlistItemView, dir: -1 | 1) => void;
  remove: (item: WatchlistItemView) => void;
  /** Asks before removing (the Delete key). */
  askRemove: (item: WatchlistItemView) => void;
}

const UNRESOLVED_TITLE = "This instrument is not in the current master contract.";

function inButton(target: EventTarget | null): boolean {
  return target instanceof Element && target.closest("button") !== null;
}

function Row({
  item,
  index,
  count,
  busy,
  actions,
}: {
  item: WatchlistItemView;
  index: number;
  count: number;
  busy: boolean;
  actions: WatchlistRowActions;
}) {
  const tick = useTick(item.resolved ? { symbol: item.symbol, exchange: item.exchange } : undefined);
  const stale = tick?.stale ?? false;
  return (
    <TableRow
      tabIndex={0}
      data-item-id={item.id}
      aria-label={`${item.symbol} ${item.exchange}`}
      className={cn("outline-none focus-visible:bg-accent/60", item.resolved && "cursor-default")}
      onDoubleClick={(e) => {
        if (item.resolved && !inButton(e.target)) actions.chart(item);
      }}
      onKeyDown={(e) => {
        if (e.target !== e.currentTarget) return;
        if (e.key === "Enter" && item.resolved) {
          e.preventDefault();
          actions.chart(item);
        } else if (e.altKey && e.key === "ArrowUp") {
          e.preventDefault();
          actions.move(item, -1);
        } else if (e.altKey && e.key === "ArrowDown") {
          e.preventDefault();
          actions.move(item, 1);
        } else if (e.key === "Delete") {
          e.preventDefault();
          actions.askRemove(item);
        }
      }}
    >
      <TableCell className="font-medium">
        {item.resolved ? (
          <button
            type="button"
            className="rounded-sm text-left underline-offset-2 outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
            onClick={() => actions.chart(item)}
          >
            {item.symbol}
          </button>
        ) : (
          <span title={UNRESOLVED_TITLE}>{item.symbol}</span>
        )}
      </TableCell>
      <TableCell>{item.exchange}</TableCell>
      <TableCell className="text-right">
        {!item.resolved ? (
          <span className="text-xs text-muted-foreground">Not in the master contract (expired?)</span>
        ) : (
          <Num
            text={formatPaise(tick?.ltpPaise)}
            className={cn("font-medium", stale && "text-muted-foreground")}
            {...(stale ? { title: "No tick for 10 s" } : {})}
            missingReason="No price yet"
          />
        )}
      </TableCell>
      <TableCell className="text-right">
        <Pnl paise={tick?.changePaise} missingReason="No change yet" />
      </TableCell>
      <TableCell className="text-right">
        <Pct pct={tick?.changePct} />
      </TableCell>
      <TableCell className="text-right">
        <Count n={tick?.volume} missingReason="No volume" />
      </TableCell>
      <TableCell className="text-right">
        {tick ? (
          <Num
            text={formatTimeIst(tick.receivedAtMs)}
            className={cn(stale && "text-muted-foreground")}
            {...(stale ? { title: "No tick for 10 s" } : {})}
          />
        ) : (
          <Missing reason="No tick yet" />
        )}
      </TableCell>
      <TableCell>
        <div className="flex gap-1">
          <span className="inline-flex gap-1" title={item.resolved ? undefined : UNRESOLVED_TITLE}>
            <Button
              size="sm"
              variant="outline"
              className="h-7"
              disabled={!item.resolved}
              aria-label={`Chart ${item.symbol}`}
              title={item.resolved ? "Show in the active chart" : undefined}
              onClick={() => actions.chart(item)}
            >
              Chart
            </Button>
            <Button
              size="sm"
              variant="outline"
              className="h-7"
              disabled={!item.resolved}
              aria-label={`Pop out ${item.symbol}`}
              title={item.resolved ? "Open in a chart window" : undefined}
              onClick={() => actions.popOut(item)}
            >
              Pop out
            </Button>
          </span>
          <Button size="sm" variant="ghost" className="h-7" disabled={busy || index === 0} aria-label={`Move ${item.symbol} up`} onClick={() => actions.move(item, -1)}>
            Up
          </Button>
          <Button
            size="sm"
            variant="ghost"
            className="h-7"
            disabled={busy || index === count - 1}
            aria-label={`Move ${item.symbol} down`}
            onClick={() => actions.move(item, 1)}
          >
            Down
          </Button>
          <Button
            size="sm"
            variant="ghost"
            className="h-7 text-loss"
            disabled={busy}
            aria-label={`Remove ${item.symbol}`}
            onClick={() => actions.remove(item)}
          >
            Remove
          </Button>
        </div>
      </TableCell>
    </TableRow>
  );
}

export function WatchlistTable({ items, busy, actions }: { items: WatchlistItemView[]; busy: boolean; actions: WatchlistRowActions }) {
  return (
    <Table>
      <TableHeader>
        <TableRow>
          <TableHead>Symbol</TableHead>
          <TableHead>Exchange</TableHead>
          <TableHead className="text-right">LTP</TableHead>
          <TableHead className="text-right">Change</TableHead>
          <TableHead className="text-right">Change %</TableHead>
          <TableHead className="text-right">Volume</TableHead>
          <TableHead className="text-right">Last tick</TableHead>
          <TableHead>Actions</TableHead>
        </TableRow>
      </TableHeader>
      <TableBody>
        {items.map((item, i) => (
          <Row key={item.id} item={item} index={i} count={items.length} busy={busy} actions={actions} />
        ))}
      </TableBody>
    </Table>
  );
}
