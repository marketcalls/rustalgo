// Test order ticket (spec section 8). react-hook-form plus a zod schema built
// for the chosen instrument (lot size, tick size, CNC rule, SL side rule).
// LIVE orders go through a confirmation dialog with the full summary; PAPER
// orders are sent at once and the footer says where they go. The mode is
// read at submit time and passed explicitly; if it changes while the LIVE
// dialog is open, the order is not sent.

import { zodResolver } from "@hookform/resolvers/zod";
import { useEffect, useMemo, useRef, useState } from "react";
import { useForm, useWatch } from "react-hook-form";
import { z } from "zod";

import { ModeChip } from "@/components/common/Chip";
import { NativeSelect } from "@/components/common/NativeSelect";
import { Segmented } from "@/components/common/Segmented";
import { SymbolSearch } from "@/components/market/SymbolSearch";
import { ConfirmDialog, SummaryList } from "@/components/orders/ConfirmDialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { formatCount, formatPaise, paiseToInput, parseRupeesToPaise, roundToTick } from "@/lib/format";
import { mdSubscribe, mdUnsubscribe, placeOrder, toAppError } from "@/lib/ipc";
import { toastPlaceResult } from "@/lib/orderResult";
import {
  PRICE_TYPES,
  checkOrder,
  needsPrice,
  needsTrigger,
  productsFor,
  quantityHint,
  type OrderField,
} from "@/lib/orderRules";
import type { Action, Mode, OrderRequest, PriceType, Product, SymbolRow } from "@/lib/types";
import { cn } from "@/lib/utils";
import { instrumentsReady, isSessionActive, useApp } from "@/stores/app";
import { instrumentKey, useTick } from "@/stores/ticks";
import { toast, toastError } from "@/stores/toasts";

interface TicketValues {
  action: Action;
  quantity: string;
  priceType: PriceType;
  product: Product;
  price: string;
  trigger: string;
}

const PRICE_TEXT_ERROR = "Enter a price in rupees with at most two decimals.";

function parseQty(text: string): number | null {
  const t = text.trim();
  return /^\d+$/.test(t) ? Number.parseInt(t, 10) : null;
}

/** Schema for one instrument. Symbol-level problems are handled outside the form. */
function ticketSchema(inst: SymbolRow | undefined) {
  return z
    .object({
      action: z.enum(["BUY", "SELL"]),
      quantity: z.string(),
      priceType: z.enum(["MARKET", "LIMIT", "SL", "SL-M"]),
      product: z.enum(["MIS", "NRML", "CNC"]),
      price: z.string(),
      trigger: z.string(),
    })
    .superRefine((v, ctx) => {
      const badText = new Set<OrderField>();
      const price = needsPrice(v.priceType) ? parseRupeesToPaise(v.price) : null;
      const trigger = needsTrigger(v.priceType) ? parseRupeesToPaise(v.trigger) : null;
      if (needsPrice(v.priceType) && v.price.trim() !== "" && price === null) {
        badText.add("price");
        ctx.addIssue({ code: "custom", path: ["price"], message: PRICE_TEXT_ERROR });
      }
      if (needsTrigger(v.priceType) && v.trigger.trim() !== "" && trigger === null) {
        badText.add("trigger");
        ctx.addIssue({ code: "custom", path: ["trigger"], message: PRICE_TEXT_ERROR });
      }
      const issues = checkOrder(
        {
          action: v.action,
          quantity: parseQty(v.quantity),
          priceType: v.priceType,
          product: v.product,
          pricePaise: price,
          triggerPricePaise: trigger,
        },
        inst,
      );
      for (const i of issues) {
        if (i.field === "symbol" || badText.has(i.field)) continue;
        ctx.addIssue({ code: "custom", path: [i.field], message: i.message });
      }
    });
}

function toRequest(inst: SymbolRow, v: TicketValues): OrderRequest {
  const req: OrderRequest = {
    symbol: inst.symbol,
    exchange: inst.exchange,
    action: v.action,
    quantity: parseQty(v.quantity) ?? 0,
    priceType: v.priceType,
    product: v.product,
  };
  if (needsPrice(v.priceType)) req.pricePaise = parseRupeesToPaise(v.price) ?? undefined;
  if (needsTrigger(v.priceType)) req.triggerPricePaise = parseRupeesToPaise(v.trigger) ?? undefined;
  return req;
}

