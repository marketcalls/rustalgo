import { describe, expect, it } from "vitest";

import { bucketStart, mergePrice, type Bar } from "./candles";

// 2026-12-10 09:00:00 IST is 03:30:00 UTC.
const ist = (h: number, m: number, s = 0) => Date.UTC(2026, 11, 10, h - 5, m - 30, s);

describe("bucketStart", () => {
  it("aligns minute candles", () => {
    expect(bucketStart(ist(10, 15, 42), "minute", "MCX")).toBe(ist(10, 15));
  });
  it("anchors NSE 30 minute candles at 09:15", () => {
    expect(bucketStart(ist(10, 0), "30minute", "NFO")).toBe(ist(9, 45));
    expect(bucketStart(ist(9, 20), "60minute", "NSE")).toBe(ist(9, 15));
  });
  it("anchors MCX hourly candles at 09:00", () => {
    expect(bucketStart(ist(23, 10), "60minute", "MCX")).toBe(ist(23, 0));
  });
  it("puts day candles at IST midnight", () => {
    expect(bucketStart(ist(14, 0), "day", "MCX")).toBe(ist(0, 0));
  });
});

describe("mergePrice", () => {
  it("updates the last bar and appends new ones", () => {
    const bars: Bar[] = [{ t: ist(10, 15), o: 100, h: 110, l: 95, c: 105, v: 10 }];
    expect(mergePrice(bars, ist(10, 15, 30), 120, 5, "minute", "MCX")).toBe(bars[0]);
    expect(bars[0]).toMatchObject({ h: 120, c: 120, v: 15 });
    const added = mergePrice(bars, ist(10, 16, 1), 90, 2, "minute", "MCX");
    expect(added).toMatchObject({ t: ist(10, 16), o: 90, h: 90, l: 90, c: 90, v: 2 });
    expect(bars).toHaveLength(2);
  });
  it("ignores old prices and zero prices", () => {
    const bars: Bar[] = [{ t: ist(10, 15), o: 100, h: 110, l: 95, c: 105, v: 10 }];
    expect(mergePrice(bars, ist(10, 14), 120, 0, "minute", "MCX")).toBeNull();
    expect(mergePrice(bars, ist(10, 15, 5), 0, 0, "minute", "MCX")).toBeNull();
  });
});

describe("sessionOpenOffsetMs", () => {
  it("opens CDS and BCD at 09:00 and NSE at 09:15", () => {
    expect(bucketStart(ist(10, 5), "60minute", "CDS")).toBe(ist(10, 0));
    expect(bucketStart(ist(10, 5), "60minute", "BCD")).toBe(ist(10, 0));
    expect(bucketStart(ist(10, 5), "60minute", "NSE")).toBe(ist(9, 15));
  });
});
