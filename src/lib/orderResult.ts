// Turns a PlaceResult into one toast with a fixed sentence naming the cause
// and the next action; the broker's own text goes into the detail.

import type { Mode, PlaceResult } from "./types";
import { toast } from "@/stores/toasts";

export type OrderVerb = "place" | "modify" | "cancel";

const NOUN: Record<OrderVerb, string> = {
  place: "Order",
  modify: "Modification",
  cancel: "Cancellation",
};

export function toastPlaceResult(verb: OrderVerb, mode: Mode, r: PlaceResult): void {
  const noun = NOUN[verb];
  const where = mode === "live" ? "Zerodha" : "The paper engine";
  const modeWord = mode === "live" ? "LIVE" : "PAPER";
  const idText = r.orderId ? ` Order id ${r.orderId}.` : "";
  switch (r.outcome) {
    case "accepted":
      toast("success", `${modeWord} ${noun.toLowerCase()} accepted`, `${where} accepted it.${idText} Tag ${r.tag}.`);
      return;
    case "rejected": {
      const reason = r.message ? `: ${r.message}` : ".";
      toast(
        "error",
        `${modeWord} ${noun.toLowerCase()} rejected`,
        `${where} rejected it${reason} Fix the cause and try again.${r.errorType ? ` (${r.errorType})` : ""}`,
      );
      return;
    }
    case "notSent":
      toast(
        "error",
        `${modeWord} ${noun.toLowerCase()} not sent`,
        `It was not sent because Zerodha could not be reached. Check the connection and try again.${r.message ? ` ${r.message}` : ""}`,
      );
      return;
    case "unknown":
      toast(
        "warning",
        `${modeWord} ${noun.toLowerCase()} state unknown`,
        `The connection dropped after it was sent, so it may have gone through. Check the Orders page before trying again. Tag ${r.tag}.`,
      );
      return;
  }
}