function FieldError({ id, message }: { id: string; message?: string }) {
  if (!message) return null;
  return (
    <p id={id} className="text-xs text-loss">
      {message}
    </p>
  );
}

export function OrderTicket({ dashboardInstrument }: { dashboardInstrument?: SymbolRow }) {
  const mode = useApp((s) => s.mode);
  const modeSwitching = useApp((s) => s.modeSwitching);
  const session = useApp((s) => s.session);
  const instruments = useApp((s) => s.instruments);
  const [picked, setPicked] = useState<SymbolRow | undefined>();
  const [changing, setChanging] = useState(false);
  const [sending, setSending] = useState(false);
  const [pending, setPending] = useState<{ mode: Mode; order: OrderRequest } | null>(null);

  // The ticket follows the dashboard instrument until the user picks another one.
  const inst = picked ?? dashboardInstrument;
  const tick = useTick(inst);
  const instKey = inst ? instrumentKey(inst) : "";
  const dashKey = dashboardInstrument ? instrumentKey(dashboardInstrument) : "";

  useEffect(() => {
    setPicked(undefined);
  }, [dashKey]);

  // A ticket instrument that is not the dashboard instrument gets its own
  // full-mode subscription (owner quotePanel) for the bid and ask prefill.
  useEffect(() => {
    if (!picked || instrumentKey(picked) === dashKey || !isSessionActive(session)) return;
    const items = [{ symbol: picked.symbol, exchange: picked.exchange }];
    mdSubscribe(items, "full", "quotePanel").catch((e) => toastError("Quotes for the ticket symbol are not available", toAppError(e)));
    return () => {
      mdUnsubscribe(items, "quotePanel").catch(() => undefined);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [picked?.symbol, picked?.exchange, dashKey, session.state, session.generation]);

  const schema = useMemo(() => ticketSchema(inst), [inst]);
  const form = useForm<TicketValues>({
    resolver: zodResolver(schema),
    mode: "onChange",
    defaultValues: {
      action: "BUY",
      quantity: inst ? String(inst.lotSize || 1) : "1",
      priceType: "LIMIT",
      product: "MIS",
      price: "",
      trigger: "",
    },
  });
  const { register, handleSubmit, setValue, control, formState, getFieldState } = form;
  const action = useWatch({ control, name: "action" });
  const priceType = useWatch({ control, name: "priceType" });
  const product = useWatch({ control, name: "product" });
  const qtyText = useWatch({ control, name: "quantity" });

  const products = productsFor(inst);
  const bestBid = tick?.depth?.buy.find((l) => l.pricePaise > 0)?.pricePaise;
  const bestAsk = tick?.depth?.sell.find((l) => l.pricePaise > 0)?.pricePaise;
  const fallback = tick && tick.ltpPaise > 0 ? tick.ltpPaise : undefined;
  const sidePrice = (action === "BUY" ? bestBid : bestAsk) ?? fallback;

  // New instrument: reset quantity to one lot, clear prices, keep a valid product.
  const prefilledFor = useRef<string | null>(null);
  useEffect(() => {
    if (!inst) return;
    setValue("quantity", String(inst.lotSize || 1), { shouldDirty: false });
    form.resetField("price", { defaultValue: "" });
    form.resetField("trigger", { defaultValue: "" });
    if (!productsFor(inst).includes(form.getValues("product"))) setValue("product", productsFor(inst)[0]);
    prefilledFor.current = null;
    form.clearErrors();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instKey]);

  // Prefill the LIMIT price once per (instrument, side) from the best bid
  // (BUY) or best ask (SELL), rounded to the tick, unless the user typed one.
  useEffect(() => {
    const target = `${instKey}:${action}`;
    if (!inst || sidePrice === undefined || prefilledFor.current === target) return;
    if (getFieldState("price").isDirty) return;
    prefilledFor.current = target;
    setValue("price", paiseToInput(roundToTick(sidePrice, inst.tickSizePaise)), { shouldValidate: true });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [instKey, action, sidePrice]);

  const ready = instrumentsReady(instruments);
  const symbolIssue = inst ? checkOrder({ action, quantity: 1, priceType: "MARKET", product, pricePaise: null, triggerPricePaise: null }, inst).find((i) => i.field === "symbol") : undefined;
  let disabledReason: string | undefined;
  if (!ready) disabledReason = "The order ticket is off until the master contract is loaded. Download it from the Instruments page.";
  else if (!inst) disabledReason = "Choose an instrument to trade.";
  else if (symbolIssue) disabledReason = symbolIssue.message;
  else if (modeSwitching) disabledReason = "The mode is switching. Wait for it to finish.";
  else if (mode === "live" && !isSessionActive(session)) disabledReason = "LIVE orders need an active Kite session. Log in from Settings.";

  async function send(m: Mode, order: OrderRequest) {
    setSending(true);
    try {
      const r = await placeOrder(m, order);
      toastPlaceResult("place", m, r);
    } catch (err) {
      toastError(`${m === "live" ? "LIVE" : "PAPER"} order was not placed`, toAppError(err));
    } finally {
      setSending(false);
      setPending(null);
    }
  }

  const onSubmit = handleSubmit((v) => {
    if (!inst || disabledReason) return;
    const m = useApp.getState().mode;
    const order = toRequest(inst, v);
    if (m === "live") setPending({ mode: m, order });
    else void send(m, order);
  });

  function confirmLive() {
    if (!pending) return;
    if (useApp.getState().mode !== pending.mode) {
      setPending(null);
      toast("warning", "Order not sent", "The mode changed while the confirmation was open. Check the ticket and send again.");
      return;
    }
    void send(pending.mode, pending.order);
  }

  const errors = formState.errors;
  const disabled = !!disabledReason || sending;

  return (
    <div className="flex flex-col rounded-lg border bg-card">
      <div className="flex items-center gap-2 border-b px-3 py-2">
        <h2 className="text-sm font-semibold">Order ticket</h2>
        <ModeChip mode={mode} />
      </div>
      <form className="flex flex-col gap-3 p-3" onSubmit={onSubmit} noValidate>
        <div className="flex flex-col gap-1.5">
          {changing ? <Label htmlFor="ticket-symbol">Symbol</Label> : <span className="text-sm font-medium">Symbol</span>}
          {changing ? (
            <SymbolSearch
              id="ticket-symbol"
              autoFocus
              tradableOnly
              onSelect={(r) => {
                setPicked(r);
                setChanging(false);
              }}
            />
          ) : (
            <div className="flex items-center gap-2">
              <div className="flex min-w-0 flex-1 flex-col rounded-md border bg-muted/40 px-3 py-1.5">
                <span className="truncate text-sm font-medium">{inst?.symbol ?? "--"}</span>
                <span className="text-xs text-muted-foreground">
                  {inst ? `${inst.exchange} | Kite ${inst.brsymbol}` : "No instrument"}
                </span>
              </div>
              <Button type="button" size="sm" variant="outline" disabled={!ready} onClick={() => setChanging(true)}>
                Change
              </Button>
            </div>
          )}
          {changing && (
            <Button type="button" size="sm" variant="ghost" className="self-start" onClick={() => setChanging(false)}>
              Keep {inst?.symbol ?? "current"}
            </Button>
          )}
        </div>

        <Segmented<Action>
          label="Side"
          size="md"
          className="w-full [&>button]:flex-1"
          value={action}
          disabled={disabled}
          onChange={(v) => setValue("action", v, { shouldValidate: true })}
          options={[
            { value: "BUY", label: "BUY", activeClassName: "bg-buy text-mode-paper-foreground shadow-xs" },
            { value: "SELL", label: "SELL", activeClassName: "bg-sell text-mode-live-foreground shadow-xs" },
          ]}
        />

        <div className="grid grid-cols-2 gap-3">
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="ticket-qty">{inst?.exchange === "MCX" ? "Quantity (lots)" : "Quantity"}</Label>
            <Input id="ticket-qty" inputMode="numeric" className="text-right tabular-nums" disabled={disabled} aria-invalid={!!errors.quantity} aria-describedby={errors.quantity ? "ticket-qty-error" : undefined} {...register("quantity")} />
            <p className="text-xs text-muted-foreground">{quantityHint(inst, parseQty(qtyText ?? ""))}</p>
            <FieldError id="ticket-qty-error" message={errors.quantity?.message} />
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="ticket-type">Price type</Label>
            <NativeSelect id="ticket-type" disabled={disabled} {...register("priceType")}>
              {PRICE_TYPES.map((p) => (
                <option key={p} value={p}>
                  {p}
                </option>
              ))}
            </NativeSelect>
          </div>
          <div className="flex flex-col gap-1.5">
            <Label htmlFor="ticket-product">Product</Label>
            <NativeSelect id="ticket-product" disabled={disabled} aria-invalid={!!errors.product} aria-describedby={errors.product ? "ticket-product-error" : undefined} {...register("product")}>
              {products.map((p) => (
                <option key={p} value={p}>
                  {p}
                </option>
              ))}
            </NativeSelect>
            <FieldError id="ticket-product-error" message={errors.product?.message} />
          </div>
          <div className="flex flex-col gap-1.5">
            <span className="text-sm leading-none font-medium">Tick size</span>
            <span className="flex h-9 items-center justify-end text-sm tabular-nums text-muted-foreground">
              {inst?.tickSizePaise ? formatPaise(inst.tickSizePaise) : "--"}
            </span>
          </div>
          {needsPrice(priceType) && (
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="ticket-price">Price</Label>
              <Input id="ticket-price" inputMode="decimal" className="text-right tabular-nums" disabled={disabled} aria-invalid={!!errors.price} aria-describedby={errors.price ? "ticket-price-error" : undefined} {...register("price")} />
              {sidePrice !== undefined && inst && (
                <button
                  type="button"
                  disabled={disabled}
                  className="self-end text-xs text-muted-foreground underline-offset-2 hover:underline"
                  onClick={() => setValue("price", paiseToInput(roundToTick(sidePrice, inst.tickSizePaise)), { shouldValidate: true, shouldDirty: true })}
                >
                  Use {action === "BUY" ? (bestBid !== undefined ? "best bid" : "LTP") : bestAsk !== undefined ? "best ask" : "LTP"} {formatPaise(sidePrice)}
                </button>
              )}
              <FieldError id="ticket-price-error" message={errors.price?.message} />
            </div>
          )}
          {needsTrigger(priceType) && (
            <div className="flex flex-col gap-1.5">
              <Label htmlFor="ticket-trigger">Trigger price</Label>
              <Input id="ticket-trigger" inputMode="decimal" className="text-right tabular-nums" disabled={disabled} aria-invalid={!!errors.trigger} aria-describedby={errors.trigger ? "ticket-trigger-error" : undefined} {...register("trigger")} />
              <FieldError id="ticket-trigger-error" message={errors.trigger?.message} />
            </div>
          )}
        </div>

        {disabledReason && <p className="rounded-md border border-l-4 border-l-warning px-3 py-2 text-xs">{disabledReason}</p>}

        <Button
          type="submit"
          disabled={disabled}
          className={cn(action === "BUY" ? "bg-buy text-mode-paper-foreground hover:bg-buy/90" : "bg-sell text-mode-live-foreground hover:bg-sell/90")}
        >
          {sending ? "Sending" : `${action} ${inst?.symbol ?? ""}`.trim()}
        </Button>

        <p className={cn("border-t pt-2 text-xs", mode === "live" ? "font-medium text-mode-live" : "text-mode-paper")}>
          {mode === "live"
            ? "LIVE: orders from this ticket go to Zerodha after a confirmation."
            : "PAPER: this goes to the paper engine. Nothing is sent to Zerodha."}
        </p>
      </form>

      <ConfirmDialog
        open={pending !== null}
        onOpenChange={(o) => !o && setPending(null)}
        title="Send LIVE order?"
        tone="live"
        description="LIVE: this sends a real order to Zerodha."
        confirmLabel="Send LIVE order"
        busyLabel="Sending"
        busy={sending}
        onConfirm={confirmLive}
      >
        {pending && inst && (
          <SummaryList
            rows={[
              ["Mode", "LIVE"],
              ["Side", pending.order.action],
              ["Symbol", `${pending.order.symbol} (${pending.order.exchange})`],
              ["Kite symbol", inst.brsymbol],
              [
                pending.order.exchange === "MCX" ? "Quantity (lots)" : "Quantity",
                formatCount(pending.order.quantity),
              ],
              ["Price type", pending.order.priceType],
              ["Product", pending.order.product],
              ["Price", pending.order.pricePaise !== undefined ? formatPaise(pending.order.pricePaise) : "Market"],
              ["Trigger", pending.order.triggerPricePaise !== undefined ? formatPaise(pending.order.triggerPricePaise) : "--"],
              ["Validity", "DAY"],
            ]}
          />
        )}
      </ConfirmDialog>
    </div>
  );
}
