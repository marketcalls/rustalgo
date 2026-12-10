// Styled native select. The open indicator is a CSS triangle drawn with
// borders, not an icon.

import type * as React from "react";

import { cn } from "@/lib/utils";

export function NativeSelect({ className, children, ...props }: React.ComponentProps<"select">) {
  return (
    <div className={cn("relative inline-flex w-full", className)}>
      <select
        className="h-9 w-full appearance-none rounded-md border border-input bg-background pr-8 pl-3 text-sm shadow-xs outline-none focus-visible:border-ring focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:cursor-not-allowed disabled:opacity-50 aria-invalid:border-destructive"
        {...props}
      >
        {children}
      </select>
      <span
        aria-hidden="true"
        className="pointer-events-none absolute top-1/2 right-3 size-0 -translate-y-1/4 border-x-[5px] border-t-[5px] border-x-transparent border-t-muted-foreground"
      />
    </div>
  );
}
