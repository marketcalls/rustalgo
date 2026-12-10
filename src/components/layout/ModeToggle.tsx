// LIVE | PAPER segmented control. Switching to LIVE asks for confirmation.
// The control never updates optimistically: it shows "Switching" until
// set_mode replies, then applies the reply and invalidates every book view.

import { useState } from "react";

import { Segmented } from "@/components/common/Segmented";
import { ConfirmDialog } from "@/components/orders/ConfirmDialog";
import { setMode, toAppError } from "@/lib/ipc";
import type { Mode } from "@/lib/types";
import { useApp } from "@/stores/app";
import { invalidateAllBooks } from "@/stores/books";
import { toast, toastError } from "@/stores/toasts";

export function ModeToggle() {
  const mode = useApp((s) => s.mode);
  const switching = useApp((s) => s.modeSwitching);
  const [confirmLive, setConfirmLive] = useState(false);

  async function switchTo(target: Mode) {
    const app = useApp.getState();
    if (app.modeSwitching || app.mode === target) return;
    app.setModeSwitching(true);
    try {
      const actual = await setMode(target, app.mode);
      useApp.getState().setMode(actual);
      invalidateAllBooks();
      toast("info", actual === "live" ? "LIVE mode" : "PAPER mode", actual === "live" ? "Orders now go to Zerodha." : "Orders now go to the paper engine. Nothing is sent to Zerodha.");
    } catch (err) {
      const e = toAppError(err);
      if (e.kind === "staleExpectation" && (e.detail === "live" || e.detail === "paper")) {
        useApp.getState().setMode(e.detail);
        invalidateAllBooks();
      }
      toastError("Mode was not changed", e);
    } finally {
      useApp.getState().setModeSwitching(false);
      setConfirmLive(false);
    }
  }

  return (
    <div className="flex items-center gap-2">
      <Segmented<Mode>
        label="Trading mode"
        value={mode}
        disabled={switching}
        onChange={(v) => {
          if (v === "live") setConfirmLive(true);
          else void switchTo("paper");
        }}
        options={[
          { value: "live", label: "LIVE", activeClassName: "bg-mode-live text-mode-live-foreground shadow-xs", title: "Orders go to Zerodha" },
          { value: "paper", label: "PAPER", activeClassName: "bg-mode-paper text-mode-paper-foreground shadow-xs", title: "Orders go to the paper engine" },
        ]}
      />
      {switching && <span className="text-xs text-muted-foreground">Switching</span>}
      <ConfirmDialog
        open={confirmLive}
        onOpenChange={setConfirmLive}
        title="Switch to LIVE?"
        tone="live"
        description="LIVE: orders placed from now on are sent to Zerodha with real money."
        confirmLabel="Switch to LIVE"
        busyLabel="Switching"
        busy={switching}
        onConfirm={() => void switchTo("live")}
      >
        <p className="text-sm text-muted-foreground">
          Paper orders that are still working keep running in the paper engine. Books will show Zerodha data.
        </p>
      </ConfirmDialog>
    </div>
  );
}
