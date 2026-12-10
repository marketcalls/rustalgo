// Minimal shell from the foundation. AGENT UI replaces this with the real
// layout (TopBar, NavRail, pages).

export default function App() {
  return (
    <div className="flex h-full flex-col">
      <header className="flex h-12 items-center border-b px-4">
        <span className="text-base font-semibold">Algo App</span>
      </header>
      <div className="h-1 w-full bg-mode-live" aria-hidden="true" />
      <main className="flex-1 p-4 text-sm text-muted-foreground">Algo App</main>
    </div>
  );
}
