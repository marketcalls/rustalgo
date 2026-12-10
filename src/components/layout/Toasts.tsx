// Toast stack, bottom right. Severity is a text prefix plus a coloured left
// border. Four visible at most; the rest are counted.

import { Button } from "@/components/ui/button";
import { formatTimeIst } from "@/lib/format";
import { cn } from "@/lib/utils";
import { MAX_VISIBLE_TOASTS, useToasts, type ToastTone } from "@/stores/toasts";

const PREFIX: Record<ToastTone, string> = {
  info: "Info",
  success: "Done",
  warning: "Warning",
  error: "Error",
  critical: "Critical",
};

const BORDER: Record<ToastTone, string> = {
  info: "border-l-info",
  success: "border-l-success",
  warning: "border-l-warning",
  error: "border-l-loss",
  critical: "border-l-loss",
};

export function Toasts() {
  const toasts = useToasts((s) => s.toasts);
  const dismiss = useToasts((s) => s.dismiss);
  const clear = useToasts((s) => s.clear);
  const visible = toasts.slice(-MAX_VISIBLE_TOASTS);
  const hidden = toasts.length - visible.length;

  return (
    <div className="pointer-events-none fixed right-4 bottom-4 z-[60] flex w-96 flex-col gap-2" aria-live="polite">
      {hidden > 0 && (
        <div className="pointer-events-auto flex items-center justify-between rounded-md border bg-card px-3 py-2 text-xs shadow-md">
          <span>
            {hidden} more {hidden === 1 ? "alert" : "alerts"}
          </span>
          <Button size="sm" variant="ghost" className="h-6 px-2 text-xs" onClick={clear}>
            Dismiss all
          </Button>
        </div>
      )}
      {visible.map((t) => (
        <div
          key={t.id}
          role={t.tone === "critical" ? "alert" : "status"}
          className={cn(
            "pointer-events-auto flex flex-col gap-1 rounded-md border border-l-4 bg-card px-3 py-2 text-sm shadow-md",
            BORDER[t.tone],
          )}
        >
          <div className="flex items-start gap-2">
            <p className="flex-1 font-medium">
              <span className={cn("mr-1", t.tone === "error" || t.tone === "critical" ? "text-loss" : "text-muted-foreground")}>
                {PREFIX[t.tone]}:
              </span>
              {t.title}
            </p>
            <button
              type="button"
              onClick={() => dismiss(t.id)}
              className="rounded px-1.5 text-xs text-muted-foreground outline-none hover:bg-accent hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
            >
              Dismiss
            </button>
          </div>
          {t.detail && <p className="text-xs break-words text-muted-foreground">{t.detail}</p>}
          <p className="text-xs text-muted-foreground tabular-nums">{formatTimeIst(t.atMs)}</p>
        </div>
      ))}
    </div>
  );
}
