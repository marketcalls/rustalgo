// Modify dialog for a working order: quantity, price type, price, trigger.
// Validated with the same rules as the ticket. In LIVE the dialog asks for a
// second confirmation step before sending to Zerodha.

import { zodResolver } from "@hookform/resolvers/zod";
import { useEffect, useMemo, useState } from "react";
import { useForm, useWatch } from "react-hook-form";
import { z } from "zod";

import { NativeSelect } from "@/components/common/NativeSelect";
import { SummaryList } from "@/components/orders/ConfirmDialog";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { useInstrument } from "@/hooks/useInstrument";
import { formatCount, formatPaise, paiseToInput, parseRupeesToPaise } from "@/lib/format";
import { modifyOrder, toAppError } from "@/lib/ipc";
import { toastPlaceResult } from "@/lib/orderResult";
import { PRICE_TYPES, checkOrder, needsPrice, needsTrigger, quantityHint, type InstrumentRules } from "@/lib/orderRules";
import type { Mode, OrderChanges, OrderRow, PriceType, Product } from "@/lib/types";
import { cn } from "@/lib/utils";
import { instrumentsReady, useApp } from "@/stores/app";
import { toast, toastError } from "@/stores/toasts";

interface ModifyValues {
  quantity: string;
  priceType: PriceType;
  price: string;
  trigger: string;
}

const PRICE_TEXT_ERROR = "Enter a price in rupees with at most two decimals.";

function parseQty(text: string): number | null {
  const t = text.trim();
  return /^\d+$/.test(t) ? Number.parseInt(t, 10) : null;
}

function asPriceType(s: string): PriceType {
  return (PRICE_TYPES as string[]).includes(s) ? (s as PriceType) : "LIMIT";
}

function asProduct(s: string): Product {
  return s === "CNC" || s === "NRML" ? s : "MIS";
}

function modifySchema(row: OrderRow, inst: InstrumentRules | undefined) {
  return z
    .object({
      quantity: z.string(),
      priceType: z.enum(["MARKET", "LIMIT", "SL", "SL-M"]),
      price: z.string(),
      trigger: z.string(),
    })
    .superRefine((v, ctx) => {
      const price = needsPrice(v.priceType) ? parseRupeesToPaise(v.price) : null;
      const trigger = needsTrigger(v.priceType) ? parseRupeesToPaise(v.trigger) : null;
      const bad = new Set<string>();
      if (needsPrice(v.priceType) && v.price.trim() !== "" && price === null) {
        bad.add("price");
        ctx.addIssue({ code: "custom", path: ["price"], message: PRICE_TEXT_ERROR });
      }
      if (needsTrigger(v.priceType) && v.trigger.trim() !== "" && trigger === null) {
        bad.add("trigger");
        ctx.addIssue({ code: "custom", path: ["trigger"], message: PRICE_TEXT_ERROR });
      }
      // Without the instrument (unmapped Kite row) only the basic checks apply.
      const rules: InstrumentRules = inst ?? {
        exchange: row.exchange,
        lotSize: 1,
        instrumentType: "",
        tradable: true,
      };
      for (const i of checkOrder(
        {
          action: row.action,
          quantity: parseQty(v.quantity),
          priceType: v.priceType,
          product: asProduct(row.product),
          pricePaise: price,
          triggerPricePaise: trigger,
        },
        rules,
      )) {
        if (i.field === "symbol" || i.field === "product" || bad.has(i.field)) continue;
        ctx.addIssue({ code: "custom", path: [i.field], message: i.message });
      }
    });
}

