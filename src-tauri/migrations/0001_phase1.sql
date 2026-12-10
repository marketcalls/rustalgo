-- RustAlgo, Phase 1 schema (docs/phase1-spec.md section 11).
-- Applied once by the migration runner in src/db/mod.rs inside a single transaction.
-- All money columns are integer paise. All *_ms columns are UTC epoch milliseconds.

CREATE TABLE settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL,
  updated_at_ms INTEGER NOT NULL
);

CREATE TABLE kite_session (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  user_id TEXT NOT NULL,
  user_name TEXT,
  user_shortname TEXT,
  email TEXT,
  broker TEXT,
  exchanges_json TEXT NOT NULL,
  products_json TEXT NOT NULL,
  order_types_json TEXT NOT NULL,
  login_time TEXT,
  created_at_ms INTEGER NOT NULL,
  expires_at_ms INTEGER NOT NULL,
  generation INTEGER NOT NULL
);

-- symbol, exchange: OpenAlgo identity. brsymbol, brexchange: Kite tradingsymbol and exchange verbatim.
-- name is the underlying for derivatives (Kite "name" column).
CREATE TABLE instruments (
  id INTEGER PRIMARY KEY,
  symbol TEXT NOT NULL,
  exchange TEXT NOT NULL,
  brsymbol TEXT NOT NULL,
  brexchange TEXT NOT NULL,
  token INTEGER NOT NULL,
  exchange_token INTEGER,
  name TEXT,
  expiry TEXT,
  strike_paise INTEGER,
  strike_text TEXT,
  instrument_type TEXT NOT NULL,
  segment TEXT NOT NULL,
  lot_size INTEGER NOT NULL,
  tick_size REAL NOT NULL,
  tick_size_paise INTEGER,
  tradable INTEGER NOT NULL,
  UNIQUE (exchange, symbol),
  UNIQUE (brexchange, brsymbol)
);
CREATE INDEX instruments_token ON instruments(token);
CREATE INDEX instruments_chain ON instruments(exchange, name, instrument_type, expiry);

-- Staging copy without UNIQUE constraints so a bad dump can be inspected and rejected
-- before it replaces the live table.
CREATE TABLE instruments_staging (
  id INTEGER PRIMARY KEY,
  symbol TEXT NOT NULL,
  exchange TEXT NOT NULL,
  brsymbol TEXT NOT NULL,
  brexchange TEXT NOT NULL,
  token INTEGER NOT NULL,
  exchange_token INTEGER,
  name TEXT,
  expiry TEXT,
  strike_paise INTEGER,
  strike_text TEXT,
  instrument_type TEXT NOT NULL,
  segment TEXT NOT NULL,
  lot_size INTEGER NOT NULL,
  tick_size REAL NOT NULL,
  tick_size_paise INTEGER,
  tradable INTEGER NOT NULL
);

CREATE TABLE instrument_loads (
  id INTEGER PRIMARY KEY,
  origin TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('running','success','failed')),
  started_at_ms INTEGER NOT NULL,
  finished_at_ms INTEGER,
  rows_total INTEGER,
  rows_imported INTEGER,
  rows_skipped INTEGER,
  skipped_json TEXT,
  counts_json TEXT,
  bytes INTEGER,
  error TEXT
);

CREATE TABLE index_map (
  exchange TEXT NOT NULL,
  kite_symbol TEXT NOT NULL,
  symbol TEXT NOT NULL,
  PRIMARY KEY (exchange, kite_symbol)
);

CREATE TABLE contract_multipliers (
  exchange TEXT NOT NULL,
  underlying TEXT NOT NULL,
  multiplier INTEGER NOT NULL,
  as_of TEXT NOT NULL,
  note TEXT,
  PRIMARY KEY (exchange, underlying)
);

CREATE TABLE order_counters (
  name TEXT PRIMARY KEY,
  value INTEGER NOT NULL
);

