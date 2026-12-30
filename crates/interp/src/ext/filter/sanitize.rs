//! A close port of php-src 8.6 ext/filter (BSD-3-Clause, The PHP Group and
//! Contributors), sanitizing_filters.c.

use super::flags::*;
use super::{Call, Outcome};
use crate::control::Result;
use blitz_runtime::Value;

/// Writes the chosen bytes as `&#n;`.
fn encode(s: &[u8], chosen: impl Fn(u8) -> bool) -> Vec<u8> {
    let mut out = Vec::new();
    for &c in s {
        if chosen(c) {
            out.extend_from_slice(format!("&#{c};").as_bytes());
        } else {
            out.push(c);
        }
    }
    out
}

fn strip(s: &[u8], flags: i64) -> Vec<u8> {
    s.iter()
        .copied()
        .filter(|&c| {
            !((c >= 127 && flags & STRIP_HIGH != 0)
                || (c < 32 && flags & STRIP_LOW != 0)
                || (c == b'`' && flags & STRIP_BACKTICK != 0))
        })
        .collect()
}

/// The bytes the `FILTER_FLAG_ENCODE_*` flags ask for.
fn asked(flags: i64, c: u8) -> bool {
    (c == b'&' && flags & ENCODE_AMP != 0)
        || (c < 32 && flags & ENCODE_LOW != 0)
        || (c >= 127 && flags & ENCODE_HIGH != 0)
}

fn text(flags: i64, s: Vec<u8>) -> Outcome {
    Outcome::Value(if s.is_empty() && flags & EMPTY_STRING_NULL != 0 { Value::Null } else { Value::str(s) })
}

fn keep(s: &[u8], others: &[u8], letters: bool, digits: bool) -> Vec<u8> {
    s.iter()
        .copied()
        .filter(|c| (letters && c.is_ascii_alphabetic()) || (digits && c.is_ascii_digit()) || others.contains(c))
        .collect()
}

pub fn url(s: &[u8]) -> Vec<u8> {
    keep(s, b"$-_.+!*'(),{}|\\^~[]`<>#%\";/?:@&=", true, true)
}

/// The deprecated `FILTER_SANITIZE_STRING`.
pub fn string(call: &Call, s: &[u8]) -> Result<Outcome> {
    let flags = call.flags;
    let quote = |c: u8| (c == b'\'' || c == b'"') && flags & NO_ENCODE_QUOTES == 0;
    let encoded = encode(&strip(s, flags), |c| quote(c) || asked(flags, c));
    let stripped = crate::ext::standard::strings::basic::tags::strip_tags_of(&encoded, b"", true);
    Ok(text(flags, stripped))
}

pub fn encoded(call: &Call, s: &[u8]) -> Outcome {
    let mut out = Vec::new();
    for c in strip(s, call.flags) {
        if c.is_ascii_alphanumeric() || b"-._".contains(&c) {
            out.push(c);
        } else {
            out.extend_from_slice(format!("%{c:02X}").as_bytes());
        }
    }
    Outcome::Value(Value::str(out))
}

pub fn special_chars(call: &Call, s: &[u8]) -> Outcome {
    let high = call.flags & ENCODE_HIGH != 0;
    let out = encode(&strip(s, call.flags), |c| b"'\"<>&".contains(&c) || c < 32 || (high && c >= 127));
    Outcome::Value(Value::str(out))
}

pub fn full_special_chars(call: &Call, s: &[u8]) -> Result<Outcome> {
    let quotes = if call.flags & NO_ENCODE_QUOTES == 0 { 3 } else { 0 };
    let arguments = vec![Value::str(s), Value::Int(quotes), Value::Null, Value::Bool(false)];
    Ok(Outcome::Value(call.function(b"htmlentities", arguments)?))
}

pub fn unsafe_raw(call: &Call, s: &[u8]) -> Outcome {
    let flags = call.flags;
    if flags != 0 && !s.is_empty() {
        let out = encode(&strip(s, flags), |c| asked(flags, c));
        Outcome::Value(Value::str(out))
    } else {
        text(flags, s.to_vec())
    }
}

pub fn email(s: &[u8]) -> Outcome {
    Outcome::Value(Value::str(keep(s, b"!#$%&'*+-=?^_`{|}~@.[]", true, true)))
}

pub fn number_int(s: &[u8]) -> Outcome {
    Outcome::Value(Value::str(keep(s, b"+-", false, true)))
}

pub fn number_float(call: &Call, s: &[u8]) -> Outcome {
    let mut others = b"+-".to_vec();
    if call.flags & ALLOW_FRACTION != 0 {
        others.push(b'.');
    }
    if call.flags & ALLOW_THOUSAND != 0 {
        others.push(b',');
    }
    if call.flags & ALLOW_SCIENTIFIC != 0 {
        others.extend_from_slice(b"eE");
    }
    Outcome::Value(Value::str(keep(s, &others, false, true)))
}

pub fn add_slashes(s: &[u8]) -> Outcome {
    let mut out = Vec::new();
    for &c in s {
        match c {
            b'\'' | b'"' | b'\\' => out.extend_from_slice(&[b'\\', c]),
            0 => out.extend_from_slice(b"\\0"),
            _ => out.push(c),
        }
    }
    Outcome::Value(Value::str(out))
}
