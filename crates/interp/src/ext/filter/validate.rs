//! A close port of php-src 8.6 ext/filter (BSD-3-Clause, The PHP Group and
//! Contributors), logical_filters.c.

use super::flags::*;
use super::{Call, Outcome};
use crate::control::Result;
use blitz_runtime::Value;

/// White space at both ends does not count.
fn trim(s: &[u8]) -> &[u8] {
    let space = |b: &u8| matches!(b, b' ' | b'\t' | b'\r' | 0x0b | b'\n');
    let start = s.iter().position(|b| !space(b)).unwrap_or(s.len());
    let end = s.iter().rposition(|b| !space(b)).map_or(start, |i| i + 1);
    &s[start..end]
}

/// A decimal integer without leading zeros, `-0` and `+0` included.
fn parse_int(s: &[u8]) -> Option<i64> {
    let digits = s.strip_prefix(b"-").or_else(|| s.strip_prefix(b"+")).unwrap_or(s);
    if digits == b"0" {
        return Some(0);
    }
    if !matches!(digits.first(), Some(b'1'..=b'9')) || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let text = std::str::from_utf8(s).ok()?;
    text.parse().ok()
}

fn parse_radix(s: &[u8], radix: u32) -> Option<i64> {
    let mut value: u64 = 0;
    for &c in s {
        let digit = char::from(c).to_digit(radix)?;
        value = value.checked_mul(u64::from(radix))?.checked_add(u64::from(digit))?;
    }
    Some(value as i64)
}

pub fn int(call: &Call, s: &[u8]) -> Result<Outcome> {
    let p = trim(s);
    let value = match p {
        [] => None,
        [b'0', b'x' | b'X', rest @ ..] if call.flags & ALLOW_HEX != 0 => {
            (!rest.is_empty()).then(|| parse_radix(rest, 16)).flatten()
        }
        [b'0', rest @ ..] if call.flags & ALLOW_OCTAL != 0 => match rest {
            [b'o' | b'O', digits @ ..] => (!digits.is_empty()).then(|| parse_radix(digits, 8)).flatten(),
            _ => parse_radix(rest, 8),
        },
        [b'0'] => Some(0),
        [b'0', ..] => None,
        _ => parse_int(p),
    };
    let min = call.int_option(b"min_range");
    let max = call.int_option(b"max_range");
    Ok(match value {
        Some(v) if min.is_none_or(|m| v >= m) && max.is_none_or(|m| v <= m) => Outcome::Value(Value::Int(v)),
        _ => Outcome::Failed,
    })
}

pub fn boolean(s: &[u8]) -> Outcome {
    match trim(s).to_ascii_lowercase().as_slice() {
        b"" | b"0" | b"no" | b"off" | b"false" => Outcome::Value(Value::Bool(false)),
        b"1" | b"on" | b"yes" | b"true" => Outcome::Value(Value::Bool(true)),
        _ => Outcome::Failed,
    }
}

pub fn float(call: &Call, s: &[u8]) -> Result<Outcome> {
    let s = trim(s);
    if s.is_empty() {
        return Ok(Outcome::Failed);
    }
    let decimal = match call.string_option(b"decimal") {
        Some(d) if d.len() != 1 => return Err(call.value_error("\"decimal\" option must be one character long")),
        Some(d) => d[0],
        None => b'.',
    };
    let thousand = match call.string_option(b"thousand") {
        Some(t) if t.is_empty() => return Err(call.value_error("\"thousand\" option must not be empty")),
        Some(t) => t,
        None => b"',.".to_vec(),
    };
    // The number with the separators taken out, as Rust reads it.
    let mut number = Vec::new();
    let mut i = 0;
    let at = |i: usize| s.get(i).copied();
    let digits = |i: &mut usize, number: &mut Vec<u8>| {
        let mut count = 0;
        while let Some(c @ b'0'..=b'9') = at(*i) {
            number.push(c);
            *i += 1;
            count += 1;
        }
        count
    };
    if let Some(sign @ (b'+' | b'-')) = at(0) {
        number.push(sign);
        i = 1;
    }
    let mut first = true;
    loop {
        let count = digits(&mut i, &mut number);
        let c = at(i);
        if c.is_none() || c == Some(decimal) || matches!(c, Some(b'e' | b'E')) {
            if !first && count != 3 {
                return Ok(Outcome::Failed);
            }
            if c == Some(decimal) {
                number.push(b'.');
                i += 1;
                digits(&mut i, &mut number);
            }
            if let Some(e @ (b'e' | b'E')) = at(i) {
                number.push(e);
                i += 1;
                if let Some(sign @ (b'+' | b'-')) = at(i) {
                    number.push(sign);
                    i += 1;
                }
                digits(&mut i, &mut number);
            }
            break;
        }
        let grouped = call.flags & ALLOW_THOUSAND != 0 && c.is_some_and(|c| thousand.contains(&c));
        let fits = if first { (1..=3).contains(&count) } else { count == 3 };
        if !grouped || !fits {
            return Ok(Outcome::Failed);
        }
        first = false;
        i += 1;
    }
    let value = std::str::from_utf8(&number).ok().and_then(|t| t.parse::<f64>().ok());
    let Some(value) = value.filter(|_| i == s.len()) else {
        return Ok(Outcome::Failed);
    };
    let mantissa = number.split(|&c| c == b'e' || c == b'E').next().unwrap_or_default();
    let underflow = value == 0.0 && mantissa.iter().any(|c| (b'1'..=b'9').contains(c));
    let min = call.float_option(b"min_range");
    let max = call.float_option(b"max_range");
    if underflow || !value.is_finite() || min.is_some_and(|m| value < m) || max.is_some_and(|m| value > m) {
        return Ok(Outcome::Failed);
    }
    Ok(Outcome::Value(Value::Float(value)))
}

