import { PositionsTable } from "@/components/books/PositionsTable";
import { BookPage } from "./BookPage";

export function PositionsPage() {
  return (
    <BookPage view="positions" title="Positions">
      {(snap, mode) => <PositionsTable rows={snap.data} mode={mode} />}
    </BookPage>
  );
}
