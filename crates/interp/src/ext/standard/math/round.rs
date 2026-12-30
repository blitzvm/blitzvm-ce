//! `round()` with every rounding mode.
//!
//! Ported from php-src `ext/standard/math.c` (PHP 8.6).
//! Authors: Jim Winstead, Stig Sæther Bakken, Zeev Suraski, Thies C. Arntzen, Saki Takamachi and others.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Key, Value};

#[derive(Clone, Copy)]
enum Mode {
    HalfUp,
    HalfDown,
    HalfEven,
    HalfOdd,
    Ceiling,
    Floor,
    TowardZero,
    AwayFromZero,
}

pub fn register(table: &mut Table) {
    table.add("round", round);
}

/// The `PHP_ROUND_*` constants.
fn mode_of_int(mode: i64) -> Option<Mode> {
    Some(match mode {
        1 => Mode::HalfUp,
        2 => Mode::HalfDown,
        3 => Mode::HalfEven,
        4 => Mode::HalfOdd,
        5 => Mode::Ceiling,
        6 => Mode::Floor,
        7 => Mode::TowardZero,
        8 => Mode::AwayFromZero,
        _ => return None,
    })
}

fn mode_of_case(name: &[u8]) -> Option<Mode> {
    Some(match name {
        b"HalfAwayFromZero" => Mode::HalfUp,
        b"HalfTowardsZero" => Mode::HalfDown,
        b"HalfEven" => Mode::HalfEven,
        b"HalfOdd" => Mode::HalfOdd,
        b"TowardsZero" => Mode::TowardZero,
        b"AwayFromZero" => Mode::AwayFromZero,
        b"NegativeInfinity" => Mode::Floor,
        b"PositiveInfinity" => Mode::Ceiling,
        _ => return None,
    })
}

fn round(interp: &Interp, args: &mut Args) -> Result<Value> {
    let precision = args.int(1).clamp(i64::from(i32::MIN) + 1, i64::from(i32::MAX)) as i32;
    let mode = match args.get(2) {
        Value::Null if args.len() < 3 => Some(Mode::HalfUp),
        Value::Object(case) => match case.props.borrow().get(&Key::from("name")) {
            Some(Value::String(name)) => mode_of_case(&name),
            _ => None,
        },
        _ => mode_of_int(args.int(2)),
    };
    let Some(mode) = mode else {
        return Err(interp.value_error("round(): Argument #3 ($mode) must be a valid rounding mode (RoundingMode::*)"));
    };
    if matches!(args.get(0), Value::Int(_)) && precision >= 0 {
        return Ok(Value::Float(args.float(0)));
    }
    Ok(Value::Float(round_to(args.float(0), precision, mode)))
}

/// Rounds to `places` decimals (negative: before the point). PHP's algorithm,
/// which treats a number as the decimal it was written as: 0.285 rounds to
/// 0.29 although its binary value is a little smaller.
fn round_to(value: f64, places: i32, mode: Mode) -> f64 {
    if !value.is_finite() || value == 0.0 || (places == 0 && value == value.trunc()) {
        return value;
    }
    let exponent = power_of_ten(places.unsigned_abs());
    let scale = |x: f64| if places > 0 { x * exponent } else { x / exponent };
    let unscale = |x: f64| if places > 0 { x / exponent } else { x * exponent };

    let mut integral = if value >= 0.0 { scale(value).floor() } else { scale(value).ceil() };
    // Scaling can fall just short of a whole number; take the next one if it
    // gives the value back exactly.
    let next = if value >= 0.0 { integral + 1.0 } else { integral - 1.0 };
    if unscale(next) == value {
        integral = next;
    }
    if integral.abs() >= 1e16 {
        return value;
    }
    let rounded = apply_mode(integral, value, |x| unscale(x).abs(), mode);
    if places.unsigned_abs() < 23 {
        return unscale(rounded);
    }
    // Far from 1, dividing is not exact: go through the decimal text.
    match format!("{rounded:.0}e{}", -i64::from(places)).parse::<f64>() {
        Ok(number) if number.is_finite() => number,
        _ => value,
    }
}

fn power_of_ten(power: u32) -> f64 {
    match power {
        // The exact powers, as written.
        0..=22 => format!("1e{power}").parse().unwrap_or(f64::INFINITY),
        _ => 10f64.powf(f64::from(power)),
    }
}

/// Decides whether `integral` (the value cut off toward zero) moves one away.
fn apply_mode(integral: f64, value: f64, unscaled: impl Fn(f64) -> f64, mode: Mode) -> f64 {
    let away = integral + 1f64.copysign(integral);
    let size = value.abs();
    // The value that is exactly half way, and the one with nothing cut off.
    let half = unscaled(integral + 0.5f64.copysign(integral));
    let whole = unscaled(integral);
    let odd = integral % 2.0 != 0.0;
    let up = match mode {
        Mode::HalfUp => size >= half,
        Mode::HalfDown => size > half,
        Mode::HalfEven => size > half || (size == half && odd),
        Mode::HalfOdd => size > half || (size == half && !odd),
        Mode::Ceiling => return if value > 0.0 && size > whole { integral + 1.0 } else { integral },
        Mode::Floor => return if value < 0.0 && size > whole { integral - 1.0 } else { integral },
        Mode::TowardZero => false,
        Mode::AwayFromZero => size > whole,
    };
    if up { away } else { integral }
}