pub fn regexp(call: &Call, s: &[u8]) -> Result<Outcome> {
    let Some(pattern) = call.string_option(b"regexp") else {
        return Err(call.value_error("\"regexp\" option is missing"));
    };
    Ok(Outcome::keep_if(call.matches(&pattern, s)?, s))
}

pub fn domain(s: &[u8], hostname: bool) -> bool {
    let at = |i: usize| s.get(i).copied().unwrap_or(0);
    let alnum = |i: usize| at(i).is_ascii_alphanumeric();
    let end = s.len() - usize::from(s.ends_with(b"."));
    if end > 253 || at(0) == b'.' || (hostname && !alnum(0)) {
        return false;
    }
    let mut length = 1;
    for i in 0..end {
        let c = s[i];
        if c == b'.' {
            if at(i + 1) == b'.' || (hostname && (!alnum(i.wrapping_sub(1)) || !alnum(i + 1))) {
                return false;
            }
            length = 1;
        } else {
            if length > 63 || (hostname && (c != b'-' || at(i + 1) == 0) && !alnum(i)) {
                return false;
            }
            length += 1;
        }
    }
    true
}

fn userinfo(s: &[u8]) -> bool {
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:".contains(&c) {
            i += 1;
        } else if c == b'%' && i + 2 < s.len() && s[i + 1].is_ascii_digit() && s[i + 2].is_ascii_hexdigit() {
            i += 3;
        } else {
            return false;
        }
    }
    true
}

pub fn url(call: &Call, s: &[u8]) -> Result<Outcome> {
    if super::sanitize::url(s).len() != s.len() {
        return Ok(Outcome::Failed);
    }
    let Some((parser, parts)) = call.url_parts(s)? else {
        return Ok(Outcome::Failed);
    };
    let Some(scheme) = &parts.scheme else {
        return Ok(Outcome::Failed);
    };
    if scheme.eq_ignore_ascii_case(b"http") || scheme.eq_ignore_ascii_case(b"https") {
        let Some(host) = &parts.host else {
            return Ok(Outcome::Failed);
        };
        // The URI classes check their hosts themselves.
        let bracketed = host.strip_prefix(b"[").and_then(|h| h.strip_suffix(b"]"));
        if parser.is_parse_url() && !bracketed.is_some_and(|h| ipv6(h).is_some()) && !domain(host, true) {
            return Ok(Outcome::Failed);
        }
    }
    let missing = (parts.host.is_none() && !matches!(scheme.as_slice(), b"mailto" | b"news" | b"file"))
        || (call.flags & PATH_REQUIRED != 0 && parts.path.is_none())
        || (call.flags & QUERY_REQUIRED != 0 && parts.query.is_none());
    let bad_user = parser.is_parse_url() && [&parts.user, &parts.pass].into_iter().flatten().any(|u| !userinfo(u));
    Ok(Outcome::keep_if(!missing && !bad_user, s))
}

