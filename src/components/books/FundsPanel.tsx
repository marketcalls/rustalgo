// Funds in the Kite margins shape (equity and commodity segments) for both
// modes, plus the paper account block in PAPER. A compact summary is used on
// the dashboard.

import type { ReactNode } from "react";

import { Money, Num, Pnl } from "@/components/common/Num";
import { formatCount, formatTimeIst } from "@/lib/format";
import type { FundsSegmentView, FundsView, Mode, PaperAccountView } from "@/lib/types";

const SEGMENT_ROWS: { key: keyof FundsSegmentView; label: string; help: string; pnl?: boolean }[] = [
  { key: "availableMarginPaise", label: "Available margin", help: "Kite net" },
  { key: "availableCashPaise", label: "Available cash", help: "available.live_balance" },
  { key: "openingBalancePaise", label: "Opening balance", help: "available.opening_balance" },
  { key: "collateralPaise", label: "Collateral", help: "available.collateral" },
  { key: "debitsPaise", label: "Used margin (debits)", help: "utilised.debits" },
  { key: "spanPaise", label: "SPAN", help: "utilised.span" },
  { key: "exposurePaise", label: "Exposure", help: "utilised.exposure" },
  { key: "optionPremiumPaise", label: "Option premium", help: "utilised.option_premium" },
  { key: "m2mRealisedPaise", label: "Realised M2M", help: "utilised.m2m_realised", pnl: true },
  { key: "m2mUnrealisedPaise", label: "Unrealised M2M", help: "utilised.m2m_unrealised", pnl: true },
];

function Row({ label, help, children }: { label: string; help?: string; children: ReactNode }) {
  return (
    <div className="flex items-center justify-between gap-6 border-b py-1.5 last:border-b-0">
      <span className="text-sm" title={help}>
        {label}
      </span>
      <span className="text-right text-sm tabular-nums">{children}</span>
    </div>
  );
}

function SegmentCard({ title, seg, note }: { title: string; seg?: FundsSegmentView; note?: string }) {
  return (
    <section className="flex flex-col rounded-lg border bg-card px-4 py-3">
      <h2 className="mb-1 text-sm font-semibold">{title}</h2>
      {note && <p className="mb-1 text-xs text-muted-foreground">{note}</p>}
      {SEGMENT_ROWS.map((r) => (
        <Row key={r.key} label={r.label} help={r.help}>
          {r.pnl ? (
            <Pnl paise={seg?.[r.key]} missingReason="Not reported" />
          ) : (
            <Money paise={seg?.[r.key]} missingReason="Not reported" />
          )}
        </Row>
      ))}
    </section>
  );
}

export function PaperAccountCard({ account }: { account?: PaperAccountView }) {
  return (
    <section className="flex flex-col rounded-lg border bg-card px-4 py-3">
      <h2 className="mb-1 text-sm font-semibold">Paper account</h2>
      <Row label="Capital">
        <Money paise={account?.capitalPaise} />
      </Row>
      <Row label="Used margin">
        <Money paise={account?.usedMarginPaise} />
      </Row>
      <Row label="Realised P&L">
        <Pnl paise={account?.realisedTotalPaise} />
      </Row>
      <Row label="Unrealised P&L">
        <Pnl paise={account?.unrealisedPaise} />
      </Row>
      <Row label="Available" help="capital + realised - used margin - max(0, -unrealised)">
        <Money paise={account?.availablePaise} className="font-semibold" />
      </Row>
      <Row label="Charges">
        <span className="text-xs text-muted-foreground">{account?.chargesNote ?? "not calculated in Phase 1"}</span>
      </Row>
      <Row label="Trading day">
        <Num text={account?.currentTradingDay ?? "--"} />
      </Row>
      <Row label="Account epoch">
        <Num text={formatCount(account?.accountEpoch)} />
      </Row>
      <Row label="Slippage">
        <Num text={account ? `${account.slippageTicks} ticks` : "--"} />
      </Row>
      <Row label="Fill latency">
        <Num text={account ? `${account.latencyMs} ms` : "--"} />
      </Row>
      <Row label="Updated">
        <Num text={formatTimeIst(account?.updatedAtMs)} />
      </Row>
    </section>
  );
}

export function FundsPanel({ funds, mode }: { funds: FundsView; mode: Mode }) {
  if (mode === "paper") {
    return (
      <div className="grid gap-4 lg:grid-cols-2">
        <PaperAccountCard account={funds.paper} />
        {(funds.equity || funds.commodity) && (
          <div className="flex flex-col gap-4">
            {funds.equity && <SegmentCard title="Paper funds (margins shape)" seg={funds.equity} note="The paper account shown in the Kite margins layout." />}
            {funds.commodity && <SegmentCard title="Paper commodity" seg={funds.commodity} />}
          </div>
        )}
      </div>
    );
  }
  return (
    <div className="grid gap-4 lg:grid-cols-2">
      <SegmentCard title="Equity" seg={funds.equity} note="NSE, BSE, NFO and BFO use this segment." />
      <SegmentCard title="Commodity" seg={funds.commodity} note="MCX uses this segment." />
    </div>
  );
}

/** Dashboard summary: three key numbers for the current mode and the instrument's segment. */
export function FundsSummary({ funds, mode, exchange }: { funds?: FundsView; mode: Mode; exchange?: string }) {
  let available: number | undefined;
  let used: number | undefined;
  let m2m: number | undefined;
  let label: string;
  if (mode === "paper") {
    label = "Paper account";
    available = funds?.paper?.availablePaise ?? funds?.equity?.availableMarginPaise;
    used = funds?.paper?.usedMarginPaise ?? funds?.equity?.debitsPaise;
    m2m = funds?.paper?.unrealisedPaise ?? funds?.equity?.m2mUnrealisedPaise;
  } else {
    const commodity = (exchange ?? "").toUpperCase().startsWith("MCX");
    const seg = commodity ? funds?.commodity : funds?.equity;
    label = commodity ? "Commodity segment" : "Equity segment";
    available = seg?.availableMarginPaise;
    used = seg?.debitsPaise;
    m2m = seg?.m2mUnrealisedPaise;
  }
  return (
    <div className="flex flex-col gap-1">
      <span className="text-xs text-muted-foreground">{label}</span>
      <Row label="Available margin">
        <Money paise={available} className="font-semibold" />
      </Row>
      <Row label="Used margin">
        <Money paise={used} />
      </Row>
      <Row label="Unrealised M2M">
        <Pnl paise={m2m} />
      </Row>
    </div>
  );
}
