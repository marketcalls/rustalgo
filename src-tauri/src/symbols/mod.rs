//! OpenAlgo symbols (owner: AGENT KITE). Spec section 5 and notes README section 4.
//!
//! - `transform`: one Kite instruments row to one `InstrumentRecord` (or a
//!   counted skip). Symbols are built from columns, never parsed from Kite
//!   tradingsymbols.
//! - `index`: the in-memory `InstrumentIndex` (lookups by OpenAlgo identity,
//!   by Kite identity, by token, and option chains).
//! - `search`: ranked multi-term search.
//!
//! Identity rule: inside the app an instrument is `(symbol, exchange)` in
//! OpenAlgo format; at the Kite boundary it also carries `(brexchange,
//! brsymbol)` and `instrument_token`.

pub mod index;
pub mod search;
pub mod transform;

pub use index::{IndexHandle, InstrumentIndex};
pub use transform::InstrumentRecord;
