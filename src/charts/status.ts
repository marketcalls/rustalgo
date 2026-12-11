// Window-level chart status shown by the notices strip (spec section 5.6):
// the missing historical data permission, the feed reconnect notice and the
// reload counter that makes every chart of the window reload once.

import { create } from "zustand";

export const PERMISSION_SENTENCE =
  "Historical data is not enabled for this Kite Connect app. Charts build candles from live ticks only. Enable the historical data add-on on the Kite developer console to see history.";

interface ChartStatusState {
  /** Kite refused history with PermissionException; cleared by the next successful history read. */
  permissionMissing: boolean;
  permissionDismissed: boolean;
  /** When the live feed came back after a drop while charts streamed. */
  reconnectedAtMs: number | null;
  /** Incremented when every chart of this window should reload once (new Kite session, Reload charts). */
  reloadSeq: number;
  setPermissionMissing: (missing: boolean) => void;
  dismissPermission: () => void;
  setReconnected: (atMs: number | null) => void;
  requestReload: () => void;
}

export const useChartStatus = create<ChartStatusState>((set) => ({
  permissionMissing: false,
  permissionDismissed: false,
  reconnectedAtMs: null,
  reloadSeq: 0,
  setPermissionMissing: (missing) =>
    set((s) => {
      if (s.permissionMissing === missing) return s;
      return { permissionMissing: missing, permissionDismissed: missing ? false : s.permissionDismissed };
    }),
  dismissPermission: () => set({ permissionDismissed: true }),
  setReconnected: (reconnectedAtMs) => set({ reconnectedAtMs }),
  requestReload: () => set((s) => ({ reloadSeq: s.reloadSeq + 1 })),
}));
