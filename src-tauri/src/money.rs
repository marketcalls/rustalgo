//! Money helpers. Prices and amounts are integer paise (`i64`) everywhere in Rust
//! and on the IPC wire. Rupees appear only at the Kite boundary (JSON floats in
//! responses, decimal strings in form parameters) and in the frontend formatter.

use serde::{Deserialize, Deserializer};

/// Integer paise (1 rupee = 100 paise).
pub type Paise = i64;

/// Paise per rupee.
pub const PAISE_PER_RUPEE: i64 = 100;

/// Largest rupee magnitude accepted from Kite floats (guards against overflow).
const MAX_RUPEES: f64 = 9.0e13;

/// Converts a rupee float (Kite JSON) to paise, rounding half away from zero.
/// Returns `None` for NaN, infinity or absurd magnitudes.
pub fn rupees_f64_to_paise(rupees: f64) -> Option<Paise> {
    if !rupees.is_finite() || rupees.abs() > MAX_RUPEES {
        return None;
    }
    Some((rupees * 100.0).round() as i64)
}

/// Parses a decimal rupee string exactly. At most two significant decimals are
/// allowed; further decimals must be zeros (`"25950.0"`, `"292.50"` are fine,
/// `"0.0025"` is not representable and gives `None`).
pub fn parse_rupees_exact(s: &str) -> Option<Paise> {
    let (neg, whole, frac) = split_decimal(s)?;
    let (head, tail) = if frac.len() > 2 { frac.split_at(2) } else { (frac, "") };
    if !tail.bytes().all(|b| b == b'0') {
        return None;
    }
    let paise = assemble(whole, head)?;
    Some(if neg { -paise } else { paise })
}

/// Parses a decimal rupee string, rounding to the nearest paisa (half away from zero).
/// Used for informational prices such as `last_price` in the instruments dump.
pub fn parse_rupees_rounded(s: &str) -> Option<Paise> {
    let (neg, whole, frac) = split_decimal(s)?;
    let (head, tail) = if frac.len() > 2 { frac.split_at(2) } else { (frac, "") };
    let mut paise = assemble(whole, head)?;
    if tail.as_bytes().first().is_some_and(|b| *b >= b'5') {
        paise = paise.checked_add(1)?;
    }
    Some(if neg { -paise } else { paise })
}

fn split_decimal(s: &str) -> Option<(bool, &str, &str)> {
    let s = s.trim();
    let (neg, body) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let (whole, frac) = match body.split_once('.') {
        Some((w, f)) => (w, f),
        None => (body, ""),
    };
    if whole.is_empty() && frac.is_empty() {
        return None;
    }
    if !whole.bytes().all(|b| b.is_ascii_digit()) || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((neg, whole, frac))
}

fn assemble(whole: &str, head: &str) -> Option<Paise> {
    let rupees: i64 = if whole.is_empty() { 0 } else { whole.parse().ok()? };
    let mut cents: i64 = if head.is_empty() { 0 } else { head.parse().ok()? };
    if head.len() == 1 {
        cents *= 10;
    }
    rupees.checked_mul(PAISE_PER_RUPEE)?.checked_add(cents)
}

/// Rupee string with exactly two decimals, for Kite form parameters
/// (`price`, `trigger_price`). Example: 512300 gives `"5123.00"`, -5 gives `"-0.05"`.
pub fn paise_to_rupee_string(paise: Paise) -> String {
    let sign = if paise < 0 { "-" } else { "" };
    let abs = paise.unsigned_abs();
    format!("{sign}{}.{:02}", abs / 100, abs % 100)
}

/// Rupee string without trailing zeros: whole rupees print without decimals,
/// otherwise two decimals with trailing zeros trimmed. Used for option strike
/// text: 2595000 gives `"25950"`, 29250 gives `"292.5"`, 12525 gives `"125.25"`.
pub fn paise_to_trimmed_string(paise: Paise) -> String {
    let sign = if paise < 0 { "-" } else { "" };
    let abs = paise.unsigned_abs();
    let (whole, frac) = (abs / 100, abs % 100);
    if frac == 0 {
        format!("{sign}{whole}")
    } else if frac % 10 == 0 {
        format!("{sign}{whole}.{}", frac / 10)
    } else {
        format!("{sign}{whole}.{frac:02}")
    }
}

