// Text navigation rail. Real buttons with aria-current on the active page.

import { PAGES, useApp } from "@/stores/app";
import { cn } from "@/lib/utils";

export function NavRail() {
  const page = useApp((s) => s.page);
  const setPage = useApp((s) => s.setPage);
  return (
    <nav aria-label="Pages" className="flex w-40 shrink-0 flex-col gap-0.5 border-r bg-card p-2">
      {PAGES.map((p) => {
        const active = p.id === page;
        return (
          <button
            key={p.id}
            type="button"
            aria-current={active ? "page" : undefined}
            onClick={() => setPage(p.id)}
            className={cn(
              "h-8 rounded-md px-3 text-left text-sm transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring",
              active
                ? "border-l-2 border-l-primary bg-accent font-semibold text-accent-foreground"
                : "text-muted-foreground hover:bg-accent/60 hover:text-foreground",
            )}
          >
            {p.label}
          </button>
        );
      })}
    </nav>
  );
}
