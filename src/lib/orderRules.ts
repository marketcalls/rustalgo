// Client-side order checks (spec section 8). The backend runs the same rules
// again; these only give early, field-level feedback in the ticket and the
// modify dialog. All prices are integer paise.

import { formatPaise, isTickMultiple } from "./format";
import type { Action, PriceType, Product, SymbolRow } from "./types";

export const PRICE_TYPES: PriceType[] = ["LIMIT", "MARKET", "SL", "SL-M"];

export type InstrumentRules = Pick<SymbolRow, "exchange" | "lotSize" | "tickSizePaise" | "instrumentType" | "tradable">;

export interface OrderFields {
  action: Action;
  quantity: number | null;
  priceType: PriceType;
  product: Product;
  pricePaise: number | null;
  triggerPricePaise: number | null;
}

export type OrderField = "quantity" | "price" | "trigger" | "product" | "symbol";

export interface FieldIssue {
  field: OrderField;
  message: string;
}

export function needsPrice(t: PriceType): boolean {
  return t === "LIMIT" || t === "SL";
}

export function needsTrigger(t: PriceType): boolean {
  return t === "SL" || t === "SL-M";
}

export function isIndexExchange(exchange: string): boolean {
  return exchange.toUpperCase().endsWith("_INDEX");
}

export function isEquity(inst: Pick<SymbolRow, "exchange" | "instrumentType">): boolean {
  const ex = inst.exchange.toUpperCase();
  return (ex === "NSE" || ex === "BSE") && inst.instrumentType.toUpperCase() === "EQ";
}

/** Products offered for an instrument: CNC only for NSE or BSE equity. */
export function productsFor(inst: Pick<SymbolRow, "exchange" | "instrumentType"> | undefined): Product[] {
  if (!inst) return ["MIS", "NRML"];
  return isEquity(inst) ? ["CNC", "MIS"] : ["MIS", "NRML"];
}

/** Returns every problem with the order; empty means it can be sent. */
export function checkOrder(o: OrderFields, inst: InstrumentRules | undefined): FieldIssue[] {
  const issues: FieldIssue[] = [];
  if (!inst) {
    issues.push({ field: "symbol", message: "Choose an instrument." });
    return issues;
  }
  if (isIndexExchange(inst.exchange)) {
    issues.push({ field: "symbol", message: "Indices cannot be traded. Choose a future, option or stock." });
  } else if (!inst.tradable) {
    issues.push({ field: "symbol", message: "This instrument is not tradable in Phase 1." });
  }

  const lot = inst.lotSize > 0 ? inst.lotSize : 1;
  if (o.quantity === null || !Number.isInteger(o.quantity) || o.quantity <= 0) {
    issues.push({ field: "quantity", message: "Enter a whole quantity above zero." });
  } else if (o.quantity % lot !== 0) {
    issues.push({ field: "quantity", message: `Quantity must be a multiple of the lot size ${lot}.` });
  }

  const tick = inst.tickSizePaise;
  const tickText = tick ? formatPaise(tick) : undefined;
  if (needsPrice(o.priceType)) {
    if (o.pricePaise === null || o.pricePaise <= 0) {
      issues.push({ field: "price", message: "Enter a price above zero." });
    } else if (!isTickMultiple(o.pricePaise, tick)) {
      issues.push({ field: "price", message: `Price must be a multiple of the tick size ${tickText}.` });
    }
  }
  if (needsTrigger(o.priceType)) {
    if (o.triggerPricePaise === null || o.triggerPricePaise <= 0) {
      issues.push({ field: "trigger", message: "Enter a trigger price above zero." });
    } else if (!isTickMultiple(o.triggerPricePaise, tick)) {
      issues.push({ field: "trigger", message: `Trigger must be a multiple of the tick size ${tickText}.` });
    }
  }
  if (o.priceType === "SL" && o.pricePaise !== null && o.triggerPricePaise !== null && o.pricePaise > 0 && o.triggerPricePaise > 0) {
    if (o.action === "BUY" && o.pricePaise < o.triggerPricePaise) {
      issues.push({ field: "price", message: "For a BUY stop loss the limit price must be at or above the trigger." });
    }
    if (o.action === "SELL" && o.pricePaise > o.triggerPricePaise) {
      issues.push({ field: "price", message: "For a SELL stop loss the limit price must be at or below the trigger." });
    }
  }
  if (o.product === "CNC" && !isEquity(inst)) {
    issues.push({ field: "product", message: "CNC is only for NSE or BSE equity." });
  }
  return issues;
}

/** Quantity unit words: MCX counts lots, everything else counts units. */
export function quantityHint(inst: Pick<SymbolRow, "exchange" | "lotSize"> | undefined, qty: number | null): string {
  if (!inst) return "";
  if (inst.exchange.toUpperCase() === "MCX") {
    return `MCX quantity is in lots (lot size ${inst.lotSize} as Kite counts it).`;
  }
  const lots = qty && inst.lotSize > 0 && qty % inst.lotSize === 0 ? ` = ${qty / inst.lotSize} lot${qty / inst.lotSize === 1 ? "" : "s"}` : "";
  return `Lot size ${inst.lotSize}${lots}.`;
}
