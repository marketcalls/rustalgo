// Turns a PlaceResult into one toast with a fixed sentence naming the cause
// and the next action; the broker's own text goes into the detail.
//
// LIVE results already carry the backend's full sentence plus "Kite says: ..."
// in `message`, so that text is the whole detail (no second sentence around
// it). Paper results carry only the engine's reason; the sentences here wrap
// it, and they are also the fallback when a message is missing.

import type { Mode, PlaceResult } from "./types";
import { toast } from "@/stores/toasts";

export type OrderVerb = "place" | "modify" | "cancel";

const NOUN: Record<OrderVerb, string> = {
  place: "Order",
  modify: "Modification",
  cancel: "Cancellation",
};

export interface ToastText {
  severity: "success" | "error" | "warning";
  title: string;
  detail: string;
}

/** The toast for a result (pure, for tests). */
export function placeResultText(verb: OrderVerb, mode: Mode, r: PlaceResult): ToastText {
  const noun = NOUN[verb];
  const where = mode === "live" ? "Zerodha" : "The paper engine";
  const modeWord = mode === "live" ? "LIVE" : "PAPER";
  const idText = r.orderId ? ` Order id ${r.orderId}.` : "";
  // Paper orders and modify or cancel of orders the app did not place carry no tag.
  const tagText = r.tag ? ` Tag ${r.tag}.` : "";
  const full = mode === "live" && r.message ? r.message.trim() : undefined;
  const lower = noun.toLowerCase();
  switch (r.outcome) {
    case "accepted":
      return {
        severity: "success",
        title: `${modeWord} ${lower} accepted`,
        detail: `${full ?? `${where} accepted it.`}${idText}${tagText}`,
      };
    case "rejected": {
      const reason = r.message ? `: ${r.message}` : ".";
      const type = r.errorType ? ` (${r.errorType})` : "";
      return {
        severity: "error",
        title: `${modeWord} ${lower} rejected`,
        detail: full ? `${full}${type}` : `${where} rejected it${reason} Fix the cause and try again.${type}`,
      };
    }
    case "notSent":
      return {
        severity: "error",
        title: `${modeWord} ${lower} not sent`,
        detail:
          full ??
          `It was not sent because Zerodha could not be reached. Check the connection and try again.${r.message ? ` ${r.message}` : ""}`,
      };
    case "unknown":
      return {
        severity: "warning",
        title: `${modeWord} ${lower} state unknown`,
        detail: `${
          full ?? "The connection dropped after it was sent, so it may have gone through. Check the Orders page before trying again."
        }${tagText}`,
      };
  }
}

export function toastPlaceResult(verb: OrderVerb, mode: Mode, r: PlaceResult): void {
  const t = placeResultText(verb, mode, r);
  toast(t.severity, t.title, t.detail);
}
