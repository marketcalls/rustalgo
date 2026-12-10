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
use crate::types::{Depth, Level, MdMode};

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
    /// An `order` frame whose `data` could not be read. The supervisor logs it
    /// at warn level and asks for a debounced orderbook read, so one odd frame
    /// cannot leave the LIVE orderbook stale.
    UnreadableOrder(String),
    /// Unknown `type` or unreadable JSON (logged, otherwise ignored).
    Other(String),
}

/// True for a 1-byte heartbeat frame.
pub fn is_heartbeat(frame: &[u8]) -> bool {
    frame.len() == 1
}

/// Parses one binary message. Never panics.
///
/// A 1-byte frame is a heartbeat and gives an empty result. A frame shorter
/// than the 2-byte packet count gives one `Truncated` error. A packet whose
/// declared length runs past the end of the frame stops parsing (the rest of
/// the frame cannot be framed) after the packets already read.
pub fn parse_binary(frame: &[u8]) -> ParsedMessage {
    let mut out = ParsedMessage::default();
    if frame.is_empty() || is_heartbeat(frame) {
        return out;
    }
    let Some(count) = read_u16(frame, 0) else {
        out.errors.push(PacketError::Truncated { declared: 2, available: frame.len() });
        return out;
    };
    let mut off = 2usize;
    for _ in 0..count {
        let Some(len) = read_u16(frame, off) else {
            out.errors.push(PacketError::Truncated { declared: 2, available: frame.len().saturating_sub(off) });
            break;
        };
        let len = len as usize;
        off += 2;
        let available = frame.len().saturating_sub(off);
        if len > available {
            out.errors.push(PacketError::Truncated { declared: len, available });
            break;
        }
        let packet = &frame[off..off + len];
        off += len;
        match parse_packet(packet) {
            Ok(p) => out.packets.push(p),
            Err(e) => out.errors.push(e),
        }
    }
    out
}

/// Parses one packet (the bytes after its length prefix). Never panics.
///
/// A packet longer than 184 bytes is read as a full packet with the trailing
/// bytes ignored, so a future extension of the format does not stop the feed.
pub fn parse_packet(pkt: &[u8]) -> Result<Packet, PacketError> {
    let kind = match PacketKind::from_len(pkt.len()) {
        Some(k) => k,
        None if pkt.len() > FULL_LEN => PacketKind::Full,
        None => return Err(PacketError::UnknownLength(pkt.len())),
    };
    let token = read_u32(pkt, 0).ok_or(PacketError::UnknownLength(pkt.len()))?;
    let segment = (token & 0xff) as u8;
    if segment == segments::NSE_CD || segment == segments::BSE_CD {
        return Err(PacketError::SkippedSegment(segment));
    }
    let mut p = Packet { token, segment, kind: Some(kind), ..Packet::default() };
    p.ltp_paise = price(pkt, 4).unwrap_or(0);
    match kind {
        PacketKind::Ltp => {}
        PacketKind::IndexQuote | PacketKind::IndexFull => {
            p.high_paise = price(pkt, 8);
            p.low_paise = price(pkt, 12);
            p.open_paise = price(pkt, 16);
            p.close_paise = price(pkt, 20);
            p.change_paise = price(pkt, 24);
            if kind == PacketKind::IndexFull {
                p.exchange_time_ms = time_ms(pkt, 28);
            }
        }
        PacketKind::Quote | PacketKind::Full => {
            p.last_quantity = count(pkt, 8);
            p.average_price_paise = price(pkt, 12);
            p.volume = count(pkt, 16);
            p.buy_quantity = count(pkt, 20);
            p.sell_quantity = count(pkt, 24);
            p.open_paise = price(pkt, 28);
            p.high_paise = price(pkt, 32);
            p.low_paise = price(pkt, 36);
            p.close_paise = price(pkt, 40);
            if kind == PacketKind::Full {
                p.last_trade_time_ms = time_ms(pkt, 44);
                p.oi = count(pkt, 48);
                p.oi_day_high = count(pkt, 52);
                p.oi_day_low = count(pkt, 56);
                p.exchange_time_ms = time_ms(pkt, 60);
                p.depth = Some(depth(pkt, 64));
            }
        }
    }
    Ok(p)
}

/// Length of a full packet.
pub const FULL_LEN: usize = 184;

/// Size of one depth entry: `i32` quantity, `i32` price, `i16` orders, 2 bytes padding.
const DEPTH_ENTRY: usize = 12;

fn read_u16(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off.checked_add(2)?)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

fn read_u32(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off.checked_add(4)?)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_i32(b: &[u8], off: usize) -> Option<i32> {
    read_u32(b, off).map(|v| v as i32)
}

