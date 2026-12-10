import { FundsPanel } from "@/components/books/FundsPanel";
import { BookPage } from "./BookPage";

export function FundsPage() {
  return (
    <BookPage view="funds" title="Funds">
      {(snap, mode) => (
        <div className="p-3">
          <FundsPanel funds={snap.data} mode={mode} />
        </div>
      )}
    </BookPage>
  );
}