export function ModifyOrderDialog({
  row,
  mode,
  onClose,
}: {
  row: OrderRow;
  mode: Mode;
  onClose: () => void;
}) {
  // isLoading, not isPending: a disabled query (master contract not loaded) stays pending forever.
  const { data: inst, isLoading: instLoading } = useInstrument(row.symbolMapped ? row.symbol : undefined, row.exchange);
  const rulesReady = instrumentsReady(useApp((s) => s.instruments));
  const [confirming, setConfirming] = useState<OrderChanges | null>(null);
  const [sending, setSending] = useState(false);
  const schema = useMemo(() => modifySchema(row, inst ?? undefined), [row, inst]);

  const form = useForm<ModifyValues>({
    resolver: zodResolver(schema),
    mode: "onChange",
    defaultValues: {
      quantity: String(row.quantity),
      priceType: asPriceType(row.priceType),
      price: paiseToInput(row.pricePaise),
      trigger: paiseToInput(row.triggerPricePaise),
    },
  });
  const { register, handleSubmit, control, formState } = form;
  const priceType = useWatch({ control, name: "priceType" });
  const qtyText = useWatch({ control, name: "quantity" });

  // Close when the mode changes under the dialog: the order belongs to the old mode's book.
  const currentMode = useApp((s) => s.mode);
  useEffect(() => {
    if (currentMode !== mode) onClose();
  }, [currentMode, mode, onClose]);

  async function send(changes: OrderChanges) {
    setSending(true);
    try {
      const r = await modifyOrder(mode, row.orderId, changes);
      toastPlaceResult("modify", mode, r);
      if (r.outcome === "accepted") onClose();
    } catch (err) {
      toastError("The order was not modified", toAppError(err));
    } finally {
      setSending(false);
      setConfirming(null);
    }
  }

  const onSubmit = handleSubmit((v) => {
    const changes: OrderChanges = { quantity: parseQty(v.quantity) ?? row.quantity, priceType: v.priceType };
    if (needsPrice(v.priceType)) changes.pricePaise = parseRupeesToPaise(v.price) ?? undefined;
    if (needsTrigger(v.priceType)) changes.triggerPricePaise = parseRupeesToPaise(v.trigger) ?? undefined;
    if (mode === "live") setConfirming(changes);
    else void send(changes);
  });

  function confirmLive() {
    if (!confirming) return;
    if (useApp.getState().mode !== mode) {
      toast("warning", "Modification not sent", "The mode changed while the dialog was open.");
      onClose();
      return;
    }
    void send(confirming);
  }

  const errors = formState.errors;

  return (
    <Dialog open onOpenChange={(o) => !o && !sending && onClose()}>
      <DialogContent className={cn(mode === "live" && "border-t-4 border-t-mode-live")}>
        <DialogHeader>
          <DialogTitle>
            Modify {mode === "live" ? "LIVE" : "PAPER"} order {row.orderId}
          </DialogTitle>
          <DialogDescription>
            {row.action} {row.symbol} ({row.exchange}), {row.product}. Filled {formatCount(row.filledQuantity)} of{" "}
            {formatCount(row.quantity)}.
          </DialogDescription>
        </DialogHeader>

        {confirming ? (
          <div className="flex flex-col gap-3">
            <p className="text-sm font-medium text-mode-live">LIVE: this sends a real order modification to Zerodha.</p>
            <SummaryList
              rows={[
                ["Order id", row.orderId],
                ["Symbol", `${row.symbol} (${row.exchange})`],
                ["Side", row.action],
                [row.exchange === "MCX" ? "Quantity (lots)" : "Quantity", formatCount(confirming.quantity)],
                ["Price type", confirming.priceType ?? row.priceType],
                ["Price", confirming.pricePaise !== undefined ? formatPaise(confirming.pricePaise) : "Market"],
                ["Trigger", confirming.triggerPricePaise !== undefined ? formatPaise(confirming.triggerPricePaise) : "--"],
              ]}
            />
            <DialogFooter>
              <Button variant="outline" disabled={sending} onClick={() => setConfirming(null)}>
                Back
              </Button>
              <Button
                className="bg-mode-live text-mode-live-foreground hover:bg-mode-live/90"
                disabled={sending}
                onClick={confirmLive}
              >
                {sending ? "Sending" : "Send LIVE modification"}
              </Button>
            </DialogFooter>
          </div>
        ) : (
          <form className="flex flex-col gap-3" onSubmit={onSubmit} noValidate>
            {!row.symbolMapped && (
              <p className="text-xs text-muted-foreground">
                This Kite symbol is not in the master contract, so lot and tick checks are left to Zerodha.
              </p>
            )}
            {row.symbolMapped && instLoading && <p className="text-xs text-muted-foreground">Loading instrument rules</p>}
            {row.symbolMapped && !rulesReady && (
              <p className="text-xs text-muted-foreground">
                The master contract is not loaded, so lot and tick checks are left to the broker.
              </p>
            )}
            <div className="grid grid-cols-2 gap-3">
              <div className="flex flex-col gap-1.5">
                <Label htmlFor="mod-qty">{row.exchange === "MCX" ? "Quantity (lots)" : "Quantity"}</Label>
                <Input id="mod-qty" inputMode="numeric" className="text-right tabular-nums" aria-invalid={!!errors.quantity} aria-describedby={errors.quantity ? "mod-qty-error" : undefined} {...register("quantity")} />
                {inst && <p className="text-xs text-muted-foreground">{quantityHint(inst, parseQty(qtyText ?? ""))}</p>}
                {errors.quantity && <p id="mod-qty-error" className="text-xs text-loss">{errors.quantity.message}</p>}
              </div>
              <div className="flex flex-col gap-1.5">
                <Label htmlFor="mod-type">Price type</Label>
                <NativeSelect id="mod-type" {...register("priceType")}>
                  {PRICE_TYPES.map((p) => (
                    <option key={p} value={p}>
                      {p}
                    </option>
                  ))}
                </NativeSelect>
              </div>
              {needsPrice(priceType) && (
                <div className="flex flex-col gap-1.5">
                  <Label htmlFor="mod-price">Price</Label>
                  <Input id="mod-price" inputMode="decimal" className="text-right tabular-nums" aria-invalid={!!errors.price} aria-describedby={errors.price ? "mod-price-error" : undefined} {...register("price")} />
                  {errors.price && <p id="mod-price-error" className="text-xs text-loss">{errors.price.message}</p>}
                </div>
              )}
              {needsTrigger(priceType) && (
                <div className="flex flex-col gap-1.5">
                  <Label htmlFor="mod-trigger">Trigger price</Label>
                  <Input id="mod-trigger" inputMode="decimal" className="text-right tabular-nums" aria-invalid={!!errors.trigger} aria-describedby={errors.trigger ? "mod-trigger-error" : undefined} {...register("trigger")} />
                  {errors.trigger && <p id="mod-trigger-error" className="text-xs text-loss">{errors.trigger.message}</p>}
                </div>
              )}
            </div>
            <p className={cn("text-xs", mode === "live" ? "text-mode-live" : "text-mode-paper")}>
              {mode === "live"
                ? "LIVE: you confirm once more before the change goes to Zerodha."
                : "PAPER: this goes to the paper engine. Nothing is sent to Zerodha."}
            </p>
            <DialogFooter>
              <Button type="button" variant="outline" disabled={sending} onClick={onClose}>
                Cancel
              </Button>
              <Button type="submit" disabled={sending}>
                {sending ? "Sending" : mode === "live" ? "Review" : "Modify order"}
              </Button>
            </DialogFooter>
          </form>
        )}
      </DialogContent>
    </Dialog>
  );
}