fn read_i16(b: &[u8], off: usize) -> Option<i16> {
    read_u16(b, off).map(|v| v as i16)
}

/// A price field. For the segments we keep, the raw value is already paise.
fn price(b: &[u8], off: usize) -> Option<Paise> {
    read_i32(b, off).map(i64::from)
}

/// A quantity, volume or OI field (unsigned on the wire).
fn count(b: &[u8], off: usize) -> Option<i64> {
    read_u32(b, off).map(i64::from)
}

/// An epoch-seconds time field; 0 means "not set".
fn time_ms(b: &[u8], off: usize) -> Option<i64> {
    read_u32(b, off).filter(|s| *s > 0).map(|s| i64::from(s) * 1000)
}

fn depth(b: &[u8], start: usize) -> Depth {
    let level = |i: usize| {
        let off = start + i * DEPTH_ENTRY;
        Level {
            quantity: read_i32(b, off).map(i64::from).unwrap_or(0),
            price_paise: price(b, off + 4).unwrap_or(0),
            orders: read_i16(b, off + 8).map(i64::from).unwrap_or(0),
        }
    };
    Depth { buy: (0..5).map(level).collect(), sell: (5..10).map(level).collect() }
}

/// Parses one text frame. `received_at_ms` is stored on order frames.
pub fn parse_text(text: &str, received_at_ms: i64) -> TextMessage {
    let value: serde_json::Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => return TextMessage::Other(format!("unreadable text frame: {e}")),
    };
    let kind = value.get("type").and_then(|t| t.as_str()).unwrap_or("");
    let data = value.get("data").cloned().unwrap_or(serde_json::Value::Null);
    let as_text = |d: &serde_json::Value| match d {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Null => String::new(),
        other => other.to_string(),
    };
    match kind {
        "order" => match serde_json::from_value::<OrderFrame>(data.clone()) {
            Ok(mut f) => {
                f.received_at_ms = received_at_ms;
                f.raw = data;
                TextMessage::Order(Box::new(f))
            }
            Err(e) => TextMessage::UnreadableOrder(format!("unreadable order frame: {e}")),
        },
        "error" => TextMessage::Error(as_text(&data)),
        "message" => TextMessage::Message(as_text(&data)),
        other => TextMessage::Other(format!("text frame of type '{other}'")),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Test helper: builds a binary message from packets.
    pub(crate) fn message(packets: &[Vec<u8>]) -> Vec<u8> {
        let mut out = (packets.len() as u16).to_be_bytes().to_vec();
        for p in packets {
            out.extend_from_slice(&(p.len() as u16).to_be_bytes());
            out.extend_from_slice(p);
        }
        out
    }

    fn put(v: &mut Vec<u8>, x: i32) {
        v.extend_from_slice(&x.to_be_bytes());
    }

    pub(crate) fn ltp_packet(token: u32, ltp: i32) -> Vec<u8> {
        let mut v = token.to_be_bytes().to_vec();
        put(&mut v, ltp);
        v
    }

    pub(crate) fn quote_packet(token: u32, ltp: i32) -> Vec<u8> {
        let mut v = ltp_packet(token, ltp);
        // last qty, avg, volume, buy qty, sell qty, open, high, low, close
        for x in [5, ltp - 10, 120_000, 3_000, 4_000, ltp - 100, ltp + 200, ltp - 300, ltp - 50] {
            put(&mut v, x);
        }
        v
    }

    pub(crate) fn full_packet(token: u32, ltp: i32, bid: i32, ask: i32) -> Vec<u8> {
        let mut v = quote_packet(token, ltp);
        // last trade time, oi, oi high, oi low, exchange time
        for x in [1_765_350_000, 9_000, 9_500, 8_000, 1_765_350_001] {
            put(&mut v, x);
        }
        for side in 0..2 {
            for i in 0..5 {
                let price = if side == 0 { bid - i * 100 } else { ask + i * 100 };
                put(&mut v, 10 + i); // quantity
                put(&mut v, price);
                v.extend_from_slice(&(i as i16 + 1).to_be_bytes());
                v.extend_from_slice(&[0, 0]);
            }
        }
        assert_eq!(v.len(), 184);
        v
    }

    fn index_packet(token: u32, full: bool) -> Vec<u8> {
        let mut v = token.to_be_bytes().to_vec();
        for x in [2_595_000, 2_600_000, 2_580_000, 2_585_000, 2_590_000, 5_000] {
            put(&mut v, x);
        }
        if full {
            put(&mut v, 1_765_350_002);
        }
        v
    }

    const CRUDE: u32 = 147523591; // MCX FO, segment 7
    const NIFTY: u32 = 256265; // index, segment 9

    #[test]
    fn kinds_by_length() {
        assert_eq!(PacketKind::from_len(8), Some(PacketKind::Ltp));
        assert_eq!(PacketKind::from_len(184).map(PacketKind::mode), Some(MdMode::Full));
        assert_eq!(PacketKind::from_len(12), None);
        assert!(is_heartbeat(&[0]));
        assert_eq!(CRUDE & 0xff, segments::MCX_FO as u32);
        assert_eq!(NIFTY & 0xff, segments::INDICES as u32);
    }

    #[test]
    fn ltp_packet_8_bytes() {
        let m = parse_binary(&message(&[ltp_packet(CRUDE, 512_300)]));
        assert!(m.errors.is_empty());
        let p = &m.packets[0];
        assert_eq!((p.token, p.segment, p.kind, p.ltp_paise), (CRUDE, 7, Some(PacketKind::Ltp), 512_300));
        assert_eq!(p.close_paise, None);
        assert_eq!(p.depth, None);
    }

    #[test]
    fn index_packets_28_and_32_bytes() {
        let m = parse_binary(&message(&[index_packet(NIFTY, false), index_packet(NIFTY, true)]));
        assert!(m.errors.is_empty());
        let q = &m.packets[0];
        assert_eq!(q.kind, Some(PacketKind::IndexQuote));
        assert_eq!(q.ltp_paise, 2_595_000);
        assert_eq!(q.high_paise, Some(2_600_000));
        assert_eq!(q.low_paise, Some(2_580_000));
        assert_eq!(q.open_paise, Some(2_585_000));
        assert_eq!(q.close_paise, Some(2_590_000));
        assert_eq!(q.change_paise, Some(5_000));
        assert_eq!(q.exchange_time_ms, None);
        assert_eq!(q.volume, None);
        let f = &m.packets[1];
        assert_eq!(f.kind, Some(PacketKind::IndexFull));
        assert_eq!(f.exchange_time_ms, Some(1_765_350_002_000));
    }

    #[test]
    fn quote_packet_44_bytes() {
        let m = parse_binary(&message(&[quote_packet(CRUDE, 512_300)]));
        let p = &m.packets[0];
        assert_eq!(p.kind, Some(PacketKind::Quote));
        assert_eq!(p.last_quantity, Some(5));
        assert_eq!(p.average_price_paise, Some(512_290));
        assert_eq!(p.volume, Some(120_000));
        assert_eq!(p.buy_quantity, Some(3_000));
        assert_eq!(p.sell_quantity, Some(4_000));
        assert_eq!(p.open_paise, Some(512_200));
        assert_eq!(p.high_paise, Some(512_500));
        assert_eq!(p.low_paise, Some(512_000));
        assert_eq!(p.close_paise, Some(512_250));
        assert_eq!(p.oi, None);
        assert_eq!(p.depth, None);
    }

    #[test]
    fn full_packet_184_bytes_with_depth() {
        let m = parse_binary(&message(&[full_packet(CRUDE, 512_300, 512_200, 512_400)]));
        assert!(m.errors.is_empty());
        let p = &m.packets[0];
        assert_eq!(p.kind, Some(PacketKind::Full));
        assert_eq!(p.last_trade_time_ms, Some(1_765_350_000_000));
        assert_eq!(p.oi, Some(9_000));
        assert_eq!(p.oi_day_high, Some(9_500));
        assert_eq!(p.oi_day_low, Some(8_000));
        assert_eq!(p.exchange_time_ms, Some(1_765_350_001_000));
        let d = p.depth.as_ref().unwrap();
        assert_eq!(d.buy.len(), 5);
        assert_eq!(d.sell.len(), 5);
        assert_eq!(d.buy[0], Level { price_paise: 512_200, quantity: 10, orders: 1 });
        assert_eq!(d.buy[4], Level { price_paise: 511_800, quantity: 14, orders: 5 });
        assert_eq!(d.sell[0], Level { price_paise: 512_400, quantity: 10, orders: 1 });
    }

    #[test]
    fn several_packets_in_one_message() {
        let m = parse_binary(&message(&[ltp_packet(CRUDE, 1), quote_packet(408065 << 8 | 1, 150_000), index_packet(NIFTY, true)]));
        assert_eq!(m.packets.len(), 3);
        assert!(m.errors.is_empty());
    }

    #[test]
    fn currency_segments_are_skipped_per_packet() {
        let cds = (1000u32 << 8) | segments::NSE_CD as u32;
        let bcd = (2000u32 << 8) | segments::BSE_CD as u32;
        let m = parse_binary(&message(&[ltp_packet(cds, 830_000_000), ltp_packet(CRUDE, 5), ltp_packet(bcd, 1)]));
        assert_eq!(m.packets.len(), 1);
        assert_eq!(m.packets[0].token, CRUDE);
        assert_eq!(m.errors, vec![PacketError::SkippedSegment(3), PacketError::SkippedSegment(6)]);
    }

    #[test]
    fn unknown_length_is_isolated() {
        let m = parse_binary(&message(&[vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12], ltp_packet(CRUDE, 7)]));
        assert_eq!(m.packets.len(), 1);
        assert_eq!(m.errors, vec![PacketError::UnknownLength(12)]);
    }

    #[test]
    fn longer_than_full_is_read_as_full() {
        let mut p = full_packet(CRUDE, 100, 99, 101);
        p.extend_from_slice(&[0; 8]);
        let m = parse_binary(&message(&[p]));
        assert_eq!(m.packets[0].kind, Some(PacketKind::Full));
        assert_eq!(m.packets[0].depth.as_ref().unwrap().sell[0].price_paise, 101);
    }

    #[test]
    fn malformed_input_never_panics() {
        // Empty, heartbeat, short count.
        assert_eq!(parse_binary(&[]), ParsedMessage::default());
        assert_eq!(parse_binary(&[0]), ParsedMessage::default());
        // Count says 2 but only one packet present: the first is kept.
        let mut m = message(&[ltp_packet(CRUDE, 9)]);
        m[1] = 2;
        let r = parse_binary(&m);
        assert_eq!(r.packets.len(), 1);
        assert_eq!(r.errors.len(), 1);
        // Declared length past the end.
        let r = parse_binary(&[0, 1, 0, 184, 1, 2, 3]);
        assert_eq!(r.packets.len(), 0);
        assert_eq!(r.errors, vec![PacketError::Truncated { declared: 184, available: 3 }]);
        // Zero length packet.
        let r = parse_binary(&[0, 1, 0, 0]);
        assert_eq!(r.errors, vec![PacketError::UnknownLength(0)]);
        // Deterministic pseudo-random garbage of many lengths.
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        for len in 0..600usize {
            let mut buf = Vec::with_capacity(len);
            for _ in 0..len {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                buf.push((seed & 0xff) as u8);
            }
            let _ = parse_binary(&buf);
            if len >= 4 {
                // Also with a plausible header.
                buf[0] = 0;
                buf[1] = 3;
                buf[2] = 0;
                buf[3] = [8u8, 28, 32, 44, 184][len % 5];
                let _ = parse_binary(&buf);
            }
        }
        // Negative and zero prices are kept as sent (the store ignores them).
        let r = parse_binary(&message(&[ltp_packet(CRUDE, -5)]));
        assert_eq!(r.packets[0].ltp_paise, -5);
    }

    #[test]
    fn text_frames() {
        let order = r#"{"type":"order","data":{"order_id":"2412100001","status":"OPEN","tradingsymbol":"CRUDEOIL26DECFUT",
            "exchange":"MCX","transaction_type":"BUY","order_type":"LIMIT","product":"NRML","quantity":1,
            "filled_quantity":0,"pending_quantity":1,"price":5123.5,"tag":"AAMT00000001"}}"#;
        match parse_text(order, 42) {
            TextMessage::Order(f) => {
                assert_eq!(f.order_id, "2412100001");
                assert_eq!(f.price_paise, Some(512_350));
                assert_eq!(f.tag.as_deref(), Some("AAMT00000001"));
                assert_eq!(f.received_at_ms, 42);
                assert_eq!(f.raw["order_id"], "2412100001");
            }
            other => panic!("unexpected {other:?}"),
        }
        assert_eq!(parse_text(r#"{"type":"error","data":"bad token"}"#, 0), TextMessage::Error("bad token".into()));
        assert_eq!(parse_text(r#"{"type":"message","data":"hello"}"#, 0), TextMessage::Message("hello".into()));
        assert!(matches!(parse_text("not json", 0), TextMessage::Other(_)));
        assert!(matches!(parse_text(r#"{"type":"order","data":{"status":1}}"#, 0), TextMessage::UnreadableOrder(_)));
        // A null status is read, not refused.
        assert!(matches!(
            parse_text(r#"{"type":"order","data":{"order_id":"1","status":null}}"#, 0),
            TextMessage::Order(_)
        ));
        assert!(matches!(parse_text(r#"{"type":"x"}"#, 0), TextMessage::Other(_)));
    }
}
