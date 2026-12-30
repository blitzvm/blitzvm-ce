//! The numbers of `sscanf`. Each function returns the value and the length
//! taken, or `Err(input ran out)` if there is no number.
//!
//! Follows `ext/standard/scanf.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use blitz_runtime::Value;

/// PHP collects a number into a buffer of this size.
const LONGEST: usize = 63;

fn limit(width: usize) -> usize {
    if width == 0 { LONGEST } else { width.min(LONGEST) }
}

pub fn integer(input: &[u8], width: usize, kind: u8) -> Result<(Value, usize), bool> {
    // 0 means "decide from the prefix".
    let mut base = match kind {
        b'i' => 0,
        b'o' => 8,
        b'x' | b'X' => 16,
        _ => 10,
    };
    let mut sign_allowed = true;
    let mut x_allowed = false;
    let mut no_digits = true;
    let mut no_zero = true;
    let mut length = 0;
    while length < limit(width) {
        let Some(&c) = input.get(length) else {
            break;
        };
        match c {
            b'0' => {
                if base == 16 {
                    x_allowed = true;
                }
                if base == 0 {
                    base = 8;
                    x_allowed = true;
                }
                if no_zero {
                    no_zero = false;
                } else {
                    x_allowed = false;
                }
                (sign_allowed, no_digits) = (false, false);
            }
            b'1'..=b'9' => {
                if base == 0 {
                    base = 10;
                }
                if c >= b'8' && base <= 8 {
                    break;
                }
                (sign_allowed, x_allowed, no_digits) = (false, false, false);
            }
            b'a'..=b'f' | b'A'..=b'F' => {
                if base <= 10 {
                    break;
                }
                (sign_allowed, x_allowed, no_digits) = (false, false, false);
            }
            b'+' | b'-' if sign_allowed => sign_allowed = false,
            b'x' | b'X' if x_allowed && length == 1 => {
                base = 16;
                x_allowed = false;
            }
            _ => break,
        }
        length += 1;
    }
    if no_digits {
        return Err(length >= input.len());
    }
    // A trailing x of "0x" is given back.
    if matches!(input[length - 1], b'x' | b'X') {
        length -= 1;
    }
    Ok((convert(&input[..length], base, kind == b'u'), length))
}

/// C's `strtol`, or for `%u` `strtoul`, whose values above the int range PHP
/// returns as strings.
fn convert(text: &[u8], base: u32, unsigned: bool) -> Value {
    let negative = text.first() == Some(&b'-');
    let mut digits = text.strip_prefix(b"-").or_else(|| text.strip_prefix(b"+")).unwrap_or(text);
    if base == 16 && (digits.starts_with(b"0x") || digits.starts_with(b"0X")) {
        digits = &digits[2..];
    }
    let base = if base == 0 { 10 } else { base };
    let magnitude = digits.iter().try_fold(0u64, |n, &c| {
        let digit = char::from(c).to_digit(base)?;
        n.checked_mul(u64::from(base))?.checked_add(u64::from(digit))
    });
    if unsigned {
        let value = match magnitude {
            Some(m) if negative => m.wrapping_neg(),
            Some(m) => m,
            None => u64::MAX,
        };
        return match i64::try_from(value) {
            Ok(value) => Value::Int(value),
            Err(_) => Value::str(value.to_string().into_bytes()),
        };
    }
    let value = magnitude.map(i128::from).map(|m| if negative { -m } else { m });
    Value::Int(match value {
        Some(v) => v.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64,
        None if negative => i64::MIN,
        None => i64::MAX,
    })
}

pub fn float(input: &[u8], width: usize) -> Result<(f64, usize), bool> {
    let mut sign_allowed = true;
    let mut point_allowed = true;
    let mut exponent_allowed = true;
    let mut no_digits = true;
    let mut length = 0;
    while length < limit(width) {
        let Some(&c) = input.get(length) else {
            break;
        };
        match c {
            b'0'..=b'9' => (sign_allowed, no_digits) = (false, false),
            b'+' | b'-' if sign_allowed => sign_allowed = false,
            b'.' if point_allowed => (sign_allowed, point_allowed) = (false, false),
            // An exponent needs a digit before it, and then one after it.
            b'e' | b'E' if exponent_allowed && !no_digits => {
                (exponent_allowed, point_allowed) = (false, false);
                (sign_allowed, no_digits) = (true, true);
            }
            _ => break,
        }
        length += 1;
    }
    if no_digits {
        if exponent_allowed {
            return Err(length >= input.len());
        }
        // Give back a bad exponent: "e" and maybe a sign.
        length -= 1;
        if !matches!(input[length], b'e' | b'E') {
            length -= 1;
        }
    }
    let text = std::str::from_utf8(&input[..length]).unwrap_or_default();
    Ok((text.parse().unwrap_or(0.0), length))
}
