// Instruments page: master contract status, freshness sentence, last
// success and duration, per-exchange counts, skipped reasons, Download now,
// and a search box with a results table.

import { useState, type ReactNode } from "react";

import { Chip } from "@/components/common/Chip";
import { NativeSelect } from "@/components/common/NativeSelect";
import { Count, Num } from "@/components/common/Num";
import { BusyBar, EmptyState } from "@/components/common/States";
import { SEARCH_EXCHANGES, useSymbolSearch } from "@/components/market/SymbolSearch";
import { instrumentsChip } from "@/components/layout/StatusChips";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import { formatBytes, formatCount, formatDateTimeIst, formatDuration, formatPaise } from "@/lib/format";
import { downloadInstruments, toAppError } from "@/lib/ipc";
import type { InstrumentsStatus } from "@/lib/types";
import { isSessionActive, useApp } from "@/stores/app";
import { toast, toastError } from "@/stores/toasts";
import { PageFrame } from "./BookPage";

export function freshnessSentence(s: InstrumentsStatus): string {
  switch (s.freshness) {
    case "fresh":
      return "The master contract is fresh: it was downloaded today after the 08:30 IST cutoff.";
    case "beforeCutoffToday":
      return "The master contract was downloaded today before the 08:30 IST cutoff. Download it again for today's contracts.";
    case "previousDay":
      return "The master contract is from a previous day. It downloads again after the next login, or press Download now.";
    default:
      return "The master contract has not been downloaded yet. It downloads after login, or press Download now.";
  }
}

const STATE_LABEL: Record<InstrumentsStatus["state"], string> = {
  never: "Not loaded",
  running: "Downloading",
  ready: "Ready",
  failed: "Last download failed",
};

const PHASE_LABEL: Record<string, string> = {
  downloading: "Downloading from Zerodha",
  parsing: "Reading rows",
  saving: "Saving to the database",
  indexing: "Building the search index",
};

function Stat({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-0.5">
      <span className="text-xs text-muted-foreground">{label}</span>
      <span className="text-sm tabular-nums">{children}</span>
    </div>
  );
}