/// Rounding direction for tick rounding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickRound {
    /// Nearest tick, half away from zero.
    Nearest,
    /// Towards negative infinity.
    Down,
    /// Towards positive infinity.
    Up,
}

/// True when `price` is a whole multiple of `tick` (both paise, tick > 0).
pub fn is_tick_multiple(price: Paise, tick: Paise) -> bool {
    tick > 0 && price % tick == 0
}

/// Rounds a price to a tick. A non-positive tick returns the price unchanged.
pub fn round_to_tick(price: Paise, tick: Paise, mode: TickRound) -> Paise {
    if tick <= 0 {
        return price;
    }
    let floor = price.div_euclid(tick) * tick;
    let rem = price - floor;
    match mode {
        TickRound::Down => floor,
        TickRound::Up => {
            if rem == 0 {
                floor
            } else {
                floor + tick
            }
        }
        TickRound::Nearest => {
            // Half away from zero.
            let twice = rem * 2;
            if twice > tick || (twice == tick && price > 0) {
                floor + tick
            } else {
                floor
            }
        }
    }
}

/// `a * b / d` computed in i128 with half away from zero rounding.
/// Returns `None` when `d == 0` or the result does not fit in i64.
/// Used for proportional cost on partial reductions and pro rata margin release.
pub fn mul_div_round(a: i64, b: i64, d: i64) -> Option<i64> {
    if d == 0 {
        return None;
    }
    let num = a as i128 * b as i128;
    let d = d as i128;
    let q = num / d;
    let r = num % d;
    let adjust = if (r.abs() * 2) >= d.abs() { if (num < 0) != (d < 0) { -1 } else { 1 } } else { 0 };
    i64::try_from(q + adjust).ok()
}

/// Serde helper: Kite rupee float (or numeric string) to paise. `null` is an error;
/// use [`serde_rupees_opt`] for nullable fields.
pub mod serde_rupees {
    use super::*;

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Paise, D::Error> {
        match NumOrStr::deserialize(d)? {
            NumOrStr::Num(v) => {
                rupees_f64_to_paise(v).ok_or_else(|| serde::de::Error::custom("rupee value out of range"))
            }
            NumOrStr::Str(s) => {
                parse_rupees_rounded(&s).ok_or_else(|| serde::de::Error::custom("invalid rupee string"))
            }
        }
    }
}

/// Serde helper: nullable or missing Kite rupee value to `Option<Paise>`.
/// Use with `#[serde(default, deserialize_with = "money::serde_rupees_opt::deserialize")]`.
pub mod serde_rupees_opt {
    use super::*;

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Paise>, D::Error> {
        match Option::<NumOrStr>::deserialize(d)? {
            None => Ok(None),
            Some(NumOrStr::Num(v)) => Ok(rupees_f64_to_paise(v)),
            Some(NumOrStr::Str(s)) if s.trim().is_empty() => Ok(None),
            Some(NumOrStr::Str(s)) => Ok(parse_rupees_rounded(&s)),
        }
    }
}

/// Serde helper: serialise paise as a rupee JSON number (Kite JSON bodies such
/// as `POST /margins/orders`). Use with `#[serde(serialize_with = "money::ser_rupees")]`.
pub fn ser_rupees<S: serde::Serializer>(paise: &Paise, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_f64(*paise as f64 / 100.0)
}

/// Optional variant of [`ser_rupees`]; `None` serialises as 0 (Kite expects a number).
pub fn ser_rupees_opt<S: serde::Serializer>(paise: &Option<Paise>, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_f64(paise.unwrap_or(0) as f64 / 100.0)
}

