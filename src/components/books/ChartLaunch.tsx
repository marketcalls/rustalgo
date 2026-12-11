// Chart launch points on the Positions and Orders tables (spec section 5.4):
// a click on the symbol, the "Chart" text action and a double-click on the
// row load the instrument in the active chart and show the Charts page. Rows
// whose Kite symbol is not in the master contract cannot be charted.

import type * as React from "react";

import { Button } from "@/components/ui/button";
import { useCharts } from "@/stores/charts";

export const UNMAPPED_TITLE = "This Kite symbol is not in the master contract.";

interface ChartableRow {
  symbol: string;
  exchange: string;
  symbolMapped: boolean;
}

function openRow(row: ChartableRow) {
  if (!row.symbolMapped) return;
  useCharts.getState().openChart({ symbol: row.symbol, exchange: row.exchange });
}

/** Double-click on a row charts it, unless the double-click lands on a button or the row is unmapped. */
export function chartRowHandlers(row: ChartableRow): Pick<React.ComponentProps<"tr">, "onDoubleClick"> {
  return {
    onDoubleClick: (e) => {
      if (e.target instanceof Element && e.target.closest("button, a, input, select, textarea")) return;
      openRow(row);
    },
  };
}

/** The symbol as a text button that charts the instrument. */
export function ChartSymbol({ row }: { row: ChartableRow }) {
  if (!row.symbolMapped) return <span title={UNMAPPED_TITLE}>{row.symbol}</span>;
  return (
    <button
      type="button"
      className="rounded-sm text-left underline-offset-2 outline-none hover:underline focus-visible:ring-2 focus-visible:ring-ring"
      title="Show in the active chart"
      onClick={() => openRow(row)}
    >
      {row.symbol}
    </button>
  );
}

/** The "Chart" text action. */
export function ChartAction({ row }: { row: ChartableRow }) {
  if (!row.symbolMapped) {
    // A disabled button takes no pointer events, so the reason sits on a wrapper.
    return (
      <span title={UNMAPPED_TITLE} className="inline-flex">
        <Button size="sm" variant="outline" className="h-7" aria-label={`Chart ${row.symbol}`} disabled>
          Chart
        </Button>
      </span>
    );
  }
  return (
    <Button
      size="sm"
      variant="outline"
      className="h-7"
      aria-label={`Chart ${row.symbol}`}
      title="Show in the active chart"
      onClick={() => openRow(row)}
    >
      Chart
    </Button>
  );
}
