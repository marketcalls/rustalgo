import { QueryClient } from "@tanstack/react-query";

// Data is refreshed only by events or user actions: no refetch intervals,
// no refetch on focus or reconnect, data never goes stale on its own.
export const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      refetchInterval: false,
      refetchIntervalInBackground: false,
      refetchOnWindowFocus: false,
      refetchOnReconnect: false,
      refetchOnMount: false,
      retry: false,
      staleTime: Number.POSITIVE_INFINITY,
    },
  },
});
