// Live prices for the watchlist on screen (spec section 5.8). Owner
// "watchlist" in quote mode: when a list is shown, the owner is released,
// the list's resolved instruments are subscribed and one get_latest_ticks
// call fills the first render. Values then arrive only through md:ticks.
// Adding or removing a row subscribes or unsubscribes that one instrument.
// Switching lists or leaving the page releases the owner. A new Kite
// session, a master contract load or a resync subscribes the list again.

import { useEffect, useRef } from "react";

import { getLatestTicks, mdReleaseOwner, mdSubscribe, mdUnsubscribe } from "@/lib/ipc";
import type { InstrumentRef, WatchlistItemView } from "@/lib/types";
import { instrumentsReady, useApp } from "@/stores/app";
import { instrumentKey, useTicks } from "@/stores/ticks";

const OWNER = "watchlist" as const;

// IPC calls run one after another so a release never overtakes a subscribe.
let chain: Promise<void> = Promise.resolve();
function serial(fn: () => Promise<void>): void {
  chain = chain.then(fn, fn).catch(() => undefined);
}

function parseKey(key: string): InstrumentRef {
  const i = key.indexOf(":");
  return { exchange: key.slice(0, i), symbol: key.slice(i + 1) };
}

async function subscribeAndRead(refs: InstrumentRef[]): Promise<void> {
  if (refs.length === 0) return;
  await mdSubscribe(refs, "quote", OWNER);
  useTicks.getState().apply(await getLatestTicks(refs));
}

export function useWatchlistPrices(listId: number | undefined, items: WatchlistItemView[] | undefined): void {
  const generation = useApp((s) => (s.session.state === "active" ? s.session.generation : -1));
  const ready = useApp((s) => instrumentsReady(s.instruments));
  const resync = useApp((s) => s.resyncCount);
  const state = useRef<{ epoch: string; keys: Set<string> } | null>(null);

  const keysText =
    items
      ?.filter((i) => i.resolved)
      .map((i) => instrumentKey(i))
      .join("\n") ?? "";
  const hasItems = items !== undefined;

  useEffect(() => {
    if (listId === undefined || !hasItems) return;
    const keys = new Set(keysText ? keysText.split("\n") : []);
    const epoch = `${listId}|${generation}|${ready}|${resync}`;
    const cur = state.current;
    if (!cur || cur.epoch !== epoch) {
      state.current = { epoch, keys };
      const refs = [...keys].map(parseKey);
      serial(async () => {
        await mdReleaseOwner(OWNER).catch(() => undefined);
        await subscribeAndRead(refs).catch(() => undefined);
      });
      return;
    }
    const added = [...keys].filter((k) => !cur.keys.has(k)).map(parseKey);
    const removed = [...cur.keys].filter((k) => !keys.has(k)).map(parseKey);
    state.current = { epoch, keys };
    if (added.length === 0 && removed.length === 0) return;
    serial(async () => {
      if (removed.length > 0) await mdUnsubscribe(removed, OWNER).catch(() => undefined);
      await subscribeAndRead(added).catch(() => undefined);
    });
  }, [listId, hasItems, keysText, generation, ready, resync]);

  // Leaving the page releases the owner.
  useEffect(
    () => () => {
      state.current = null;
      serial(() => mdReleaseOwner(OWNER).catch(() => undefined));
    },
    [],
  );
}