CREATE TABLE app_orders (
  id INTEGER PRIMARY KEY,
  mode TEXT NOT NULL CHECK (mode IN ('live','paper')),
  tag TEXT NOT NULL UNIQUE,
  symbol TEXT NOT NULL,
  exchange TEXT NOT NULL,
  brsymbol TEXT NOT NULL,
  brexchange TEXT NOT NULL,
  action TEXT NOT NULL,
  quantity INTEGER NOT NULL,
  price_type TEXT NOT NULL,
  product TEXT NOT NULL,
  price_paise INTEGER,
  trigger_paise INTEGER,
  outcome TEXT NOT NULL,
  broker_order_id TEXT,
  error_type TEXT,
  error_message TEXT,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);
CREATE INDEX app_orders_broker_id ON app_orders(broker_order_id);

CREATE TABLE order_frames (
  id INTEGER PRIMARY KEY,
  received_at_ms INTEGER NOT NULL,
  order_id TEXT,
  status TEXT,
  payload_json TEXT NOT NULL
);
CREATE INDEX order_frames_order_id ON order_frames(order_id);

CREATE TABLE journal (
  seq INTEGER PRIMARY KEY,
  at_ms INTEGER NOT NULL,
  at_ist TEXT NOT NULL,
  mode TEXT,
  kind TEXT NOT NULL,
  severity TEXT NOT NULL CHECK (severity IN ('info','warning','critical')),
  source TEXT NOT NULL,
  message TEXT NOT NULL,
  payload_json TEXT
);

CREATE TABLE paper_account (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  capital_paise INTEGER NOT NULL,
  used_margin_paise INTEGER NOT NULL,
  realised_total_paise INTEGER NOT NULL,
  current_trading_day TEXT NOT NULL,
  account_epoch INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);

CREATE TABLE paper_orders (
  order_id TEXT PRIMARY KEY,
  account_epoch INTEGER NOT NULL,
  trading_day TEXT NOT NULL,
  tag TEXT,
  symbol TEXT NOT NULL,
  exchange TEXT NOT NULL,
  token INTEGER NOT NULL,
  action TEXT NOT NULL,
  quantity INTEGER NOT NULL,
  filled_quantity INTEGER NOT NULL DEFAULT 0,
  average_price_paise INTEGER,
  price_type TEXT NOT NULL,
  product TEXT NOT NULL,
  price_paise INTEGER,
  trigger_paise INTEGER,
  status TEXT NOT NULL CHECK (status IN ('OPEN','TRIGGER PENDING','COMPLETE','CANCELLED','REJECTED')),
  status_message TEXT,
  margin_blocked_paise INTEGER NOT NULL DEFAULT 0,
  eligible_at_ms INTEGER NOT NULL,
  modify_count INTEGER NOT NULL DEFAULT 0,
  created_at_ms INTEGER NOT NULL,
  updated_at_ms INTEGER NOT NULL
);
CREATE INDEX paper_orders_epoch_status ON paper_orders(account_epoch, status);

CREATE TABLE paper_trades (
  trade_id TEXT PRIMARY KEY,
  order_id TEXT NOT NULL REFERENCES paper_orders(order_id),
  account_epoch INTEGER NOT NULL,
  trading_day TEXT NOT NULL,
  symbol TEXT NOT NULL,
  exchange TEXT NOT NULL,
  action TEXT NOT NULL,
  quantity INTEGER NOT NULL,
  price_paise INTEGER NOT NULL,
  product TEXT NOT NULL,
  filled_at_ms INTEGER NOT NULL
);
CREATE INDEX paper_trades_epoch ON paper_trades(account_epoch);

