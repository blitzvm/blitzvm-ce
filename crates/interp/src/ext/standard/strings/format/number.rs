//! `number_format`.
//!
//! Rounding follows `_php_math_round` in ext/standard/math.c of php-src (Copyright
//! The PHP Group and Contributors, Jim Winstead, Stig Sæther Bakken, Zeev
//! Suraski and others), Modified BSD License (BSD-3-Clause).

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

/// PHP's printf never writes more decimals than this; the rest are zeros.
const MAX_DIGITS: usize = 500;

pub fn register(table: &mut Table) {
    table.add("number_format", number_format);
}

fn number_format(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(0);
    let number = args.float(0);
    let decimals = args.int(1);
    let point = args.non_null(2).map_or(b".".to_vec(), |_| args.str(2).to_vec());
    let separator = args.non_null(3).map_or(b",".to_vec(), |_| args.str(3).to_vec());
    let Ok(decimals) = i32::try_from(decimals) else {
        return Err(interp.value_error(format!(
            "number_format(): Argument #2 ($decimals) must be between {} and {}",
            i32::MIN,
            i32::MAX
        )));
    };

    // An int is written exactly, and so is a float too large to have decimals.
    let exact = match value {
        Value::Int(int) => Some(int),
        _ => (number.abs() >= 4_503_599_627_370_496.0 && number >= i64::MIN as f64 && number < i64::MAX as f64)
            .then_some(number as i64),
    };
    if let Some(int) = exact {
        let (magnitude, negative) = round_int(int, decimals);
        return Ok(write(&magnitude.to_string(), "", decimals.max(0) as usize, negative, &point, &separator));
    }

    let rounded = round(number.abs(), decimals);
    if !rounded.is_finite() {
        let text = if rounded.is_nan() { "nan" } else { "inf" };
        return Ok(Value::from(text));
    }
    let decimals = decimals.max(0) as usize;
    let digits = format!("{rounded:.*}", decimals.min(MAX_DIGITS));
    let (whole, fraction) = digits.split_once('.').unwrap_or((&digits, ""));

    // A number that rounds to zero loses its sign.
    Ok(write(whole, fraction, decimals, number < 0.0 && rounded != 0.0, &point, &separator))
}

/// The magnitude of an int rounded half up at negative places, and whether a
/// sign is still to be written.
fn round_int(int: i64, decimals: i32) -> (u64, bool) {
    let mut magnitude = int.unsigned_abs();
    if decimals < 0 {
        magnitude = match 10u64.checked_pow(decimals.unsigned_abs()) {
            Some(power) => {
                let rest = magnitude % power;
                (magnitude / power + u64::from(rest >= power / 2)).wrapping_mul(power)
            }
            None => 0,
        };
    }
    (magnitude, int < 0 && magnitude != 0)
}

/// Puts the sign, the separators and the decimals around the digits.
fn write(whole: &str, fraction: &str, decimals: usize, negative: bool, point: &[u8], separator: &[u8]) -> Value {
    let mut out = Vec::new();
    if negative {
        out.push(b'-');
    }
    for (index, digit) in whole.bytes().enumerate() {
        if index > 0 && (whole.len() - index) % 3 == 0 {
            out.extend_from_slice(separator);
        }
        out.push(digit);
    }
    if decimals > 0 {
        out.extend_from_slice(point);
        out.extend_from_slice(fraction.as_bytes());
        out.resize(out.len() + decimals - fraction.len(), b'0');
    }
    Value::str(out)
}

/// Rounds a non-negative number half up at `places` decimals, correcting for
/// the error of scaling: 0.285 * 100 is 28.499999..., but 0.285 must round up.
fn round(value: f64, places: i32) -> f64 {
    if !value.is_finite() || value == 0.0 || (places == 0 && value == value.trunc()) {
        return value;
    }
    let exponent = 10f64.powi(places.saturating_abs());
    let scale = |v: f64| if places > 0 { v * exponent } else { v / exponent };
    let unscale = |v: f64| if places > 0 { v / exponent } else { v * exponent };
    let mut integral = scale(value).floor();
    if unscale(integral + 1.0) == value {
        integral += 1.0;
    }
    // Beyond the precision of a float there is nothing to round.
    if integral >= 1e16 {
        return value;
    }
    let half = unscale(integral + 0.5);
    if value >= half {
        integral += 1.0;
    }
    unscale(integral)
}
