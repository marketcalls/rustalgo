import type { Widget } from "openalgo-charts/widget";
import { describe, expect, it, vi } from "vitest";

import { defaultStartIndex, fenceLive, formatBarTimeIst, lastIndexAtOrBefore, parseIstDateTime, shiftSpeed, unfenceLive } from "./replay";
import { ist } from "./testUtil";

describe("replay helpers", () => {
  const bars = [10, 20, 30, 40].map((time) => ({ time }));

  it("finds the last bar at or before a time", () => {
    expect(lastIndexAtOrBefore(bars, 30)).toBe(2);
    expect(lastIndexAtOrBefore(bars, 35)).toBe(2);
    expect(lastIndexAtOrBefore(bars, 99)).toBe(3);
    expect(lastIndexAtOrBefore(bars, 5)).toBe(0);
  });

  it("starts 100 bars before the last bar by default", () => {
    expect(defaultStartIndex(500)).toBe(399);
    expect(defaultStartIndex(50)).toBe(0);
  });

  it("steps through the speeds and stops at the ends", () => {
    expect(shiftSpeed(1, 1)).toBe(2);
    expect(shiftSpeed(16, 1)).toBe(16);
    expect(shiftSpeed(0.5, -1)).toBe(0.5);
    expect(shiftSpeed(4, -1)).toBe(2);
  });

  it("reads and writes IST date and time", () => {
    expect(parseIstDateTime("2026-12-10 09:15")).toBe(ist(2026, 12, 10, 9, 15) / 1000);
    expect(parseIstDateTime("2026-12-10")).toBe(ist(2026, 12, 10) / 1000);
    expect(parseIstDateTime("10/12/2026")).toBeNull();
    expect(parseIstDateTime("2026-13-01 10:00")).toBeNull();
    expect(formatBarTimeIst(ist(2026, 12, 10, 9, 15) / 1000)).toBe("10 DEC 2026 09:15");
  });
});

describe("live fence", () => {
  it("pauses alerts with live data for the choose-start phase and resumes data before alerts", () => {
    const order: string[] = [];
    const widget = {
      isDestroyed: false,
      alerts: { setPaused: vi.fn((p: boolean) => order.push(`alerts ${p}`)) },
      dataController: { setPaused: vi.fn((p: boolean) => order.push(`data ${p}`)) },
    } as unknown as Widget;
    fenceLive(widget);
    unfenceLive(widget);
    expect(order).toEqual(["alerts true", "data true", "data false", "alerts false"]);
  });
});
