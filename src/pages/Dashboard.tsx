// Dashboard: instrument header, quote strip, depth, chart, order ticket,
// compact funds and the last 20 journal entries.
//
// The user's choice is saved in the backend (set_dashboard_instrument), so it
// survives a restart and the backend subscribes the same instrument after a
// master contract load.
//
// Market data: the dashboard instrument is subscribed in full mode with owner
// dashboardView once per (instrument, session generation, resync), followed
// by one get_latest_ticks call for the first render. Live values then arrive
// only through md:ticks. The subscription stays when the user opens another
// page (ticks keep the chart current). Switching instruments moves the
// backend's dashboardView subscription in set_dashboard_instrument (whatever
// the session state), and this window also releases the one it subscribed.

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { FundsSummary } from "@/components/books/FundsPanel";
import { ModeChip } from "@/components/common/Chip";
import { JournalList } from "@/components/common/JournalList";
import { ErrorState, SessionGate } from "@/components/common/States";
import { DepthTable } from "@/components/market/DepthTable";
import { HistoryChart } from "@/components/market/HistoryChart";
import { InstrumentHeader } from "@/components/market/InstrumentHeader";
import { QuoteStrip } from "@/components/market/QuoteStrip";
import { OrderTicket } from "@/components/orders/OrderTicket";
import { Button } from "@/components/ui/button";
import { formatTimeIst } from "@/lib/format";
import {
  getDashboardInstrument,
  getDefaultDashboardInstrument,
  getLatestTicks,
  mdSubscribe,
  mdUnsubscribe,
  setDashboardInstrument,
  toAppError,
} from "@/lib/ipc";
import type { InstrumentRef, SymbolRow } from "@/lib/types";
import { instrumentsReady, isSessionActive, isSessionGated, useApp } from "@/stores/app";
import { neverLoaded, useBook } from "@/stores/books";
import { useJournal } from "@/stores/journal";
import { instrumentKey, useTick, useTicks } from "@/stores/ticks";
import { errorSentence } from "@/stores/toasts";
import { PageFrame } from "./BookPage";

// The instrument this window has subscribed for the dashboard (module level
// so it survives page changes).
let subscribed: InstrumentRef | null = null;
let subscribedFor = "";

async function ensureDashboardSubscription(inst: SymbolRow, sessionKey: string): Promise<string | undefined> {
  const ref = { symbol: inst.symbol, exchange: inst.exchange };
  const key = `${instrumentKey(ref)}|${sessionKey}`;
  if (subscribedFor === key) return undefined;
  const prev = subscribed;
  subscribed = ref;
  subscribedFor = key;
  try {
    if (prev && instrumentKey(prev) !== instrumentKey(ref)) {
      await mdUnsubscribe([prev], "dashboardView").catch(() => undefined);
    }
    await mdSubscribe([ref], "full", "dashboardView");
    useTicks.getState().apply(await getLatestTicks([ref]));
    return undefined;
  } catch (e) {
    subscribedFor = "";
    return errorSentence(toAppError(e));
  }
}