CREATE TABLE paper_positions (
  account_epoch INTEGER NOT NULL,
  symbol TEXT NOT NULL,
  exchange TEXT NOT NULL,
  product TEXT NOT NULL,
  token INTEGER NOT NULL,
  multiplier INTEGER NOT NULL,
  buy_qty INTEGER NOT NULL,
  sell_qty INTEGER NOT NULL,
  buy_value_paise INTEGER NOT NULL,
  sell_value_paise INTEGER NOT NULL,
  overnight_qty INTEGER NOT NULL DEFAULT 0,
  realised_paise INTEGER NOT NULL,
  margin_blocked_paise INTEGER NOT NULL,
  last_price_paise INTEGER,
  trading_day TEXT NOT NULL,
  updated_at_ms INTEGER NOT NULL,
  PRIMARY KEY (account_epoch, exchange, symbol, product)
);

CREATE TABLE paper_holdings (
  account_epoch INTEGER NOT NULL,
  symbol TEXT NOT NULL,
  exchange TEXT NOT NULL,
  quantity INTEGER NOT NULL,
  cost_paise INTEGER NOT NULL,
  last_price_paise INTEGER,
  updated_at_ms INTEGER NOT NULL,
  PRIMARY KEY (account_epoch, exchange, symbol)
);

CREATE TABLE paper_ledger (
  id INTEGER PRIMARY KEY,
  account_epoch INTEGER NOT NULL,
  at_ms INTEGER NOT NULL,
  kind TEXT NOT NULL,
  amount_paise INTEGER NOT NULL,
  ref TEXT,
  note TEXT
);
CREATE INDEX paper_ledger_epoch ON paper_ledger(account_epoch);

CREATE TABLE paper_config (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

-- Seed rows -------------------------------------------------------------------

-- Index map (spec section 5). NSE map applies to NSE_INDEX rows, BSE map to BSE_INDEX rows.
INSERT INTO index_map (exchange, kite_symbol, symbol) VALUES
  ('NSE', 'NIFTY 50', 'NIFTY'),
  ('NSE', 'NIFTY BANK', 'BANKNIFTY'),
  ('NSE', 'NIFTY FIN SERVICE', 'FINNIFTY'),
  ('NSE', 'NIFTY MID SELECT', 'MIDCPNIFTY'),
  ('NSE', 'NIFTY NEXT 50', 'NIFTYNXT50'),
  ('NSE', 'INDIA VIX', 'INDIAVIX'),
  ('BSE', 'SENSEX', 'SENSEX'),
  ('BSE', 'BANKEX', 'BANKEX'),
  ('BSE', 'SNSX50', 'SENSEX50');

-- MCX contract multipliers from public MCX contract specifications (spec section 5).
-- Kite counts MCX quantity in lots; paper P&L multiplies by these values.
INSERT INTO contract_multipliers (exchange, underlying, multiplier, as_of, note) VALUES
  ('MCX', 'CRUDEOIL', 100, '2026-12-10', '100 barrels per lot'),
  ('MCX', 'CRUDEOILM', 10, '2026-12-10', '10 barrels per lot'),
  ('MCX', 'NATURALGAS', 1250, '2026-12-10', '1250 mmBtu per lot'),
  ('MCX', 'NATGASMINI', 250, '2026-12-10', '250 mmBtu per lot'),
  ('MCX', 'GOLD', 100, '2026-12-10', 'price per 10 g, 1 kg lot'),
  ('MCX', 'GOLDM', 10, '2026-12-10', 'price per 10 g, 100 g lot'),
  ('MCX', 'SILVER', 30, '2026-12-10', 'price per kg, 30 kg lot'),
  ('MCX', 'SILVERM', 5, '2026-12-10', 'price per kg, 5 kg lot');

-- Paper engine defaults. capital_paise 1000000000 is Rs 1,00,00,000.
INSERT INTO paper_config (key, value) VALUES
  ('capital_paise', '1000000000'),
  ('slippage_ticks', '0'),
  ('latency_ms', '250');

-- Counters: order tag counter (RAMT + base36) and paper id sequences.
INSERT INTO order_counters (name, value) VALUES
  ('app_order_tag', 0),
  ('paper_order_seq', 0),
  ('paper_trade_seq', 0);
