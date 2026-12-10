// ESLint flat config for the Algo App frontend.
// Project rules enforced here:
// - no icon packages (lucide-react or any other icon set)
// - no setInterval (the app is event-driven, nothing polls)
import js from "@eslint/js";
import reactHooks from "eslint-plugin-react-hooks";
import globals from "globals";
import tseslint from "typescript-eslint";

const iconPackages = [
  "lucide-react",
  "lucide",
  "@radix-ui/react-icons",
  "react-icons",
  "react-icons/*",
  "@heroicons/*",
  "@tabler/icons-react",
  "@phosphor-icons/*",
  "@fortawesome/*",
  "@mui/icons-material",
  "@mui/icons-material/*",
  "@iconify/*",
  "@remixicon/*",
  "react-feather",
  "@primer/octicons-react",
];

export default tseslint.config(
  { ignores: ["dist", "node_modules", "src-tauri"] },
  {
    extends: [js.configs.recommended, ...tseslint.configs.recommended],
    files: ["**/*.{ts,tsx}"],
    languageOptions: {
      ecmaVersion: 2022,
      globals: globals.browser,
    },
    plugins: {
      "react-hooks": reactHooks,
    },
    rules: {
      "react-hooks/rules-of-hooks": "error",
      "react-hooks/exhaustive-deps": "warn",
      "no-restricted-imports": [
        "error",
        {
          paths: iconPackages
            .filter((name) => !name.includes("*"))
            .map((name) => ({ name, message: "Icons are not allowed in this app. Use text labels." })),
          patterns: [
            {
              group: iconPackages,
              message: "Icons are not allowed in this app. Use text labels.",
            },
          ],
        },
      ],
      "no-restricted-globals": [
        "error",
        { name: "setInterval", message: "Polling is not allowed. Use events or a one-shot timer." },
      ],
      "no-restricted-properties": [
        "error",
        { object: "window", property: "setInterval", message: "Polling is not allowed. Use events or a one-shot timer." },
        { object: "globalThis", property: "setInterval", message: "Polling is not allowed. Use events or a one-shot timer." },
      ],
    },
  },
);
