// Charts page (spec section 5.2). Loaded lazily, so no chart tier loads until
// the page is first shown; App keeps it mounted (hidden) afterwards so the
// grid, its live streams and any replay survive page switches. It is not
// gated on the session: the notices explain what is missing.

import { ChartDesk } from "@/components/charts/ChartDesk";

export function ChartsPage() {
  return <ChartDesk />;
}

export default ChartsPage;
