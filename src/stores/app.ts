// App-wide state: session, instruments status, feed status, mode, broker
// configuration, theme, current page and the dashboard instrument. Updated
// only from the initial snapshot, events and command replies.

import { create } from "zustand";

import type {
  AppSnapshot,
  BrokerConfigView,
  InstrumentsStatus,
  MdStatus,
  Mode,
  SessionState,
  SessionView,
  SymbolRow,
} from "@/lib/types";
import { applyTheme, readSavedTheme, type Theme } from "@/lib/utils";

export type PageId =
  | "dashboard"
  | "charts"
  | "watchlist"
  | "orders"
  | "trades"
  | "positions"
  | "holdings"
  | "funds"
  | "instruments"
  | "settings"
  | "activity";

export const PAGES: { id: PageId; label: string }[] = [
  { id: "dashboard", label: "Dashboard" },
  { id: "charts", label: "Charts" },
  { id: "watchlist", label: "Watchlist" },
  { id: "orders", label: "Orders" },
  { id: "trades", label: "Trades" },
  { id: "positions", label: "Positions" },
  { id: "holdings", label: "Holdings" },
  { id: "funds", label: "Funds" },
  { id: "instruments", label: "Instruments" },
  { id: "settings", label: "Settings" },
  { id: "activity", label: "Activity" },
];

export const EMPTY_SESSION: SessionView = {
  state: "loggedOut",
  exchanges: [],
  products: [],
  orderTypes: [],
  generation: 0,
};

export const EMPTY_INSTRUMENTS: InstrumentsStatus = {
  state: "never",
  freshness: "never",
  countsByExchange: [],
  skipped: [],
};

export const EMPTY_MD: MdStatus = { state: "idle", reconnectAttempt: 0, subscriptionCount: 0 };

/** Snapshot load phase. "degraded" means the snapshot failed and defaults are shown. */
export type BootPhase = "starting" | "ready" | "degraded";

interface AppState {
  boot: BootPhase;
  bootError?: string;
  /** Increments on every snapshot load (startup and ui:resync); pages refetch on change. */
  resyncCount: number;
  lastSeq: number;
  session: SessionView;
  instruments: InstrumentsStatus;
  md: MdStatus;
  mode: Mode;
  modeSwitching: boolean;
  brokerConfig?: BrokerConfigView;
  theme: Theme;
  page: PageId;
  /** The Charts page was shown once this run: it stays mounted from then on. */
  chartsOpened: boolean;
  /** Instrument shown on the dashboard. Undefined means "use the backend default". */
  dashboardInstrument?: SymbolRow;

  applySnapshot: (s: AppSnapshot) => void;
  setBootFailed: (message: string) => void;
  setSession: (s: SessionView) => void;
  setInstruments: (s: InstrumentsStatus) => void;
  setMd: (s: MdStatus) => void;
  setMode: (m: Mode) => void;
  setModeSwitching: (v: boolean) => void;
  setBrokerConfig: (c: BrokerConfigView) => void;
  setTheme: (t: Theme) => void;
  /** Takes a theme another window saved (storage event) without writing it back. */
  adoptTheme: (t: Theme) => void;
  setPage: (p: PageId) => void;
  setDashboardInstrument: (r: SymbolRow | undefined) => void;
}

export const useApp = create<AppState>((set) => ({
  boot: "starting",
  resyncCount: 0,
  lastSeq: 0,
  session: EMPTY_SESSION,
  instruments: EMPTY_INSTRUMENTS,
  md: EMPTY_MD,
  mode: "live",
  modeSwitching: false,
  theme: readSavedTheme(),
  page: "dashboard",
  chartsOpened: false,

  applySnapshot: (s) =>
    set((prev) => ({
      boot: "ready",
      bootError: undefined,
      resyncCount: prev.resyncCount + 1,
      lastSeq: s.lastSeq,
      session: s.session,
      instruments: s.instruments,
      md: s.md,
      mode: s.mode,
      brokerConfig: s.brokerConfig,
    })),
  setBootFailed: (message) => set((prev) => ({ boot: "degraded", bootError: message, resyncCount: prev.resyncCount + 1 })),
  setSession: (session) => set({ session }),
  setInstruments: (instruments) => set({ instruments }),
  setMd: (md) => set({ md }),
  setMode: (mode) => set({ mode }),
  setModeSwitching: (modeSwitching) => set({ modeSwitching }),
  setBrokerConfig: (brokerConfig) => set({ brokerConfig }),
  setTheme: (theme) => {
    applyTheme(theme);
    set({ theme });
  },
  adoptTheme: (theme) => {
    const root = document.documentElement;
    root.classList.toggle("dark", theme === "dark");
    root.style.colorScheme = theme;
    set({ theme });
  },
  setPage: (page) => set((s) => ({ page, chartsOpened: s.chartsOpened || page === "charts" })),
  setDashboardInstrument: (dashboardInstrument) => set({ dashboardInstrument }),
}));

/** States in which data pages are gated behind "Go to Settings". */
const GATED_STATES: SessionState[] = ["loggedOut", "expired", "loggingIn", "exchanging"];

export function isSessionGated(s: SessionView): boolean {
  return GATED_STATES.includes(s.state);
}

export function isSessionActive(s: SessionView): boolean {
  return s.state === "active";
}

/** The master contract index is usable (a previous successful load also counts while a new one runs). */
export function instrumentsReady(s: InstrumentsStatus): boolean {
  if (s.state === "ready") return true;
  return (s.state === "running" || s.state === "failed") && (s.rows ?? 0) > 0 && s.lastSuccessAtMs !== undefined;
}

export function modeLabel(m: Mode): "LIVE" | "PAPER" {
  return m === "live" ? "LIVE" : "PAPER";
}
