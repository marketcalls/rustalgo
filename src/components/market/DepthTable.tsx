// Five-level market depth: bids on the left, offers on the right, with CSS
// quantity bars scaled to the largest quantity shown, and totals.

import { Count, Money, Missing } from "@/components/common/Num";
import type { Level, TickView } from "@/lib/types";

const LEVELS = 5;

function pad(levels: Level[] | undefined): (Level | undefined)[] {
  const out: (Level | undefined)[] = (levels ?? []).slice(0, LEVELS);
  while (out.length < LEVELS) out.push(undefined);
  return out;
}

export function DepthTable({ tick }: { tick?: TickView }) {
  const bids = pad(tick?.depth?.buy);
  const asks = pad(tick?.depth?.sell);
  const maxQty = Math.max(1, ...bids.map((l) => l?.quantity ?? 0), ...asks.map((l) => l?.quantity ?? 0));
  const sum = (ls: (Level | undefined)[]) => ls.reduce((a, l) => a + (l?.quantity ?? 0), 0);
  const hasDepth = !!tick?.depth && (tick.depth.buy.length > 0 || tick.depth.sell.length > 0);

  return (
    <div className="rounded-lg border bg-card">
      <div className="flex items-center justify-between border-b px-3 py-2">
        <h2 className="text-sm font-semibold">Market depth</h2>
        {!hasDepth && <span className="text-xs text-muted-foreground">No depth yet (needs full mode ticks)</span>}
      </div>
      <table className="w-full text-sm">
        <thead>
          <tr className="text-xs text-muted-foreground">
            <th className="px-2 py-1.5 text-right font-medium">Orders</th>
            <th className="px-2 py-1.5 text-right font-medium">Bid qty</th>
            <th className="px-2 py-1.5 text-right font-medium text-buy">Bid</th>
            <th className="px-2 py-1.5 text-right font-medium text-sell">Offer</th>
            <th className="px-2 py-1.5 text-right font-medium">Offer qty</th>
            <th className="px-2 py-1.5 text-right font-medium">Orders</th>
          </tr>
        </thead>
        <tbody>
          {bids.map((b, i) => {
            const a = asks[i];
            return (
              <tr key={i} className="h-8 border-t">
                <td className="px-2 text-right tabular-nums">{b ? <Count n={b.orders} /> : <Missing />}</td>
                <td className="relative px-2 text-right tabular-nums">
                  {b && (
                    <span className="depth-bar right-0 bg-buy/15" style={{ width: `${(b.quantity / maxQty) * 100}%` }} />
                  )}
                  <span className="relative">{b ? <Count n={b.quantity} /> : <Missing />}</span>
                </td>
                <td className="px-2 text-right font-medium text-buy tabular-nums">
                  {b && b.pricePaise > 0 ? <Money paise={b.pricePaise} /> : <Missing />}
                </td>
                <td className="px-2 text-right font-medium text-sell tabular-nums">
                  {a && a.pricePaise > 0 ? <Money paise={a.pricePaise} /> : <Missing />}
                </td>
                <td className="relative px-2 text-right tabular-nums">
                  {a && (
                    <span className="depth-bar left-0 bg-sell/15" style={{ width: `${(a.quantity / maxQty) * 100}%` }} />
                  )}
                  <span className="relative">{a ? <Count n={a.quantity} /> : <Missing />}</span>
                </td>
                <td className="px-2 text-right tabular-nums">{a ? <Count n={a.orders} /> : <Missing />}</td>
              </tr>
            );
          })}
        </tbody>
        <tfoot>
          <tr className="h-8 border-t bg-muted/40 text-xs">
            <td className="px-2 text-muted-foreground">Total</td>
            <td className="px-2 text-right font-medium tabular-nums">{hasDepth ? <Count n={sum(bids)} /> : <Missing />}</td>
            <td colSpan={2} className="px-2 text-center text-muted-foreground tabular-nums">
              Day buy <Count n={tick?.buyQuantity} /> / sell <Count n={tick?.sellQuantity} />
            </td>
            <td className="px-2 text-right font-medium tabular-nums">{hasDepth ? <Count n={sum(asks)} /> : <Missing />}</td>
            <td />
          </tr>
        </tfoot>
      </table>
    </div>
  );
}
