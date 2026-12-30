//! The bcmath extension: arithmetic on decimal numbers of any length, as
//! functions on strings and as the class `BcMath\Number`.
//!
//! Argument rules, result scales and messages follow php-src
//! `ext/bcmath/bcmath.c` (BSD-3-Clause, see THIRD_PARTY_NOTICES.md); the
//! arithmetic itself is on `num-bigint`.

mod decimal;
mod functions;
mod number;
mod operations;

pub use number::{clone_state, compare, operate};

use crate::builtin::Args;
use crate::control::{Result, Unwind};
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::{Key, Value};
use decimal::Decimal;
use operations::Rounding;

pub const EXTENSION: Extension = Extension {
    name: "bcmath",
    listed: true,
    functions: functions::register,
    methods: number::methods,
    prelude: include_str!("bcmath.php"),
    constants: "",
    ini: &[("bcmath.scale", "0")],
    owns: |name| name.starts_with("bc"),
    start: |_| Ok(()),
    alter: |_, name, value| {
        Ok(name != "bcmath.scale" || (0..=i64::from(i32::MAX)).contains(&crate::quantity::parse_quantity(value)))
    },
};

// What the functions and the class share.

/// `bcmath.scale`, 0 if it is set to something out of range.
fn default_scale(interp: &Interp) -> usize {
    let setting = interp.ini.get("bcmath.scale").unwrap_or_default();
    let scale = i32::try_from(crate::quantity::parse_quantity(&setting)).unwrap_or(0);
    usize::try_from(scale).unwrap_or(0)
}

/// The `?int $scale` argument at `index`, if one is given.
fn parse_scale(interp: &Interp, args: &Args, index: usize) -> Result<Option<usize>> {
    if args.non_null(index).is_none() {
        return Ok(None);
    }
    match i32::try_from(args.int(index)).ok().and_then(|scale| usize::try_from(scale).ok()) {
        Some(scale) => Ok(Some(scale)),
        None => Err(interp.argument_value_error(args, index, &format!("must be between 0 and {}", i32::MAX))),
    }
}

/// The `int $precision` at `index` and the `RoundingMode $mode` after it.
fn round_arguments(interp: &Interp, args: &Args, index: usize) -> Result<(i64, Rounding)> {
    let precision = args.int(index);
    if precision > i64::from(i32::MAX) {
        let text = format!("must be between {} and {}", i64::MIN, i32::MAX);
        return Err(interp.argument_value_error(args, index, &text));
    }
    let name = match args.object(index + 1) {
        Some(case) => case.props.borrow().get(&Key::from("name")),
        None => return Ok((precision, Rounding::HalfAwayFromZero)),
    };
    let mode = match name {
        Some(Value::String(name)) => match name.as_slice() {
            b"HalfAwayFromZero" => Some(Rounding::HalfAwayFromZero),
            b"HalfTowardsZero" => Some(Rounding::HalfTowardsZero),
            b"HalfEven" => Some(Rounding::HalfEven),
            b"HalfOdd" => Some(Rounding::HalfOdd),
            b"TowardsZero" => Some(Rounding::TowardsZero),
            b"AwayFromZero" => Some(Rounding::AwayFromZero),
            b"NegativeInfinity" => Some(Rounding::NegativeInfinity),
            b"PositiveInfinity" => Some(Rounding::PositiveInfinity),
            _ => None,
        },
        _ => None,
    };
    match mode {
        Some(mode) => Ok((precision, mode)),
        None => Err(interp.argument_value_error(args, index + 1, "is an unsupported rounding mode")),
    }
}

/// Ends the script if a number of `digits` digits cannot be held.
fn memory_for(interp: &Interp, digits: u64) -> Result<()> {
    interp.check_buffer(usize::try_from(digits).unwrap_or(usize::MAX))
}

/// A number as a string with `scale` digits after the point.
fn write_number(interp: &Interp, number: &Decimal, scale: usize) -> Result<Value> {
    memory_for(interp, scale as u64)?;
    Ok(Value::str(number.to_text(scale)))
}

fn division_by_zero(interp: &Interp, message: &str) -> Unwind {
    interp.throw_new("DivisionByZeroError", message)
}

/// A whole number as an exponent, `None` if it is out of range.
fn exponent_of(number: &Decimal) -> Option<i64> {
    i64::try_from(&number.digits).ok().filter(|&exponent| exponent != i64::MIN)
}

/// `base` to the power `exponent` cut off at `scale`, if it fits in memory.
fn checked_power(interp: &Interp, base: &Decimal, exponent: i64, scale: usize) -> Result<Decimal> {
    if base.is_zero() && exponent < 0 {
        return Err(division_by_zero(interp, "Negative power of zero"));
    }
    interp.check_buffer(usize::try_from(operations::power_size(base, exponent.unsigned_abs())).unwrap_or(usize::MAX))?;
    if exponent < 0 {
        memory_for(interp, scale as u64)?;
    }
    Ok(operations::power(base, exponent, scale))
}
