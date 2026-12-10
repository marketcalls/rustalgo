// Quote strip: large LTP, signed change and percent, OHLC, volume, ATP, OI,
// times and a freshness sentence. Values come from the ticks store.

import type { ReactNode } from "react";

import { Chip } from "@/components/common/Chip";
import { Count, Money, Num } from "@/components/common/Num";
import { formatPaise, formatPct, formatPnl, formatTimeIst, pnlTone, toneClass } from "@/lib/format";
import type { MdStatus, TickView } from "@/lib/types";
import { cn } from "@/lib/utils";

export function tickChange(t: TickView | undefined): { change?: number; pct?: number } {
  if (!t || t.ltpPaise <= 0) return {};
  if (t.changePaise !== undefined) {
    const pct = t.changePct ?? (t.closePaise ? (t.changePaise / t.closePaise) * 100 : undefined);
    return { change: t.changePaise, pct };
  }
  if (t.closePaise && t.closePaise > 0) {
    const change = t.ltpPaise - t.closePaise;
    return { change, pct: (change / t.closePaise) * 100 };
  }
  return {};
}

export function freshnessText(t: TickView | undefined, md: MdStatus): { text: string; tone: "success" | "warning" | "muted" } {
  if (!t || t.ltpPaise <= 0) {
    if (md.state !== "live") return { text: "No price yet. The feed is not live.", tone: "muted" };
    return { text: "No price yet. Waiting for the first tick.", tone: "muted" };
  }
  if (t.stale) {
    return {
      text: `Quiet: no price update for over 10 s (last at ${formatTimeIst(t.receivedAtMs)}).`,
      tone: "warning",
    };
  }
  return { text: `Live, updated ${formatTimeIst(t.receivedAtMs)}.`, tone: "success" };
}

function Stat({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="flex min-w-24 flex-col gap-0.5">
      <span className="text-xs text-muted-foreground">{label}</span>
      <span className="text-right text-sm tabular-nums">{children}</span>
    </div>
  );
}

export function QuoteStrip({ tick, md }: { tick?: TickView; md: MdStatus }) {
  const { change, pct } = tickChange(tick);
  const tone = pnlTone(change);
  const fresh = freshnessText(tick, md);
  const ltp = tick && tick.ltpPaise > 0 ? tick.ltpPaise : undefined;

  return (
    <div className="flex flex-wrap items-end gap-x-6 gap-y-3 rounded-lg border bg-card px-4 py-3">
      <div className="flex flex-col gap-1">
        <span className="text-xs text-muted-foreground">LTP</span>
        <Num
          text={formatPaise(ltp)}
          missingReason="No price yet"
          className={cn("text-3xl leading-none font-semibold", toneClass(tone), tick?.stale && "opacity-70")}
        />
        <span className={cn("text-sm tabular-nums", toneClass(tone))}>
          <Num text={formatPnl(change)} missingReason="No change yet" /> <Num text={pct === undefined ? "--" : `(${formatPct(pct)})`} />
        </span>
      </div>
      <Stat label="Open">
        <Money paise={tick?.openPaise} />
      </Stat>
      <Stat label="High">
        <Money paise={tick?.highPaise} />
      </Stat>
      <Stat label="Low">
        <Money paise={tick?.lowPaise} />
      </Stat>
      <Stat label="Prev close">
        <Money paise={tick?.closePaise} />
      </Stat>
      <Stat label="Volume">
        <Count n={tick?.volume} />
      </Stat>
      <Stat label="ATP">
        <Money paise={tick?.averagePricePaise} />
      </Stat>
      <Stat label="OI">
        <Count n={tick?.oi} />
      </Stat>
      <Stat label="Last qty">
        <Count n={tick?.lastQuantity} />
      </Stat>
      <Stat label="Last trade">
        <Num text={formatTimeIst(tick?.lastTradeTimeMs)} />
      </Stat>
      <Stat label="Exchange time">
        <Num text={formatTimeIst(tick?.exchangeTimeMs)} />
      </Stat>
      <div className="ml-auto self-center">
        <Chip tone={fresh.tone} dot>
          {fresh.text}
        </Chip>
      </div>
    </div>
  );
}
