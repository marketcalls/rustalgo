// The full history reload of one chart (spec sections 3.5 and 3.8): the
// Reload action and the reload after a new Kite session. The widget's own
// reload() is a tail refresh for an unchanged request (refreshWindowBars
// bars), which would leave a hole between the original load window and the
// first tick-built bar of a chart that ran while history was refused. This
// runs a whole load of the chart's current window instead, ending now.

import type { Widget } from "openalgo-charts/widget";

export type ReloadableWidget = Pick<Widget, "isDestroyed" | "dataController" | "reload" | "symbol" | "exchange" | "interval">;

/**
 * Loads the chart's window again from history, skipping the warm cache. A
 * chart whose live data is fenced (replay) or whose request does not match
 * what it shows falls back to the widget's own reload, which keeps the fence.
 */
export async function reloadHistory(w: ReloadableWidget, nowSec: number = Math.floor(Date.now() / 1000)): Promise<void> {
  if (w.isDestroyed) return;
  const controller = w.dataController;
  const state = controller?.getState();
  const req = state?.request;
  if (!controller || !state || !req || state.paused || req.symbol !== w.symbol() || req.exchange !== w.exchange() || req.interval !== w.interval()) {
    await w.reload();
    return;
  }
  const span = req.from !== undefined && req.to !== undefined ? { from: nowSec - (req.to - req.from), to: nowSec } : {};
  await controller.load({ ...req, ...span, noCache: true });
}
