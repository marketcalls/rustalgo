// The third-party notices and license texts, shipped inside the app so every
// installer carries them (Apache-2.0 sections 4(a) and 4(d)): the bundled
// openalgo-charts and lightweight-charts code needs its license text and the
// openalgo-charts NOTICE wherever the app goes. Vite inlines the files at
// build time.

import notices from "../../../THIRD-PARTY-NOTICES.md?raw";
import lightweightChartsLicense from "../../../node_modules/lightweight-charts/LICENSE?raw";
import openalgoChartsLicense from "../../../node_modules/openalgo-charts/LICENSE?raw";
import openalgoChartsNotice from "../../../node_modules/openalgo-charts/NOTICE?raw";

interface LicenseText {
  title: string;
  text: string;
}

export const LICENSE_TEXTS: readonly LicenseText[] = [
  { title: "Third-party notices", text: notices },
  { title: "openalgo-charts NOTICE", text: openalgoChartsNotice },
  { title: "openalgo-charts LICENSE (Apache-2.0)", text: openalgoChartsLicense },
  { title: "lightweight-charts LICENSE (Apache-2.0)", text: lightweightChartsLicense },
];

export function ThirdPartyLicenses() {
  return (
    <div className="flex flex-col gap-2">
      <p className="text-sm text-muted-foreground">
        RustAlgo is MIT licensed. It bundles the software below under its own licenses.
      </p>
      {LICENSE_TEXTS.map((l) => (
        <details key={l.title} className="rounded-md border">
          <summary className="cursor-pointer px-3 py-2 text-sm font-medium outline-none focus-visible:ring-2 focus-visible:ring-ring">
            {l.title}
          </summary>
          <pre className="max-h-80 overflow-auto border-t px-3 py-2 text-xs whitespace-pre-wrap">{l.text}</pre>
        </details>
      ))}
    </div>
  );
}
