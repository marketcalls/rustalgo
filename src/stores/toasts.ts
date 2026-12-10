// In-house toast stack (icon free). Severity is shown as a text prefix and a
// coloured left border. At most four are visible; the rest are counted as
// "N more alerts". Info and success dismiss after 4 s, warnings after 8 s,
// errors and critical alerts stay until dismissed. Each auto-dismiss is a
// one-shot timer armed when the toast is pushed (no polling).

import { create } from "zustand";

import type { AppError } from "@/lib/types";

export type ToastTone = "info" | "success" | "warning" | "error" | "critical";

export interface Toast {
  id: number;
  tone: ToastTone;
  title: string;
  detail?: string;
  atMs: number;
}

interface ToastState {
  toasts: Toast[];
  push: (t: Omit<Toast, "id" | "atMs"> & { atMs?: number }) => number;
  dismiss: (id: number) => void;
  clear: () => void;
}

export const MAX_VISIBLE_TOASTS = 4;
const AUTO_DISMISS_MS: Record<ToastTone, number | null> = {
  info: 4000,
  success: 4000,
  warning: 8000,
  error: null,
  critical: null,
};

let nextId = 1;
const timers = new Map<number, ReturnType<typeof setTimeout>>();

export const useToasts = create<ToastState>((set) => ({
  toasts: [],
  push: (t) => {
    const id = nextId++;
    const toast: Toast = { id, tone: t.tone, title: t.title, detail: t.detail, atMs: t.atMs ?? Date.now() };
    set((s) => ({ toasts: [...s.toasts, toast] }));
    const after = AUTO_DISMISS_MS[t.tone];
    if (after !== null) {
      timers.set(
        id,
        setTimeout(() => useToasts.getState().dismiss(id), after),
      );
    }
    return id;
  },
  dismiss: (id) => {
    const h = timers.get(id);
    if (h) clearTimeout(h);
    timers.delete(id);
    set((s) => ({ toasts: s.toasts.filter((x) => x.id !== id) }));
  },
  clear: () => {
    for (const h of timers.values()) clearTimeout(h);
    timers.clear();
    set({ toasts: [] });
  },
}));

export function toast(tone: ToastTone, title: string, detail?: string): number {
  return useToasts.getState().push({ tone, title, detail });
}

/** Fixed sentence per error kind, so every message names a cause and a next action. */
export function errorSentence(e: AppError): string {
  switch (e.kind) {
    case "notLoggedIn":
      return "You are not logged in to Kite. Log in from Settings and try again.";
    case "instrumentsNotReady":
      return "The master contract is not loaded yet. Download it from the Instruments page.";
    case "validation":
      return e.message;
    case "busy":
      return e.message || "Another request is already running. Wait for it to finish.";
    case "kite":
      return e.message || "Zerodha refused the request.";
    case "rateLimited":
      return "Zerodha is limiting requests right now. Wait a moment and try again.";
    case "sessionDead":
      return "Your Kite session ended. Log in again.";
    case "network":
      return "Zerodha could not be reached. Check the internet connection and try again.";
    case "staleExpectation":
      return "The app state changed while you were acting. Check the screen and try again.";
    case "notFound":
      return e.message || "The item was not found.";
    case "internal":
    default:
      return e.message || "Something went wrong inside the app.";
  }
}

/** Pushes an error toast for a failed command. */
export function toastError(title: string, e: AppError): number {
  const sentence = errorSentence(e);
  const detail = e.detail && e.kind !== "staleExpectation" ? `${sentence} ${e.detail}` : sentence;
  return toast(e.kind === "validation" ? "warning" : "error", title, detail);
}
