import { OrdersTable } from "@/components/books/OrdersTable";
import { BookPage } from "./BookPage";

export function OrdersPage() {
  return (
    <BookPage view="orders" title="Orders">
      {(snap, mode) => <OrdersTable rows={snap.data} mode={mode} />}
    </BookPage>
  );
}