export function DashboardPage() {
  const session = useApp((s) => s.session);
  const instruments = useApp((s) => s.instruments);
  const md = useApp((s) => s.md);
  const mode = useApp((s) => s.mode);
  const resyncCount = useApp((s) => s.resyncCount);
  const picked = useApp((s) => s.dashboardInstrument);
  const setPicked = useApp((s) => s.setDashboardInstrument);
  const queryClient = useQueryClient();
  const [saveError, setSaveError] = useState<string>();
  const gated = isSessionGated(session);
  const ready = instrumentsReady(instruments);
  const active = isSessionActive(session);

  const def = useQuery({
    queryKey: ["dashboardInstrument", instruments.lastSuccessAtMs, instruments.rows],
    queryFn: getDashboardInstrument,
    enabled: ready && !gated && !picked,
  });
  const inst = picked ?? def.data;
  const tick = useTick(inst);
  // The real default (nearest CRUDEOIL future), to decide whether "Back to
  // the default instrument" applies.
  const defaultInst = useQuery({
    queryKey: ["dashboardDefault", instruments.lastSuccessAtMs, instruments.rows],
    queryFn: getDefaultDashboardInstrument,
    enabled: ready && !gated,
  });

  const sub = useQuery({
    queryKey: ["dashboardSubscription", inst?.exchange, inst?.symbol, session.generation, active, resyncCount],
    queryFn: async () => (inst && active ? ((await ensureDashboardSubscription(inst, `${session.generation}:${resyncCount}`)) ?? null) : null),
    enabled: !!inst && active,
  });

  const funds = useBook(mode, "funds", !gated);

  // Saves the choice first, then shows it. On failure the current instrument stays.
  const choose = async (r: SymbolRow | undefined) => {
    setSaveError(undefined);
    try {
      const shown = await setDashboardInstrument(r ? { symbol: r.symbol, exchange: r.exchange } : null);
      await queryClient.invalidateQueries({ queryKey: ["dashboardInstrument"] });
      setPicked(r ? shown : undefined);
    } catch (e) {
      setSaveError(errorSentence(toAppError(e)));
    }
  };
  const isDefault =
    !!inst && !!defaultInst.data && inst.exchange === defaultInst.data.exchange && inst.symbol === defaultInst.data.symbol;
  const journal = useJournal((s) => s.entries);

  if (gated) return <SessionGate session={session} />;

  return (
    <PageFrame>
      {session.state === "unverified" && (
        <ErrorState
          title="The saved Kite session could not be checked yet."
          detail={session.message ?? "Data may be out of date. It is checked again on your next action, or log in again from Settings."}
        />
      )}
      {!ready && (
        <ErrorState
          title="The master contract is not loaded."
          detail={
            instruments.state === "running"
              ? "It is downloading now. The dashboard instrument appears when it finishes."
              : "Download it from the Instruments page. The dashboard and the order ticket need it."
          }
        />
      )}
      {def.isError && (
        <ErrorState
          title="The dashboard instrument could not be found."
          detail={errorSentence(toAppError(def.error))}
          onRetry={() => void def.refetch()}
        />
      )}
      {typeof sub.data === "string" && (
        <ErrorState title="Live prices for this instrument are not subscribed." detail={sub.data} onRetry={() => void sub.refetch()} />
      )}

      {saveError && <ErrorState title="The dashboard instrument could not be changed." detail={saveError} />}
      <InstrumentHeader instrument={inst} canSearch={ready} onChange={(r) => void choose(r)} />
      {inst && !isDefault && (
        <div className="-mt-2 flex justify-end">
          <Button size="sm" variant="ghost" onClick={() => void choose(undefined)}>
            Back to the default instrument
          </Button>
        </div>
      )}
      <QuoteStrip tick={tick} md={md} />

      <div className="grid gap-4 xl:grid-cols-[minmax(0,1fr)_22rem]">
        <div className="flex min-w-0 flex-col gap-4">
          {inst ? (
            <HistoryChart instrument={inst} canLoad={active} />
          ) : (
            <div className="rounded-lg border bg-card px-4 py-10 text-center text-sm text-muted-foreground">
              The chart appears once the dashboard instrument is known.
            </div>
          )}
          <DepthTable tick={tick} />
        </div>
        <div className="flex flex-col gap-4">
          <OrderTicket dashboardInstrument={inst} />
          <section className="rounded-lg border bg-card px-4 py-3">
            <div className="mb-1 flex items-center gap-2">
              <h2 className="text-sm font-semibold">Funds</h2>
              <ModeChip mode={mode} />
              <span className="ml-auto text-xs text-muted-foreground tabular-nums">
                as of {formatTimeIst(funds.data?.asOfMs)}
              </span>
            </div>
            {funds.isError ? (
              <p className="text-xs text-muted-foreground">{errorSentence(toAppError(funds.error))}</p>
            ) : funds.data && neverLoaded(funds.data) ? (
              <p className="text-xs text-muted-foreground">
                Funds could not be read and there is no earlier data to show. {funds.data.error ?? ""}
              </p>
            ) : (
              <FundsSummary funds={funds.data?.data} mode={mode} exchange={inst?.exchange} />
            )}
            {funds.data?.status === "unavailable" && !neverLoaded(funds.data) && (
              <p className="mt-1 text-xs text-muted-foreground">The last read failed; showing the last good values.</p>
            )}
          </section>
        </div>
      </div>

      <section className="rounded-lg border bg-card">
        <div className="flex items-center border-b px-3 py-2">
          <h2 className="text-sm font-semibold">Recent activity</h2>
          <span className="ml-auto text-xs text-muted-foreground">Last 20 entries</span>
        </div>
        <JournalList entries={journal.slice(0, 20)} />
      </section>
    </PageFrame>
  );
}
