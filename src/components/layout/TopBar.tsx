// Top bar: app name, status chips, LIVE | PAPER and Light | Dark controls,
// then the full-width mode strip.

import { ModeToggle } from "./ModeToggle";
import { StatusChips } from "./StatusChips";
import { ThemeToggle } from "./ThemeToggle";
import { useApp } from "@/stores/app";
import { cn } from "@/lib/utils";

export function TopBar() {
  return (
    <header className="flex h-12 shrink-0 items-center gap-4 border-b bg-card px-4">
      <span className="text-base font-semibold whitespace-nowrap">RustAlgo</span>
      <StatusChips />
      <div className="ml-auto flex items-center gap-3">
        <ModeToggle />
        <ThemeToggle />
      </div>
    </header>
  );
}

/** Thin strip under the top bar in the mode colour. The label sits on it for screen readers. */
export function ModeStrip() {
  const mode = useApp((s) => s.mode);
  return (
    <div
      role="note"
      aria-label={mode === "live" ? "LIVE mode" : "PAPER mode"}
      className={cn("h-1 w-full shrink-0", mode === "live" ? "bg-mode-live" : "bg-mode-paper")}
    />
  );
}
