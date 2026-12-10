import { QueryClient } from "@tanstack/react-query";

// Data is refreshed only by events or user actions: no refetch intervals,
// no refetch on focus or reconnect, data never goes stale on its own.
// refetchOnMount is on: with an infinite staleTime only a query that an event
// invalidated is stale, so a view that was off screen during an invalidation
// (for example after ui:resync) reads once when it is opened. Nothing polls.
export const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      refetchInterval: false,
      refetchIntervalInBackground: false,
      refetchOnWindowFocus: false,
      refetchOnReconnect: false,
      refetchOnMount: true,
      retry: false,
      staleTime: Number.POSITIVE_INFINITY,
    },
  },
});
