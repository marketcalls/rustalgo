import { describe, expect, it } from "vitest";

import { buildCalendar, calendarFor, marketCalendarFor, mcxExceptions, usOnStandardTime } from "./sessions";
import { ist } from "./testUtil";

describe("usOnStandardTime", () => {
  it("matches the Rust clock tests", () => {
    expect(usOnStandardTime("2026-12-10")).toBe(true);
    expect(usOnStandardTime("2026-03-07")).toBe(true);
    expect(usOnStandardTime("2026-03-08")).toBe(false);
    expect(usOnStandardTime("2026-10-31")).toBe(false);
    expect(usOnStandardTime("2026-11-01")).toBe(true);
    expect(usOnStandardTime("2026-07-01")).toBe(false);
  });
});

describe("calendars", () => {
  const NOW = ist(2026, 12, 11, 12, 0);

  it("MCX closes at 23:55 on US standard time dates and 23:30 otherwise", () => {
    const ex = mcxExceptions(NOW);
    expect(ex["2026-12-10"]).toEqual(["0900-2355"]);
    expect(ex["2026-07-01"]).toBeUndefined();
    expect(ex["2026-12-12"]).toBeUndefined(); // Saturday
    const mcx = buildCalendar("MCX", NOW);
    expect(mcx?.sessionAt(ist(2026, 12, 10, 23, 40) / 1000)).not.toBeNull();
    expect(mcx?.sessionAt(ist(2026, 7, 1, 23, 40) / 1000)).toBeNull();
    expect(mcx?.sessionAt(ist(2026, 7, 1, 23, 20) / 1000)).not.toBeNull();
  });

  it("NSE is open at 10:00 IST on a weekday and closed on Saturday", () => {
    const nse = calendarFor("NSE");
    expect(nse?.marketStatusAt(ist(2026, 12, 10, 10, 0) / 1000).phase).toBe("regular");
    expect(nse?.marketStatusAt(ist(2026, 12, 12, 10, 0) / 1000).phase).toBe("closed");
    expect(nse?.marketStatusAt(ist(2026, 12, 10, 9, 5) / 1000).phase).toBe("pre");
  });

  it("knows CDS hours and nothing for unknown exchanges", () => {
    expect(calendarFor("CDS")?.sessionAt(ist(2026, 12, 10, 16, 30) / 1000)).not.toBeNull();
    expect(calendarFor("NCO")).toBeNull();
  });
});

describe("marketCalendarFor", () => {
  it("falls back to 09:15 to 15:30 IST weekdays for exchanges without known hours", () => {
    const cal = marketCalendarFor("XYZ");
    const at = (h: number, m: number) => (Date.UTC(2026, 11, 14, h, m) - 330 * 60_000) / 1000;
    expect(cal.sessionAt(at(10, 0))).not.toBeNull();
    expect(cal.sessionAt(at(16, 0))).toBeNull();
    expect(marketCalendarFor("NSE")).toBe(calendarFor("NSE"));
  });
});
