// Segmented text control (for example "LIVE | PAPER" and "Light | Dark").
// Real buttons in a radiogroup-like group; the active segment is marked with
// aria-pressed and a filled background.

import { cn } from "@/lib/utils";

export interface SegmentOption<T extends string> {
  value: T;
  label: string;
  /** Classes applied when this option is active (defaults to the primary fill). */
  activeClassName?: string;
  title?: string;
}

interface SegmentedProps<T extends string> {
  value: T;
  options: SegmentOption<T>[];
  onChange: (v: T) => void;
  disabled?: boolean;
  label: string;
  className?: string;
  size?: "sm" | "md";
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  disabled,
  label,
  className,
  size = "sm",
}: SegmentedProps<T>) {
  return (
    <div role="group" aria-label={label} className={cn("inline-flex rounded-md border bg-muted p-0.5", className)}>
      {options.map((o) => {
        const active = o.value === value;
        return (
          <button
            key={o.value}
            type="button"
            title={o.title}
            aria-pressed={active}
            disabled={disabled}
            onClick={() => {
              if (!active) onChange(o.value);
            }}
            className={cn(
              "rounded-[calc(var(--radius)-3px)] px-2.5 text-xs font-semibold transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-60",
              size === "sm" ? "h-6" : "h-8 px-3 text-sm",
              active
                ? (o.activeClassName ?? "bg-background text-foreground shadow-xs")
                : "text-muted-foreground hover:text-foreground",
            )}
          >
            {o.label}
          </button>
        );
      })}
    </div>
  );
}
