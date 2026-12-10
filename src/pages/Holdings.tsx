import { HoldingsTable } from "@/components/books/HoldingsTable";
import { BookPage } from "./BookPage";

export function HoldingsPage() {
  return (
    <BookPage view="holdings" title="Holdings">
      {(snap, mode) => <HoldingsTable rows={snap.data} mode={mode} />}
    </BookPage>
  );
}