export function InstrumentsPage() {
  const status = useApp((s) => s.instruments);
  const session = useApp((s) => s.session);
  const [starting, setStarting] = useState(false);
  const [query, setQuery] = useState("");
  const [exchange, setExchange] = useState("");
  const search = useSymbolSearch(query, exchange, 50);
  const chip = instrumentsChip(status);
  const running = status.state === "running";

  async function onDownload() {
    setStarting(true);
    try {
      await downloadInstruments(true);
      toast("info", "Master contract download started", "Progress shows on this page and in the top bar.");
    } catch (err) {
      toastError("The download did not start", toAppError(err));
    } finally {
      setStarting(false);
    }
  }

  return (
    <PageFrame>
      <div className="flex flex-wrap items-center gap-3">
        <h1 className="text-lg font-semibold">Instruments</h1>
        <Chip tone={chip.tone} dot>
          {STATE_LABEL[status.state]}
        </Chip>
        <div className="ml-auto flex items-center gap-2">
          {!isSessionActive(session) && <span className="text-xs text-muted-foreground">Downloading needs an active Kite session.</span>}
          <Button disabled={running || starting || !isSessionActive(session)} onClick={() => void onDownload()}>
            {running || starting ? "Downloading" : "Download now"}
          </Button>
        </div>
      </div>

      <section className="flex flex-col gap-3 rounded-lg border bg-card px-4 py-3">
        <p className="text-sm">{freshnessSentence(status)}</p>
        {running && (
          <div className="flex flex-col gap-1">
            <BusyBar />
            <p className="text-xs text-muted-foreground tabular-nums">
              {status.progress ? PHASE_LABEL[status.progress.phase] : "Starting"}
              {status.progress?.bytes !== undefined ? `, ${formatBytes(status.progress.bytes)}` : ""}
              {status.progress?.rows !== undefined ? `, ${formatCount(status.progress.rows)} rows` : ""}
            </p>
          </div>
        )}
        {status.state === "failed" && status.error && (
          <p className="rounded-md border border-l-4 border-l-loss px-3 py-2 text-sm">
            The last download failed: {status.error}
            {(status.rows ?? 0) > 0 ? " The previous master contract is still in use." : ""}
          </p>
        )}
        <div className="flex flex-wrap gap-x-10 gap-y-3">
          <Stat label="Rows">
            <Count n={status.rows} missingReason="Not loaded" />
          </Stat>
          <Stat label="Last success (IST)">
            <Num text={formatDateTimeIst(status.lastSuccessAtMs)} />
          </Stat>
          <Stat label="Duration">
            <Num text={formatDuration(status.lastDurationMs)} />
          </Stat>
        </div>
      </section>

      <div className="grid gap-4 lg:grid-cols-2">
        <section className="rounded-lg border bg-card">
          <h2 className="border-b px-3 py-2 text-sm font-semibold">Rows per exchange</h2>
          {status.countsByExchange.length === 0 ? (
            <EmptyState sentence="No counts yet." />
          ) : (
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>Exchange</TableHead>
                  <TableHead className="text-right">Rows</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {[...status.countsByExchange]
                  .sort((a, b) => b.count - a.count)
                  .map((c) => (
                    <TableRow key={c.exchange}>
                      <TableCell>{c.exchange}</TableCell>
                      <TableCell className="text-right">
                        <Count n={c.count} />
                      </TableCell>
                    </TableRow>
                  ))}
              </TableBody>
            </Table>
          )}
        </section>
        <section className="rounded-lg border bg-card">
          <h2 className="border-b px-3 py-2 text-sm font-semibold">Skipped rows</h2>
          {status.skipped.length === 0 ? (
            <EmptyState sentence="No rows were skipped." />
          ) : (
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>Reason</TableHead>
                  <TableHead className="text-right">Rows</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {status.skipped.map((s) => (
                  <TableRow key={s.reason}>
                    <TableCell className="whitespace-normal">{s.reason}</TableCell>
                    <TableCell className="text-right">
                      <Count n={s.count} />
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </section>
      </div>

      <section className="flex flex-col rounded-lg border bg-card">
        <div className="flex flex-wrap items-center gap-2 border-b px-3 py-2">
          <h2 className="mr-2 text-sm font-semibold">Search</h2>
          <Input
            className="max-w-md"
            value={query}
            placeholder="Symbol, Kite symbol, name or token"
            aria-label="Search instruments"
            onChange={(e) => setQuery(e.target.value)}
          />
          <NativeSelect className="w-36" aria-label="Exchange filter" value={exchange} onChange={(e) => setExchange(e.target.value)}>
            {SEARCH_EXCHANGES.map((x) => (
              <option key={x} value={x}>
                {x === "" ? "All exchanges" : x}
              </option>
            ))}
          </NativeSelect>
          <span className="ml-auto text-xs text-muted-foreground">
            {search.busy ? "Searching" : query.trim() ? `${search.rows.length} results (at most 50)` : ""}
          </span>
        </div>
        {search.error ? (
          <p className="px-3 py-3 text-sm text-loss">{search.error}</p>
        ) : !query.trim() ? (
          <EmptyState sentence="Type a symbol, name or token to search the master contract." />
        ) : search.rows.length === 0 && !search.busy ? (
          <EmptyState sentence="No instrument matches this search." />
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Symbol</TableHead>
                <TableHead>Exchange</TableHead>
                <TableHead>Kite symbol</TableHead>
                <TableHead>Name</TableHead>
                <TableHead>Type</TableHead>
                <TableHead>Expiry</TableHead>
                <TableHead className="text-right">Strike</TableHead>
                <TableHead className="text-right">Lot size</TableHead>
                <TableHead className="text-right">Tick</TableHead>
                <TableHead className="text-right">Token</TableHead>
                <TableHead>Tradable</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {search.rows.map((r) => (
                <TableRow key={`${r.exchange}:${r.symbol}`}>
                  <TableCell className="font-medium">{r.symbol}</TableCell>
                  <TableCell>{r.exchange}</TableCell>
                  <TableCell>
                    {r.brexchange}:{r.brsymbol}
                  </TableCell>
                  <TableCell>{r.name ?? "--"}</TableCell>
                  <TableCell>{r.instrumentType}</TableCell>
                  <TableCell className="tabular-nums">{r.expiry ?? "--"}</TableCell>
                  <TableCell className="text-right">
                    <Num text={r.strikeText ?? "--"} />
                  </TableCell>
                  <TableCell className="text-right">
                    <Count n={r.lotSize} />
                  </TableCell>
                  <TableCell className="text-right">
                    <Num text={formatPaise(r.tickSizePaise)} />
                  </TableCell>
                  <TableCell className="text-right tabular-nums">{r.token}</TableCell>
                  <TableCell>{r.tradable ? "Yes" : "No"}</TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </section>
    </PageFrame>
  );
}