// The expressions of Michael Rushton's address check, as in logical_filters.c
// (Copyright (c) Michael Rushton 2009-2010, redistribution permitted with this
// notice).
const EMAIL_RE_UNICODE: &str = "/^(?!(?:(?:\\x22?\\x5C[\\x00-\\x7E]\\x22?)|(?:\\x22?[^\\x5C\\x22]\\x22?)){255,})(?!(?:(?:\\x22?\\x5C[\\x00-\\x7E]\\x22?)|(?:\\x22?[^\\x5C\\x22]\\x22?)){65,}@)(?:(?:[\\x21\\x23-\\x27\\x2A\\x2B\\x2D\\x2F-\\x39\\x3D\\x3F\\x5E-\\x7E\\pL\\pN]+)|(?:\\x22(?:[\\x01-\\x08\\x0B\\x0C\\x0E-\\x1F\\x21\\x23-\\x5B\\x5D-\\x7F\\pL\\pN]|(?:\\x5C[\\x00-\\x7F]))*\\x22))(?:\\.(?:(?:[\\x21\\x23-\\x27\\x2A\\x2B\\x2D\\x2F-\\x39\\x3D\\x3F\\x5E-\\x7E\\pL\\pN]+)|(?:\\x22(?:[\\x01-\\x08\\x0B\\x0C\\x0E-\\x1F\\x21\\x23-\\x5B\\x5D-\\x7F\\pL\\pN]|(?:\\x5C[\\x00-\\x7F]))*\\x22)))*@(?:(?:(?!.*[^.]{64,})(?:(?:(?:xn--)?[a-z0-9]+(?:-+[a-z0-9]+)*\\.){1,126}){1,}(?:(?:[a-z][a-z0-9]*)|(?:(?:xn--)[a-z0-9]+))(?:-+[a-z0-9]+)*)|(?:\\[(?:(?:IPv6:(?:(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){7})|(?:(?!(?:.*[a-f0-9][:\\]]){7,})(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,5})?::(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,5})?)))|(?:(?:IPv6:(?:(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){5}:)|(?:(?!(?:.*[a-f0-9]:){5,})(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,3})?::(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,3}:)?)))?(?:(?:25[0-5])|(?:2[0-4][0-9])|(?:1[0-9]{2})|(?:[1-9]?[0-9]))(?:\\.(?:(?:25[0-5])|(?:2[0-4][0-9])|(?:1[0-9]{2})|(?:[1-9]?[0-9]))){3}))\\]))$/iDu";
const EMAIL_RE_ASCII: &str = "/^(?!(?:(?:\\x22?\\x5C[\\x00-\\x7E]\\x22?)|(?:\\x22?[^\\x5C\\x22]\\x22?)){255,})(?!(?:(?:\\x22?\\x5C[\\x00-\\x7E]\\x22?)|(?:\\x22?[^\\x5C\\x22]\\x22?)){65,}@)(?:(?:[\\x21\\x23-\\x27\\x2A\\x2B\\x2D\\x2F-\\x39\\x3D\\x3F\\x5E-\\x7E]+)|(?:\\x22(?:[\\x01-\\x08\\x0B\\x0C\\x0E-\\x1F\\x21\\x23-\\x5B\\x5D-\\x7F]|(?:\\x5C[\\x00-\\x7F]))*\\x22))(?:\\.(?:(?:[\\x21\\x23-\\x27\\x2A\\x2B\\x2D\\x2F-\\x39\\x3D\\x3F\\x5E-\\x7E]+)|(?:\\x22(?:[\\x01-\\x08\\x0B\\x0C\\x0E-\\x1F\\x21\\x23-\\x5B\\x5D-\\x7F]|(?:\\x5C[\\x00-\\x7F]))*\\x22)))*@(?:(?:(?!.*[^.]{64,})(?:(?:(?:xn--)?[a-z0-9]+(?:-+[a-z0-9]+)*\\.){1,126}){1,}(?:(?:[a-z][a-z0-9]*)|(?:(?:xn--)[a-z0-9]+))(?:-+[a-z0-9]+)*)|(?:\\[(?:(?:IPv6:(?:(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){7})|(?:(?!(?:.*[a-f0-9][:\\]]){7,})(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,5})?::(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,5})?)))|(?:(?:IPv6:(?:(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){5}:)|(?:(?!(?:.*[a-f0-9]:){5,})(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,3})?::(?:[a-f0-9]{1,4}(?::[a-f0-9]{1,4}){0,3}:)?)))?(?:(?:25[0-5])|(?:2[0-4][0-9])|(?:1[0-9]{2})|(?:[1-9]?[0-9]))(?:\\.(?:(?:25[0-5])|(?:2[0-4][0-9])|(?:1[0-9]{2})|(?:[1-9]?[0-9]))){3}))\\]))$/iD";

pub fn email(call: &Call, s: &[u8]) -> Result<Outcome> {
    let pattern = if call.flags & EMAIL_UNICODE != 0 { EMAIL_RE_UNICODE } else { EMAIL_RE_ASCII };
    Ok(Outcome::keep_if(s.len() <= 320 && call.matches(pattern.as_bytes(), s)?, s))
}

