// Text chips. Status is always text; colour only reinforces it. A small CSS
// dot (a rounded span) stands in for status lights.

import type * as React from "react";

import { cn } from "@/lib/utils";

export type ChipTone = "neutral" | "success" | "warning" | "danger" | "info" | "live" | "paper" | "muted";

const DOT: Record<ChipTone, string> = {
  neutral: "bg-muted-foreground",
  success: "bg-success",
  warning: "bg-warning",
  danger: "bg-loss",
  info: "bg-info",
  live: "bg-mode-live",
  paper: "bg-mode-paper",
  muted: "bg-border",
};

const TEXT: Record<ChipTone, string> = {
  neutral: "text-foreground",
  success: "text-success",
  warning: "text-foreground",
  danger: "text-loss",
  info: "text-info",
  live: "text-mode-live",
  paper: "text-mode-paper",
  muted: "text-muted-foreground",
};

export function Dot({ tone, className }: { tone: ChipTone; className?: string }) {
  return <span aria-hidden="true" className={cn("inline-block size-2 shrink-0 rounded-full", DOT[tone], className)} />;
}

interface ChipProps extends React.ComponentProps<"span"> {
  tone?: ChipTone;
  dot?: boolean;
}

/** Outlined text chip with an optional status dot. */
export function Chip({ tone = "neutral", dot = false, className, children, ...props }: ChipProps) {
  return (
    <span
      className={cn(
        "inline-flex h-6 items-center gap-1.5 rounded-md border bg-card px-2 text-xs font-medium whitespace-nowrap",
        TEXT[tone],
        className,
      )}
      {...props}
    >
      {dot && <Dot tone={tone} />}
      {children}
    </span>
  );
}

/** Solid mode chip: "LIVE" on mode-live, "PAPER" on mode-paper. */
export function ModeChip({ mode, className }: { mode: "live" | "paper"; className?: string }) {
  return (
    <span
      className={cn(
        "inline-flex h-6 items-center rounded-md px-2 text-xs font-semibold tracking-wide",
        mode === "live" ? "bg-mode-live text-mode-live-foreground" : "bg-mode-paper text-mode-paper-foreground",
        className,
      )}
    >
      {mode === "live" ? "LIVE" : "PAPER"}
    </span>
  );
}

/** BUY or SELL in the side colours. */
export function SideText({ action }: { action: string }) {
  const buy = action.toUpperCase() === "BUY";
  return <span className={cn("font-semibold", buy ? "text-buy" : "text-sell")}>{action.toUpperCase()}</span>;
}

/** Order status as a text chip with token colours. */
export function OrderStatusChip({ status }: { status: string }) {
  const s = status.toUpperCase();
  let tone: ChipTone = "neutral";
  let label = status;
  if (s === "COMPLETE") {
    tone = "success";
    label = "Complete";
  } else if (s === "REJECTED") {
    tone = "danger";
    label = "Rejected";
  } else if (s === "CANCELLED") {
    tone = "muted";
    label = "Cancelled";
  } else if (s === "OPEN") {
    tone = "info";
    label = "Open";
  } else if (s === "TRIGGER PENDING") {
    tone = "warning";
    label = "Trigger pending";
  } else if (s.endsWith("PENDING") || s === "PUT ORDER REQ RECEIVED" || s === "VALIDATION PENDING") {
    tone = "warning";
    label = status.charAt(0) + status.slice(1).toLowerCase();
  }
  return (
    <Chip tone={tone} dot title={status}>
      {label}
    </Chip>
  );
}