#[derive(Deserialize)]
#[serde(untagged)]
enum NumOrStr {
    Num(f64),
    Str(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn float_conversion_rounds_half_away() {
        assert_eq!(rupees_f64_to_paise(0.05), Some(5));
        assert_eq!(rupees_f64_to_paise(5123.3), Some(512330));
        assert_eq!(rupees_f64_to_paise(-2.5), Some(-250));
        assert_eq!(rupees_f64_to_paise(292.5), Some(29250));
        assert_eq!(rupees_f64_to_paise(f64::NAN), None);
        assert_eq!(rupees_f64_to_paise(f64::INFINITY), None);
    }

    #[test]
    fn exact_parse() {
        assert_eq!(parse_rupees_exact("25950.0"), Some(2595000));
        assert_eq!(parse_rupees_exact("292.5"), Some(29250));
        assert_eq!(parse_rupees_exact("0.05"), Some(5));
        assert_eq!(parse_rupees_exact("1"), Some(100));
        assert_eq!(parse_rupees_exact("0.0025"), None);
        assert_eq!(parse_rupees_exact("0.10000"), Some(10));
        assert_eq!(parse_rupees_exact("-3.5"), Some(-350));
        assert_eq!(parse_rupees_exact(""), None);
        assert_eq!(parse_rupees_exact("abc"), None);
        assert_eq!(parse_rupees_exact("1e5"), None);
    }

    #[test]
    fn rounded_parse() {
        assert_eq!(parse_rupees_rounded("0.0025"), Some(0));
        assert_eq!(parse_rupees_rounded("83.1275"), Some(8313));
        assert_eq!(parse_rupees_rounded("83.1249"), Some(8312));
    }

    #[test]
    fn rupee_strings() {
        assert_eq!(paise_to_rupee_string(512300), "5123.00");
        assert_eq!(paise_to_rupee_string(5), "0.05");
        assert_eq!(paise_to_rupee_string(-5), "-0.05");
        assert_eq!(paise_to_trimmed_string(2595000), "25950");
        assert_eq!(paise_to_trimmed_string(29250), "292.5");
        assert_eq!(paise_to_trimmed_string(12525), "125.25");
        assert_eq!(paise_to_trimmed_string(5), "0.05");
    }

    #[test]
    fn tick_rounding() {
        assert!(is_tick_multiple(512300, 100));
        assert!(!is_tick_multiple(512305, 10));
        assert!(!is_tick_multiple(100, 0));
        assert_eq!(round_to_tick(512307, 5, TickRound::Nearest), 512305);
        assert_eq!(round_to_tick(512308, 5, TickRound::Nearest), 512310);
        assert_eq!(round_to_tick(1005, 10, TickRound::Nearest), 1010);
        assert_eq!(round_to_tick(512307, 5, TickRound::Down), 512305);
        assert_eq!(round_to_tick(512306, 5, TickRound::Up), 512310);
        assert_eq!(round_to_tick(512310, 5, TickRound::Up), 512310);
    }

    #[test]
    fn mul_div_half_away_from_zero() {
        assert_eq!(mul_div_round(10, 1, 4), Some(3)); // 2.5 -> 3
        assert_eq!(mul_div_round(-10, 1, 4), Some(-3)); // -2.5 -> -3
        assert_eq!(mul_div_round(7, 1, 3), Some(2));
        assert_eq!(mul_div_round(i64::MAX, 2, 2), Some(i64::MAX));
        assert_eq!(mul_div_round(1, 1, 0), None);
    }

    #[test]
    fn serde_helpers() {
        #[derive(Deserialize)]
        struct Row {
            #[serde(deserialize_with = "serde_rupees::deserialize")]
            price: Paise,
            #[serde(default, deserialize_with = "serde_rupees_opt::deserialize")]
            avg: Option<Paise>,
        }
        let r: Row = serde_json::from_str(r#"{"price": 5123.3, "avg": null}"#).unwrap();
        assert_eq!(r.price, 512330);
        assert_eq!(r.avg, None);
        let r: Row = serde_json::from_str(r#"{"price": "1.5"}"#).unwrap();
        assert_eq!(r.price, 150);
        assert_eq!(r.avg, None);
    }
}
