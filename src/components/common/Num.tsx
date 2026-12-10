// Numeric cells: tabular numerals, right aligned; a missing value renders as
// "--" in muted text with a title naming why, never as 0.

import type * as React from "react";

import { MISSING, formatCount, formatPaise, formatPct, formatPnl, pnlTone, toneClass } from "@/lib/format";
import { cn } from "@/lib/utils";

interface NumProps extends React.ComponentProps<"span"> {
  /** Formatted text, or "--" for missing. */
  text: string;
  missingReason?: string;
}

export function Num({ text, missingReason, className, ...props }: NumProps) {
  const missing = text === MISSING;
  return (
    <span
      className={cn("tabular-nums", missing && "text-muted-foreground", className)}
      title={missing ? (missingReason ?? "Not available") : props.title}
      {...props}
    >
      {text}
    </span>
  );
}

export function Money({ paise, className, missingReason }: { paise?: number | null; className?: string; missingReason?: string }) {
  return <Num text={formatPaise(paise)} className={className} missingReason={missingReason} />;
}

export function Pnl({ paise, className, missingReason }: { paise?: number | null; className?: string; missingReason?: string }) {
  return (
    <Num text={formatPnl(paise)} className={cn(toneClass(pnlTone(paise)), className)} missingReason={missingReason} />
  );
}

export function Pct({ pct, className }: { pct?: number | null; className?: string }) {
  const tone = pct === undefined || pct === null ? "neutral" : pct > 0 ? "profit" : pct < 0 ? "loss" : "neutral";
  return <Num text={formatPct(pct)} className={cn(toneClass(tone), className)} />;
}

export function Count({ n, className, missingReason }: { n?: number | null; className?: string; missingReason?: string }) {
  return <Num text={formatCount(n)} className={className} missingReason={missingReason} />;
}

/** A "--" in muted text. */
export function Missing({ reason }: { reason?: string }) {
  return (
    <span className="text-muted-foreground" title={reason ?? "Not available"}>
      {MISSING}
    </span>
  );
}
