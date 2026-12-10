import { TradesTable } from "@/components/books/TradesTable";
import { BookPage } from "./BookPage";

export function TradesPage() {
  return (
    <BookPage view="trades" title="Trades">
      {(snap, mode) => <TradesTable rows={snap.data} mode={mode} />}
    </BookPage>
  );
}
