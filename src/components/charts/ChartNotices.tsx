// The notices strip above the charts (spec section 5.6): plain text with a
// coloured left border. Inside each chart the widget shows its own loading,
// empty, stale, error and Retry states; these cover the window as a whole.

import type * as React from "react";

import { Button } from "@/components/ui/button";
import { PERMISSION_SENTENCE, useChartStatus } from "@/charts/status";
import { formatTimeIst } from "@/lib/format";
import { cn } from "@/lib/utils";
import { instrumentsReady, isSessionGated, useApp } from "@/stores/app";

function Notice({ tone, children, actions }: { tone: "warning" | "info" | "danger"; children: React.ReactNode; actions?: React.ReactNode }) {
  return (
    <div
      role="status"
      className={cn(
        "flex flex-wrap items-center gap-x-4 gap-y-2 rounded-md border border-l-4 bg-card px-3 py-2",
        tone === "warning" ? "border-l-warning" : tone === "danger" ? "border-l-loss" : "border-l-info",
      )}
    >
      <p className="min-w-0 flex-1 text-sm">{children}</p>
      {actions && <div className="flex shrink-0 gap-2">{actions}</div>}
    </div>
  );
}

interface ChartNoticesProps {
  /** The main window can send the user to Settings and Instruments. */
  mainWindow: boolean;
  deskError?: string | null;
  onRetryDesk?: () => void;
}

export function ChartNotices({ mainWindow, deskError, onRetryDesk }: ChartNoticesProps) {
  const session = useApp((s) => s.session);
  const instruments = useApp((s) => s.instruments);
  const setPage = useApp((s) => s.setPage);
  const permissionMissing = useChartStatus((s) => s.permissionMissing && !s.permissionDismissed);
  const dismissPermission = useChartStatus((s) => s.dismissPermission);
  const reconnectedAtMs = useChartStatus((s) => s.reconnectedAtMs);
  const setReconnected = useChartStatus((s) => s.setReconnected);

  const gated = isSessionGated(session);
  const unverified = session.state === "unverified";
  const noInstruments = !instrumentsReady(instruments);

  const items: React.ReactNode[] = [];
  if (deskError) {
    items.push(
      <Notice
        key="desk"
        tone="danger"
        actions={
          onRetryDesk && (
            <Button size="sm" variant="outline" className="h-7" onClick={onRetryDesk}>
              Try again
            </Button>
          )
        }
      >
        The chart desk could not start: {deskError}.
      </Notice>,
    );
  }
  if (gated) {
    items.push(
      <Notice
        key="session"
        tone="warning"
        actions={
          mainWindow && (
            <Button size="sm" variant="outline" className="h-7" onClick={() => setPage("settings")}>
              Go to Settings
            </Button>
          )
        }
      >
        Log in to Kite to load chart history and live prices. Saved layouts and drawings are kept.
      </Notice>,
    );
  } else if (unverified) {
    items.push(
      <Notice
        key="unverified"
        tone="warning"
        actions={
          mainWindow && (
            <Button size="sm" variant="outline" className="h-7" onClick={() => setPage("settings")}>
              Go to Settings
            </Button>
          )
        }
      >
        {session.message ?? "The saved Kite session could not be checked yet. It is checked again on your next action."}
      </Notice>,
    );
  }
  if (noInstruments) {
    items.push(
      <Notice
        key="instruments"
        tone="info"
        actions={
          mainWindow && (
            <Button size="sm" variant="outline" className="h-7" onClick={() => setPage("instruments")}>
              Go to Instruments
            </Button>
          )
        }
      >
        The master contract is not loaded yet. Symbol search and charts need it.
      </Notice>,
    );
  }
  if (permissionMissing) {
    items.push(
      <Notice
        key="permission"
        tone="warning"
        actions={
          <Button size="sm" variant="outline" className="h-7" onClick={dismissPermission}>
            Dismiss
          </Button>
        }
      >
        {PERMISSION_SENTENCE}
      </Notice>,
    );
  }
  if (reconnectedAtMs !== null) {
    items.push(
      <Notice
        key="reconnect"
        tone="info"
        actions={
          <Button size="sm" variant="outline" className="h-7" onClick={() => setReconnected(null)}>
            Dismiss
          </Button>
        }
      >
        The live feed reconnected at {formatTimeIst(reconnectedAtMs)} IST. Recent bars were refreshed from history.
      </Notice>,
    );
  }
  if (items.length === 0) return null;
  return <div className="flex shrink-0 flex-col gap-2">{items}</div>;
}
