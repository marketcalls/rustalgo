// Top bar status chips: Kite session, master contract, market data feed.
// Each chip is a button that opens the page where the item is managed.

import { Chip, type ChipTone } from "@/components/common/Chip";
import { formatCount, formatHmIst, formatTimeIst } from "@/lib/format";
import type { InstrumentsStatus, MdStatus, SessionView } from "@/lib/types";
import { useApp, type PageId } from "@/stores/app";

export function kiteChip(s: SessionView): { text: string; tone: ChipTone; title: string } {
  const who = s.userId ?? s.userShortname ?? "";
  switch (s.state) {
    case "active":
      return { text: `Kite: ${who || "logged in"}`, tone: "success", title: "Kite session active." };
    case "unverified":
      return {
        text: `Kite: checking${who ? ` ${who}` : ""}`,
        tone: "warning",
        title: s.message ?? "The saved session could not be checked yet. It is checked again on the next action.",
      };
    case "loggingIn":
      return { text: "Kite: logging in", tone: "info", title: "Finish the login in the Kite login window." };
    case "exchanging":
      return { text: "Kite: logging in", tone: "info", title: "Completing the login with Zerodha." };
    case "expired":
      return { text: "Kite: session expired", tone: "danger", title: "Log in again from Settings." };
    default:
      return { text: "Kite: not logged in", tone: "muted", title: "Log in from Settings." };
  }
}

const PHASE: Record<string, string> = {
  downloading: "downloading",
  parsing: "reading",
  saving: "saving",
  indexing: "indexing",
};

export function instrumentsChip(s: InstrumentsStatus): { text: string; tone: ChipTone; title: string } {
  if (s.state === "running") {
    const phase = s.progress ? (PHASE[s.progress.phase] ?? "downloading") : "downloading";
    return { text: `Instruments: ${phase}`, tone: "info", title: "The master contract is being downloaded." };
  }
  if ((s.rows ?? 0) > 0 && s.lastSuccessAtMs !== undefined) {
    const fresh = s.freshness === "fresh";
    return {
      text: `Instruments: ${formatCount(s.rows)} (${formatHmIst(s.lastSuccessAtMs)})`,
      tone: s.state === "failed" ? "danger" : fresh ? "success" : "warning",
      title:
        s.state === "failed"
          ? `The last download failed; the previous master contract is in use. ${s.error ?? ""}`.trim()
          : fresh
            ? `Downloaded today at ${formatTimeIst(s.lastSuccessAtMs)} IST.`
            : "The master contract is not from today after 08:30 IST. Download it again from the Instruments page.",
    };
  }
  return {
    text: "Instruments: not loaded",
    tone: s.state === "failed" ? "danger" : "muted",
    title: s.error ?? "The master contract downloads after login.",
  };
}

export function feedChip(s: MdStatus): { text: string; tone: ChipTone; title: string } {
  switch (s.state) {
    case "live":
      return {
        text: "Feed: live",
        tone: "success",
        title: `Connected${s.connectedAtMs ? ` since ${formatTimeIst(s.connectedAtMs)} IST` : ""}. ${s.subscriptionCount} instruments subscribed.`,
      };
    case "connecting":
      return { text: "Feed: connecting", tone: "info", title: "Connecting to the Kite market data feed." };
    case "backoff":
      return {
        text: `Feed: reconnecting (${s.reconnectAttempt})`,
        tone: "warning",
        title: s.message ?? "The feed dropped and is reconnecting.",
      };
    case "authRejected":
      return { text: "Feed: refused", tone: "danger", title: s.message ?? "Kite refused the feed connection. Log in again." };
    default:
      return { text: "Feed: off", tone: "muted", title: s.message ?? "The feed starts after login." };
  }
}

type ChipView = { text: string; tone: ChipTone; title: string };

function ChipButton({ chip, page }: { chip: ChipView; page: PageId }) {
  const setPage = useApp((s) => s.setPage);
  return (
    <button type="button" className="rounded-md outline-none focus-visible:ring-2 focus-visible:ring-ring" onClick={() => setPage(page)}>
      <Chip tone={chip.tone} dot title={chip.title}>
        {chip.text}
      </Chip>
    </button>
  );
}

export type StatusChipId = "kite" | "instruments" | "feed";

const ALL_CHIPS: readonly StatusChipId[] = ["kite", "instruments", "feed"];

const CHIP_PAGE: Record<StatusChipId, PageId> = { kite: "settings", instruments: "instruments", feed: "dashboard" };

interface StatusChipsProps {
  /**
   * False draws plain chips without buttons (a pop-out chart window has no
   * pages to open).
   */
  interactive?: boolean;
  /** The chips to draw, in order; all three when not given. */
  show?: readonly StatusChipId[];
}

export function StatusChips({ interactive = true, show = ALL_CHIPS }: StatusChipsProps = {}) {
  const session = useApp((s) => s.session);
  const instruments = useApp((s) => s.instruments);
  const md = useApp((s) => s.md);
  const chips: Record<StatusChipId, ChipView> = {
    kite: kiteChip(session),
    instruments: instrumentsChip(instruments),
    feed: feedChip(md),
  };
  return (
    <div className="flex items-center gap-2" aria-live="polite">
      {show.map((id) =>
        interactive ? (
          <ChipButton key={id} chip={chips[id]} page={CHIP_PAGE[id]} />
        ) : (
          <Chip key={id} tone={chips[id].tone} dot title={chips[id].title}>
            {chips[id].text}
          </Chip>
        ),
      )}
    </div>
  );
}
