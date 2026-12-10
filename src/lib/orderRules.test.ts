import { describe, expect, it } from "vitest";

import { checkOrder, productsFor, type OrderFields } from "./orderRules";

const crude = { exchange: "MCX", lotSize: 1, tickSizePaise: 100, instrumentType: "FUT", tradable: true };
const nifty = { exchange: "NFO", lotSize: 75, tickSizePaise: 5, instrumentType: "CE", tradable: true };
const infy = { exchange: "NSE", lotSize: 1, tickSizePaise: 10, instrumentType: "EQ", tradable: true };

const base: OrderFields = {
  action: "BUY",
  quantity: 1,
  priceType: "LIMIT",
  product: "MIS",
  pricePaise: 512300,
  triggerPricePaise: null,
};

const fields = (o: Partial<OrderFields>, inst = crude) => checkOrder({ ...base, ...o }, inst).map((i) => i.field);

describe("checkOrder", () => {
  it("accepts a valid LIMIT order", () => {
    expect(checkOrder(base, crude)).toEqual([]);
  });
  it("checks lot multiples", () => {
    expect(fields({ quantity: 50 }, nifty)).toContain("quantity");
    expect(fields({ quantity: 150, pricePaise: 10005 }, nifty)).toEqual([]);
    expect(fields({ quantity: 0 })).toContain("quantity");
  });
  it("checks the tick size", () => {
    expect(fields({ pricePaise: 512350 })).toContain("price");
  });
  it("requires prices per price type", () => {
    expect(fields({ priceType: "MARKET", pricePaise: null })).toEqual([]);
    expect(fields({ priceType: "SL-M", pricePaise: null })).toContain("trigger");
    expect(fields({ priceType: "SL", triggerPricePaise: 512400 })).toContain("price");
    expect(fields({ priceType: "SL", triggerPricePaise: 512200 })).toEqual([]);
    expect(fields({ priceType: "SL", action: "SELL", triggerPricePaise: 512200 })).toContain("price");
  });
  it("allows CNC only for equity", () => {
    expect(fields({ product: "CNC" })).toContain("product");
    expect(fields({ product: "CNC", pricePaise: 150010 }, infy)).toEqual([]);
    expect(productsFor(infy)).toContain("CNC");
    expect(productsFor(crude)).not.toContain("CNC");
  });
  it("refuses indices", () => {
    expect(fields({}, { ...crude, exchange: "NSE_INDEX", tradable: false })).toContain("symbol");
  });
});
