//! The `bc*` functions, which take and return numbers as strings.
//!
//! Follows `ext/bcmath/bcmath.c` of php-src 8.6, The PHP Group and Contributors;
//! BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::decimal::Decimal;
use super::operations::{self, PowerModulo, Rounding};
use super::{default_scale, division_by_zero, memory_for, parse_scale, round_arguments, write_number};
use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

pub fn register(table: &mut Table) {
    table.add("bcadd", |i, a| two(i, a, |x, y, _| operations::add(x, y)));
    table.add("bcsub", |i, a| two(i, a, |x, y, _| operations::subtract(x, y)));
    table.add("bcmul", |i, a| two(i, a, |x, y, _| operations::multiply(x, y)));
    table.add("bcdiv", bcdiv);
    table.add("bcmod", bcmod);
    table.add("bcdivmod", bcdivmod);
    table.add("bcpowmod", bcpowmod);
    table.add("bcpow", bcpow);
    table.add("bcsqrt", bcsqrt);
    table.add("bccomp", bccomp);
    table.add("bcfloor", |i, a| floor_or_ceil(i, a, true));
    table.add("bcceil", |i, a| floor_or_ceil(i, a, false));
    table.add("bcround", bcround);
    table.add("bcscale", bcscale);
}

/// The `?int $scale` argument at `index`, `bcmath.scale` if it is left out.
fn scale_argument(interp: &Interp, args: &Args, index: usize) -> Result<usize> {
    Ok(parse_scale(interp, args, index)?.unwrap_or_else(|| default_scale(interp)))
}

/// The number written in the string argument at `index`.
fn number(interp: &Interp, args: &Args, index: usize) -> Result<Decimal> {
    match Decimal::parse(&args.str(index)) {
        Some((number, _)) => Ok(number),
        None => Err(interp.argument_value_error(args, index, "is not well-formed")),
    }
}

fn two_numbers(interp: &Interp, args: &Args) -> Result<(Decimal, Decimal)> {
    Ok((number(interp, args, 0)?, number(interp, args, 1)?))
}

/// An operation on two numbers whose result is cut off at the scale.
fn two(interp: &Interp, args: &mut Args, operation: fn(&Decimal, &Decimal, usize) -> Decimal) -> Result<Value> {
    let scale = scale_argument(interp, args, 2)?;
    let (x, y) = two_numbers(interp, args)?;
    write_number(interp, &operation(&x, &y, scale), scale)
}

/// Two numbers and the scale, the second number not being zero.
fn with_divisor(interp: &Interp, args: &Args, message: &str) -> Result<(Decimal, Decimal, usize)> {
    let scale = scale_argument(interp, args, 2)?;
    let (x, y) = two_numbers(interp, args)?;
    if y.is_zero() {
        return Err(division_by_zero(interp, message));
    }
    Ok((x, y, scale))
}

fn bcdiv(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (x, y, scale) = with_divisor(interp, args, "Division by zero")?;
    memory_for(interp, scale as u64)?;
    write_number(interp, &operations::divide(&x, &y, scale), scale)
}

fn bcmod(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (x, y, scale) = with_divisor(interp, args, "Modulo by zero")?;
    let (_, remainder) = operations::divide_with_remainder(&x, &y);
    write_number(interp, &remainder, scale)
}

fn bcdivmod(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (x, y, scale) = with_divisor(interp, args, "Division by zero")?;
    let (quotient, remainder) = operations::divide_with_remainder(&x, &y);
    let mut pair = Array::new();
    pair.push(write_number(interp, &quotient, 0)?);
    pair.push(write_number(interp, &remainder, scale)?);
    Ok(Value::array(pair))
}

fn bcpowmod(interp: &Interp, args: &mut Args) -> Result<Value> {
    let scale = scale_argument(interp, args, 3)?;
    let (base, exponent) = two_numbers(interp, args)?;
    let modulus = number(interp, args, 2)?;
    let result = operations::power_modulo(&base, &exponent, &modulus).map_err(|why| -> Unwind {
        let (index, text) = match why {
            PowerModulo::BaseFraction => (0, "cannot have a fractional part"),
            PowerModulo::ExponentFraction => (1, "cannot have a fractional part"),
            PowerModulo::ExponentNegative => (1, "must be greater than or equal to 0"),
            PowerModulo::ModulusFraction => (2, "cannot have a fractional part"),
            PowerModulo::ModulusZero => return division_by_zero(interp, "Modulo by zero"),
        };
        interp.argument_value_error(args, index, text)
    })?;
    write_number(interp, &result, scale)
}

fn bcpow(interp: &Interp, args: &mut Args) -> Result<Value> {
    let scale = scale_argument(interp, args, 2)?;
    let (base, exponent) = two_numbers(interp, args)?;
    if exponent.scale != 0 {
        return Err(interp.argument_value_error(args, 1, "cannot have a fractional part"));
    }
    let Some(exponent) = super::exponent_of(&exponent) else {
        return Err(interp.argument_value_error(args, 1, "is too large"));
    };
    let result = super::checked_power(interp, &base, exponent, scale)?;
    write_number(interp, &result, scale)
}

fn bcsqrt(interp: &Interp, args: &mut Args) -> Result<Value> {
    let scale = scale_argument(interp, args, 1)?;
    let x = number(interp, args, 0)?;
    if x.is_negative() {
        return Err(interp.argument_value_error(args, 0, "must be greater than or equal to 0"));
    }
    memory_for(interp, scale as u64)?;
    write_number(interp, &operations::square_root(&x, scale), scale)
}

/// Compares the two numbers as cut off at the scale.
fn bccomp(interp: &Interp, args: &mut Args) -> Result<Value> {
    let scale = scale_argument(interp, args, 2)?;
    let (x, y) = two_numbers(interp, args)?;
    Ok(Value::Int(x.truncated(scale).compare(&y.truncated(scale)) as i64))
}

fn floor_or_ceil(interp: &Interp, args: &mut Args, floor: bool) -> Result<Value> {
    let x = number(interp, args, 0)?;
    write_number(interp, &operations::floor_or_ceil(&x, floor), 0)
}

fn bcround(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (precision, mode): (i64, Rounding) = round_arguments(interp, args, 1)?;
    let x = number(interp, args, 0)?;
    memory_for(interp, operations::rounded_length(&x, precision, mode))?;
    let scale = usize::try_from(precision).unwrap_or(0);
    write_number(interp, &operations::round(&x, precision, mode), scale)
}

/// Returns the default scale, and sets it if one is given.
fn bcscale(interp: &Interp, args: &mut Args) -> Result<Value> {
    let old = default_scale(interp);
    if let Some(scale) = parse_scale(interp, args, 0)? {
        interp.ini.set("bcmath.scale", scale.to_string().into_bytes());
    }
    Ok(Value::Int(old as i64))
}