fn ipv4(s: &[u8]) -> Option<[u16; 4]> {
    let mut out = [0; 4];
    let mut parts = s.split(|&c| c == b'.');
    for slot in &mut out {
        let part = parts.next()?;
        let leading_zero = part.len() > 1 && part[0] == b'0';
        if part.is_empty() || part.len() > 3 || leading_zero || !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        *slot = part.iter().fold(0, |n, &c| n * 10 + u16::from(c - b'0'));
        if *slot > 255 {
            return None;
        }
    }
    parts.next().is_none().then_some(out)
}

fn ipv6(s: &[u8]) -> Option<[u16; 8]> {
    let text = std::str::from_utf8(s).ok()?;
    let address: std::net::Ipv6Addr = text.parse().ok()?;
    Some(address.segments())
}

/// Whether an address of a special block of RFC 6890 is global, reserved or
/// private; `None` for an address in no such block.
fn ipv4_status(ip: [u16; 4]) -> Option<(bool, bool, bool)> {
    const GLOBAL: (bool, bool, bool) = (true, false, false);
    const RESERVED: (bool, bool, bool) = (false, true, false);
    const PRIVATE: (bool, bool, bool) = (false, false, true);
    const OTHER: (bool, bool, bool) = (false, false, false);
    Some(match ip {
        [0 | 127, ..] | [169, 254, ..] | [240..=255, ..] => RESERVED,
        [10, ..] | [172, 16..=31, ..] | [192, 168, ..] => PRIVATE,
        [192, 88, 99, _] => GLOBAL,
        [100, 64..=127, ..] | [192, 0, 0 | 2, _] | [198, 18..=19, ..] | [198, 51, 100, _] | [203, 0, 113, _] => OTHER,
        _ => return None,
    })
}

fn ipv6_status(ip: [u16; 8]) -> Option<(bool, bool, bool)> {
    const GLOBAL: (bool, bool, bool) = (true, false, false);
    const RESERVED: (bool, bool, bool) = (false, true, false);
    const PRIVATE: (bool, bool, bool) = (false, false, true);
    const OTHER: (bool, bool, bool) = (false, false, false);
    Some(match ip {
        [0, 0, 0, 0, 0, 0, 0, 0 | 1] | [0, 0, 0, 0, 0, 0xffff, ..] | [0xfe80..=0xfebf, ..] => RESERVED,
        [0x64, 0xff9b, ..] => GLOBAL,
        [0xfc00..=0xfdff, ..] => PRIVATE,
        [0x100, 0, 0, 0, ..] | [0x2001, 0..=0x1ff, ..] | [0x2001, 0xdb8, ..] | [0x2002, ..] => OTHER,
        _ => return None,
    })
}

pub fn ip(call: &Call, s: &[u8]) -> Outcome {
    let six = s.contains(&b':');
    let (want4, want6) = (call.flags & IPV4 != 0, call.flags & IPV6 != 0);
    if want4 != want6 && want6 != six {
        return Outcome::Failed;
    }
    let status = if six { ipv6(s).map(ipv6_status) } else { ipv4(s).map(ipv4_status) };
    let Some(status) = status else {
        return Outcome::Failed;
    };
    if let Some((global, reserved, private)) = status
        && ((call.flags & GLOBAL_RANGE != 0 && !global)
            || (call.flags & NO_PRIV_RANGE != 0 && private)
            || (call.flags & NO_RES_RANGE != 0 && reserved))
    {
        return Outcome::Failed;
    }
    Outcome::keep_if(true, s)
}

pub fn mac(call: &Call, s: &[u8]) -> Result<Outcome> {
    let expected = call.string_option(b"separator");
    if expected.as_ref().is_some_and(|e| e.len() != 1) {
        return Err(call.value_error("\"separator\" option must be one character long"));
    }
    let (count, length, separator) = match (s.len(), s.get(2)) {
        (14, _) => (3, 4, b'.'),
        (17, Some(b'-')) => (6, 2, b'-'),
        (17, Some(b':')) => (6, 2, b':'),
        _ => return Ok(Outcome::Failed),
    };
    let mut groups = s.split(|&c| c == separator);
    let good = (0..count).all(|_| groups.next().is_some_and(|g| g.len() == length && parse_radix(g, 16).is_some()));
    let right = expected.is_none_or(|e| e[0] == separator);
    Ok(Outcome::keep_if(good && right && groups.next().is_none(), s))
}
