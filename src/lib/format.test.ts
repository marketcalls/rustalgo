import { describe, expect, it } from "vitest";

import {
  MISSING,
  formatCount,
  formatDateTimeIst,
  formatHmIst,
  formatPaise,
  formatPct,
  formatPnl,
  formatSignedCount,
  formatTimeIst,
  groupIndian,
  istMidnightMs,
  isTickMultiple,
  paiseToInput,
  parseRupeesToPaise,
  pnlTone,
  roundToTick,
} from "./format";

describe("Indian grouping", () => {
  it("groups the last three digits then pairs", () => {
    expect(groupIndian("1")).toBe("1");
    expect(groupIndian("999")).toBe("999");
    expect(groupIndian("1000")).toBe("1,000");
    expect(groupIndian("100000")).toBe("1,00,000");
    expect(groupIndian("10000000")).toBe("1,00,00,000");
    expect(groupIndian("123456789")).toBe("12,34,56,789");
  });
});

describe("formatPaise", () => {
  it("formats paise as rupees with two decimals", () => {
    expect(formatPaise(0)).toBe("0.00");
    expect(formatPaise(5)).toBe("0.05");
    expect(formatPaise(1234567890)).toBe("1,23,45,678.90");
    expect(formatPaise(1000000000)).toBe("1,00,00,000.00");
    expect(formatPaise(12345678900)).toBe("12,34,56,789.00");
    expect(formatPaise(-273000)).toBe("-2,730.00");
  });
  it("shows missing values as --, never 0", () => {
    expect(formatPaise(undefined)).toBe(MISSING);
    expect(formatPaise(null)).toBe(MISSING);
    expect(formatPaise(Number.NaN)).toBe(MISSING);
  });
});

describe("formatPnl", () => {
  it("adds an explicit sign and keeps zero neutral", () => {
    expect(formatPnl(135000)).toBe("+1,350.00");
    expect(formatPnl(-273000)).toBe("-2,730.00");
    expect(formatPnl(0)).toBe("0.00");
    expect(formatPnl(undefined)).toBe(MISSING);
  });
  it("classifies the tone", () => {
    expect(pnlTone(1)).toBe("profit");
    expect(pnlTone(-1)).toBe("loss");
    expect(pnlTone(0)).toBe("neutral");
    expect(pnlTone(undefined)).toBe("neutral");
  });
});

describe("counts and percent", () => {
  it("formats counts", () => {
    expect(formatCount(127375)).toBe("1,27,375");
    expect(formatCount(-1500)).toBe("-1,500");
    expect(formatCount(undefined)).toBe(MISSING);
    expect(formatSignedCount(3)).toBe("+3");
    expect(formatSignedCount(-2)).toBe("-2");
    expect(formatSignedCount(0)).toBe("0");
  });
  it("formats percent with sign", () => {
    expect(formatPct(1.234)).toBe("+1.23%");
    expect(formatPct(-0.5)).toBe("-0.50%");
    expect(formatPct(0)).toBe("0.00%");
    expect(formatPct(0.001)).toBe("0.00%");
    expect(formatPct(undefined)).toBe(MISSING);
  });
});

describe("IST times", () => {
  // 2026-12-10 04:45:30 UTC is 10:15:30 IST.
  const t = Date.UTC(2026, 11, 10, 4, 45, 30);
  it("formats HH:MM:SS in IST regardless of the OS zone", () => {
    expect(formatTimeIst(t)).toBe("10:15:30");
    expect(formatHmIst(t)).toBe("10:15");
    expect(formatDateTimeIst(t)).toBe("2026-12-10 10:15:30");
    expect(formatTimeIst(undefined)).toBe(MISSING);
  });
  it("rolls the date at IST midnight", () => {
    // 2026-12-10 18:30:00 UTC is 2026-12-11 00:00:00 IST.
    const m = Date.UTC(2026, 11, 10, 18, 30, 0);
    expect(formatDateTimeIst(m)).toBe("2026-12-11 00:00:00");
    expect(istMidnightMs(m + 5000)).toBe(m);
  });
});

describe("rupee input parsing", () => {
  it("parses into integer paise", () => {
    expect(parseRupeesToPaise("5123.4")).toBe(512340);
    expect(parseRupeesToPaise("5,123.45")).toBe(512345);
    expect(parseRupeesToPaise(" 12 ")).toBe(1200);
    expect(parseRupeesToPaise("0.05")).toBe(5);
    expect(parseRupeesToPaise(".5")).toBe(50);
  });
  it("refuses invalid text", () => {
    expect(parseRupeesToPaise("")).toBeNull();
    expect(parseRupeesToPaise("abc")).toBeNull();
    expect(parseRupeesToPaise("1.234")).toBeNull();
    expect(parseRupeesToPaise("-5")).toBeNull();
  });
  it("round trips through paiseToInput", () => {
    expect(paiseToInput(512340)).toBe("5123.40");
    expect(parseRupeesToPaise(paiseToInput(512345))).toBe(512345);
    expect(paiseToInput(undefined)).toBe("");
  });
});

describe("ticks", () => {
  it("rounds to the tick", () => {
    expect(roundToTick(512343, 5)).toBe(512345);
    expect(roundToTick(512343, 5, "down")).toBe(512340);
    expect(roundToTick(512341, 5, "up")).toBe(512345);
    expect(roundToTick(512343, undefined)).toBe(512343);
  });
  it("checks tick multiples", () => {
    expect(isTickMultiple(512345, 5)).toBe(true);
    expect(isTickMultiple(512343, 5)).toBe(false);
    expect(isTickMultiple(512343, undefined)).toBe(true);
  });
});
