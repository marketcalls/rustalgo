// Light | Dark segmented control. Light is the default; the choice is saved
// in localStorage and applied before first paint by index.html.

import { Segmented } from "@/components/common/Segmented";
import type { Theme } from "@/lib/utils";
import { useApp } from "@/stores/app";

export function ThemeToggle() {
  const theme = useApp((s) => s.theme);
  const setTheme = useApp((s) => s.setTheme);
  return (
    <Segmented<Theme>
      label="Theme"
      value={theme}
      onChange={setTheme}
      options={[
        { value: "light", label: "Light" },
        { value: "dark", label: "Dark" },
      ]}
    />
  );
}
