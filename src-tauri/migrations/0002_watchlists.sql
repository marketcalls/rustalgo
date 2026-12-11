-- RustAlgo 1.0.1: named watchlists (charts spec section 4.6).

CREATE TABLE watchlists (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL COLLATE NOCASE UNIQUE CHECK (length(trim(name)) BETWEEN 1 AND 40),
  position INTEGER NOT NULL,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);

CREATE TABLE watchlist_items (
  id INTEGER PRIMARY KEY,
  watchlist_id INTEGER NOT NULL REFERENCES watchlists(id) ON DELETE CASCADE,
  symbol TEXT NOT NULL,
  exchange TEXT NOT NULL,
  position INTEGER NOT NULL,
  added_at_ms INTEGER NOT NULL,
  UNIQUE (watchlist_id, exchange, symbol)
);

CREATE INDEX watchlist_items_order ON watchlist_items(watchlist_id, position);

-- Seed: one list with NIFTY 50 and NIFTY BANK (OpenAlgo index symbols on NSE_INDEX).
INSERT INTO watchlists (id, name, position, created_at_ms, updated_at_ms)
  VALUES (1, 'Default', 0, CAST(strftime('%s','now') AS INTEGER) * 1000, CAST(strftime('%s','now') AS INTEGER) * 1000);
INSERT INTO watchlist_items (watchlist_id, symbol, exchange, position, added_at_ms) VALUES
  (1, 'NIFTY', 'NSE_INDEX', 0, CAST(strftime('%s','now') AS INTEGER) * 1000),
  (1, 'BANKNIFTY', 'NSE_INDEX', 1, CAST(strftime('%s','now') AS INTEGER) * 1000);
-- The current CRUDEOIL future depends on the date and the master contract, so it is added later.
INSERT INTO settings (key, value, updated_at_ms) VALUES ('watchlist_seed_crudeoil', 'pending', 0);
