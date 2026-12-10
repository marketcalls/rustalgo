import { describe, expect, it } from "vitest";

import { placeResultText } from "./orderResult";

describe("placeResultText", () => {
  it("uses the backend sentence alone for LIVE results", () => {
    const message =
      "The order was not sent because Kite could not be reached. Check the connection and try again. Kite says: timeout";
    const t = placeResultText("place", "live", { outcome: "notSent", tag: "AAMT00000001", message });
    expect(t.detail).toBe(message);
    const r = placeResultText("place", "live", {
      outcome: "rejected",
      tag: "AAMT00000002",
      message: "Kite rejected the order. Read Kite's reason, correct the order and try again. Kite says: X",
      errorType: "InputException",
    });
    expect(r.detail.match(/rejected/g)?.length).toBe(1);
    expect(r.detail).not.toContain("Fix the cause");
  });

  it("wraps the paper engine reason", () => {
    const t = placeResultText("place", "paper", {
      outcome: "rejected",
      tag: "",
      message: "Not enough paper funds.",
      errorType: "PaperRejected",
    });
    expect(t.detail).toBe("The paper engine rejected it: Not enough paper funds. Fix the cause and try again. (PaperRejected)");
  });
});
