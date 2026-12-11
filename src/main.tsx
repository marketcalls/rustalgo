import { QueryClientProvider } from "@tanstack/react-query";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import { StrictMode, Suspense, lazy } from "react";
import { createRoot } from "react-dom/client";

import App from "./App";
import { queryClient } from "./lib/queryClient";
import "./index.css";

// A pop-out chart window (label chart-<n>) loads the same page and renders
// the chart window root instead of the app shell. The label is read locally,
// without IPC.
const ChartWindowRoot = lazy(() => import("./components/charts/ChartWindowRoot"));

function windowLabel(): string {
  try {
    return getCurrentWebviewWindow().label;
  } catch {
    return "main";
  }
}

const root = document.getElementById("root");
if (!root) throw new Error("Root element missing");

const label = windowLabel();

createRoot(root).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      {label.startsWith("chart-") ? (
        <Suspense fallback={null}>
          <ChartWindowRoot label={label} />
        </Suspense>
      ) : (
        <App />
      )}
    </QueryClientProvider>
  </StrictMode>,
);
