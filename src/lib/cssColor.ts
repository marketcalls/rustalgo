// Resolves an app colour variable (the theme uses oklch values) to an rgba()
// string that canvas charts understand. Shared by the Dashboard history chart
// and the chart theme mapping (src/charts/theme.ts).

/** Resolves a CSS colour variable such as "--card" to "rgba(r, g, b, alpha)". */
export function cssColor(varName: string, alpha = 1): string {
  const raw = getComputedStyle(document.documentElement).getPropertyValue(varName).trim() || "gray";
  const canvas = document.createElement("canvas");
  canvas.width = 1;
  canvas.height = 1;
  const ctx = canvas.getContext("2d");
  if (!ctx) return raw;
  ctx.fillStyle = raw;
  ctx.fillRect(0, 0, 1, 1);
  const [r, g, b] = ctx.getImageData(0, 0, 1, 1).data;
  return `rgba(${r}, ${g}, ${b}, ${alpha})`;
}
