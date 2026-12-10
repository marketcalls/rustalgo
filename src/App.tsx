// App shell: top bar, mode strip, navigation rail, current page, toasts.
// The event pipeline starts once (listeners first, then the snapshot); pages
// render after the first snapshot attempt so their one-shot reads run after
// the listeners are in place.

import { useEffect } from "react";

import { ErrorState } from "@/components/common/States";
import { NavRail } from "@/components/layout/NavRail";
import { Toasts } from "@/components/layout/Toasts";
import { ModeStrip, TopBar } from "@/components/layout/TopBar";
import { Skeleton } from "@/components/ui/skeleton";
import { retrySnapshot, startEventPipeline } from "@/lib/events";
import { ActivityPage } from "@/pages/Activity";
import { DashboardPage } from "@/pages/Dashboard";
import { FundsPage } from "@/pages/Funds";
import { HoldingsPage } from "@/pages/Holdings";
import { InstrumentsPage } from "@/pages/Instruments";
import { OrdersPage } from "@/pages/Orders";
import { PositionsPage } from "@/pages/Positions";
import { SettingsPage } from "@/pages/Settings";
import { TradesPage } from "@/pages/Trades";
import { modeLabel, useApp, type PageId } from "@/stores/app";

let pipeline: Promise<() => void> | null = null;

function startOnce() {
  pipeline ??= startEventPipeline();
  return pipeline;
}

const PAGE_COMPONENTS: Record<PageId, () => React.JSX.Element> = {
  dashboard: DashboardPage,
  orders: OrdersPage,
  trades: TradesPage,
  positions: PositionsPage,
  holdings: HoldingsPage,
  funds: FundsPage,
  instruments: InstrumentsPage,
  settings: SettingsPage,
  activity: ActivityPage,
};

export default function App() {
  const boot = useApp((s) => s.boot);
  const bootError = useApp((s) => s.bootError);
  const page = useApp((s) => s.page);
  const mode = useApp((s) => s.mode);

  useEffect(() => {
    void startOnce();
  }, []);

  // The backend sets the native window title on mode changes; keep the
  // document title in step as well.
  useEffect(() => {
    document.title = `Algo App - ${modeLabel(mode)}`;
  }, [mode]);

  const Page = PAGE_COMPONENTS[page];

  return (
    <div className="flex h-full flex-col">
      <TopBar />
      <ModeStrip />
      <div className="flex min-h-0 flex-1">
        <NavRail />
        <main className="flex min-w-0 flex-1 flex-col">
          {boot === "degraded" && (
            <ErrorState
              className="m-4 mb-0"
              title="The app state could not be loaded from the backend."
              detail={`${bootError ?? ""} Defaults are shown until it loads.`.trim()}
              onRetry={() => void retrySnapshot()}
            />
          )}
          {boot === "starting" ? (
            <div className="flex flex-col gap-3 p-4" aria-label="Starting">
              <Skeleton className="h-16 w-full" />
              <Skeleton className="h-24 w-full" />
              <Skeleton className="h-64 w-full" />
            </div>
          ) : (
            <Page />
          )}
        </main>
      </div>
      <Toasts />
    </div>
  );
}
