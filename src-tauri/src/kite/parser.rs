//! Kite WebSocket frame parser (owner: AGENT STREAM). Spec section 6.
//!
//! Pure functions, never panic, per-packet isolation (one bad packet does not
//! drop the others).
//!
//! Binary message: `u16` packet count, then for each packet a `u16` length and
//! that many bytes; all integers big-endian. Packet lengths:
//! - 8: LTP (token, ltp)
//! - 28: index quote (token, ltp, high, low, open, close, change)
//! - 32: index full (index quote plus exchange timestamp)
//! - 44: quote
//! - 184: full (quote plus last trade time, OI, OI day high and low, exchange
//!   timestamp, then 10 depth entries of 12 bytes: `i32` quantity, `i32` price,
//!   `i16` orders, 2 bytes padding; 5 bids then 5 offers)
//!
//! Segment = `token & 0xff`. For NSE, NFO, BSE, BFO, MCX and indices the raw
//! `i32` prices are already paise (Kite divides by 100 to get rupees). CDS
//! (divisor 10,000,000) and BCD (divisor 10,000) packets are skipped with a
//! one-time log in Phase 1. A 1-byte frame is a heartbeat.
//!
//! Text frames: `{"type":"order","data":{...}}` becomes [`TextMessage::Order`];
//! `error` and `message` frames go to the journal and an alert.

use crate::money::Paise;
use crate::types::{Depth, MdMode};

use super::OrderFrame;

/// Kite segment ids (low byte of the instrument token), as used by the Kite
/// client libraries.
pub mod segments {
    pub const NSE_CM: u8 = 1;
    pub const NSE_FO: u8 = 2;
    pub const NSE_CD: u8 = 3;
    pub const BSE_CM: u8 = 4;
    pub const BSE_FO: u8 = 5;
    pub const BSE_CD: u8 = 6;
    pub const MCX_FO: u8 = 7;
    pub const MCX_SX: u8 = 8;
    pub const INDICES: u8 = 9;
}

/// Packet layout, by length.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PacketKind {
    Ltp,
    IndexQuote,
    IndexFull,
    Quote,
    Full,
}

impl PacketKind {
    /// Packet kind for a byte length, or `None` for an unknown length.
    pub fn from_len(len: usize) -> Option<PacketKind> {
        match len {
            8 => Some(PacketKind::Ltp),
            28 => Some(PacketKind::IndexQuote),
            32 => Some(PacketKind::IndexFull),
            44 => Some(PacketKind::Quote),
            184 => Some(PacketKind::Full),
            _ => None,
        }
    }

    /// Mode this packet kind corresponds to.
    pub fn mode(self) -> MdMode {
        match self {
            PacketKind::Ltp => MdMode::Ltp,
            PacketKind::IndexQuote | PacketKind::Quote => MdMode::Quote,
            PacketKind::IndexFull | PacketKind::Full => MdMode::Full,
        }
    }
}

/// One decoded packet. Only the fields present in its kind are `Some`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Packet {
    pub token: u32,
    pub segment: u8,
    pub kind: Option<PacketKind>,
    pub ltp_paise: Paise,
    pub last_quantity: Option<i64>,
    pub average_price_paise: Option<Paise>,
    pub volume: Option<i64>,
    pub buy_quantity: Option<i64>,
    pub sell_quantity: Option<i64>,
    pub open_paise: Option<Paise>,
    pub high_paise: Option<Paise>,
    pub low_paise: Option<Paise>,
    pub close_paise: Option<Paise>,
    /// Index packets only (absolute change sent by Kite).
    pub change_paise: Option<Paise>,
    pub last_trade_time_ms: Option<i64>,
    pub oi: Option<i64>,
    pub oi_day_high: Option<i64>,
    pub oi_day_low: Option<i64>,
    pub exchange_time_ms: Option<i64>,
    pub depth: Option<Depth>,
}

/// Why one packet was dropped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PacketError {
    /// The message ended before the declared length.
    Truncated { declared: usize, available: usize },
    UnknownLength(usize),
    /// CDS or BCD in Phase 1.
    SkippedSegment(u8),
}

/// Result of parsing one binary message.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParsedMessage {
    pub packets: Vec<Packet>,
    pub errors: Vec<PacketError>,
}

/// One text frame.
#[derive(Debug, Clone, PartialEq)]
pub enum TextMessage {
    Order(Box<OrderFrame>),
    Error(String),
    Message(String),
    /// Unknown `type` or unreadable JSON (logged, otherwise ignored).
    Other(String),
}

/// True for a 1-byte heartbeat frame.
pub fn is_heartbeat(frame: &[u8]) -> bool {
    frame.len() == 1
}

/// Parses one binary message. Never panics.
pub fn parse_binary(frame: &[u8]) -> ParsedMessage {
    let _ = frame;
    todo!("AGENT STREAM: binary packet parser")
}

/// Parses one text frame. `received_at_ms` is stored on order frames.
pub fn parse_text(text: &str, received_at_ms: i64) -> TextMessage {
    let _ = (text, received_at_ms);
    todo!("AGENT STREAM: text frame parser")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_length() {
        assert_eq!(PacketKind::from_len(8), Some(PacketKind::Ltp));
        assert_eq!(PacketKind::from_len(184).map(PacketKind::mode), Some(MdMode::Full));
        assert_eq!(PacketKind::from_len(12), None);
        assert!(is_heartbeat(&[0]));
    }
}
