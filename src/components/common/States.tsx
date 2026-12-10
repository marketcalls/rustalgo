// Page states: gates (logged out), empty, error and loading. Text only, at
// most one action each.

import type * as React from "react";

import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { useApp } from "@/stores/app";
import type { SessionView } from "@/lib/types";
import { cn } from "@/lib/utils";

export function sessionGateSentence(s: SessionView): string {
  switch (s.state) {
    case "loggingIn":
      return "Kite login is in progress. Finish it in the Kite login window, or cancel it from Settings.";
    case "exchanging":
      return "Kite login is completing. This page loads as soon as the session is active.";
    case "expired":
      return "Your Kite session ended. Log in again from Settings to see this page.";
    default:
      return "You are not logged in to Kite. Log in from Settings to see this page.";
  }
}

/** Shown in place of a data page while there is no Kite session. */
export function SessionGate({ session }: { session: SessionView }) {
  const setPage = useApp((s) => s.setPage);
  return (
    <div className="flex flex-1 items-center justify-center p-8">
      <div className="flex max-w-md flex-col items-center gap-4 text-center">
        <p className="text-sm">{sessionGateSentence(session)}</p>
        <Button onClick={() => setPage("settings")}>Go to Settings</Button>
      </div>
    </div>
  );
}

export function EmptyState({ sentence, action, className }: { sentence: string; action?: React.ReactNode; className?: string }) {
  return (
    <div className={cn("flex flex-col items-center gap-3 px-4 py-10 text-center", className)}>
      <p className="text-sm text-muted-foreground">{sentence}</p>
      {action}
    </div>
  );
}

export function ErrorState({
  title,
  detail,
  onRetry,
  className,
}: {
  title: string;
  detail?: string;
  onRetry?: () => void;
  className?: string;
}) {
  return (
    <div className={cn("flex flex-col gap-2 rounded-md border border-l-4 border-l-loss bg-card px-4 py-3", className)} role="status">
      <p className="text-sm font-medium">{title}</p>
      {detail && <p className="text-sm text-muted-foreground">{detail}</p>}
      {onRetry && (
        <div>
          <Button size="sm" variant="outline" onClick={onRetry}>
            Retry
          </Button>
        </div>
      )}
    </div>
  );
}

export function TableSkeleton({ rows = 5 }: { rows?: number }) {
  return (
    <div className="flex flex-col gap-2 p-2" aria-label="Loading">
      {Array.from({ length: rows }, (_, i) => (
        <Skeleton key={i} className="h-7 w-full" />
      ))}
    </div>
  );
}

/** Thin indeterminate bar for a running action (CSS only, still under reduced motion). */
export function BusyBar({ className }: { className?: string }) {
  return <div aria-hidden="true" className={cn("busy-bar h-0.5 w-full rounded-full", className)} />;
}
