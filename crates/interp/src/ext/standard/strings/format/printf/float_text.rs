//! The `%e`, `%f` and `%g` families.
//!
//! Follows `ext/standard/formatted_print.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{pad, Spec};
use crate::control::Result;
use crate::interp::Interp;

const DEFAULT_PRECISION: i64 = 6;
const MAX_PRECISION: i64 = 53;

pub fn append(interp: &Interp, spec: &Spec, number: f64, kind: u8, out: &mut Vec<u8>) -> Result<()> {
    let mut precision = match spec.precision {
        None => DEFAULT_PRECISION,
        Some(-2) => 0,
        Some(p) => p,
    };
    if precision > MAX_PRECISION {
        let function = interp.stack.borrow().last().map(|e| e.function.to_vec()).unwrap_or_default();
        let function = String::from_utf8_lossy(&function);
        interp.notice(format!(
            "{function}(): Requested precision of {precision} digits was truncated to PHP maximum of {MAX_PRECISION} digits"
        ))?;
        precision = MAX_PRECISION;
    }
    if number.is_nan() {
        pad(spec, b"NaN", false, out);
        return Ok(());
    }
    if number.is_infinite() {
        let text: &[u8] = if number < 0.0 { b"-INF" } else { b"INF" };
        pad(spec, text, number < 0.0, out);
        return Ok(());
    }
    let text = match kind {
        b'f' | b'F' => signed(number, fixed(number.abs(), precision as usize), spec.plus),
        b'e' | b'E' => {
            let letter = char::from(kind);
            signed(number, exponential(number.abs(), precision as usize, letter), spec.plus)
        }
        _ => {
            let letter = if kind == b'G' || kind == b'H' { 'E' } else { 'e' };
            let text = general(number, precision, letter);
            if spec.plus && !text.starts_with('-') { format!("+{text}") } else { text }
        }
    };
    pad(spec, text.as_bytes(), text.starts_with('-'), out);
    Ok(())
}

/// Puts the sign back; negative zero has none.
fn signed(number: f64, digits: String, plus: bool) -> String {
    if number < 0.0 {
        format!("-{digits}")
    } else if plus {
        format!("+{digits}")
    } else {
        digits
    }
}

fn fixed(number: f64, precision: usize) -> String {
    format!("{number:.precision$}")
}

/// `1.500000e+3`: the exponent has a sign and no padding.
fn exponential(number: f64, precision: usize, letter: char) -> String {
    let text = format!("{number:.precision$e}");
    let (mantissa, exponent) = text.split_once('e').expect("exponent form");
    let sign = if exponent.starts_with('-') { "" } else { "+" };
    format!("{mantissa}{letter}{sign}{exponent}")
}

/// `%g`: `precision` significant digits without trailing zeros, in the
/// exponent form for very small and very large numbers. -1 asks for the
/// shortest digits that read back as the same number.
fn general(number: f64, precision: i64, letter: char) -> String {
    let (limit, text) = if precision == -1 {
        (17, format!("{:e}", number.abs()))
    } else {
        let digits = precision.max(1) as usize;
        (digits as i32, format!("{:.*e}", digits - 1, number.abs()))
    };
    let (mantissa, exponent) = text.split_once('e').expect("exponent form");
    let exponent: i32 = exponent.parse().expect("exponent");
    let mut digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let sign = if number.is_sign_negative() { "-" } else { "" };
    if exponent < -4 || exponent >= limit {
        let rest = if digits.len() > 1 { &digits[1..] } else { "0" };
        let plus = if exponent < 0 { "-" } else { "+" };
        return format!("{sign}{}.{rest}{letter}{plus}{}", &digits[..1], exponent.unsigned_abs());
    }
    if exponent < 0 {
        let zeros = "0".repeat((-exponent - 1) as usize);
        return format!("{sign}0.{zeros}{digits}");
    }
    let whole = exponent as usize + 1;
    if digits.len() <= whole {
        format!("{sign}{digits}{}", "0".repeat(whole - digits.len()))
    } else {
        format!("{sign}{}.{}", &digits[..whole], &digits[whole..])
    }
}
