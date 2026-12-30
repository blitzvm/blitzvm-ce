//! `range()`: integers, floats or single bytes.
//!
//! Ported from php-src `ext/standard/array.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::slice::MAX_ARRAY_SIZE;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::numeric::{self, Number};
use blitz_runtime::{Array, Value};

pub fn register(table: &mut Table) {
    table.add("range", range);
}

/// What a boundary can be read as.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Kind {
    Int,
    Float,
    /// A single byte that is not a digit.
    Byte,
    /// A single digit: a number or a byte, as the other boundary says.
    Digit,
}

#[derive(Clone, Copy)]
struct Bound {
    kind: Kind,
    int: i64,
    float: f64,
    byte: u8,
}

fn bound(interp: &Interp, value: &Value, number: usize, name: &str) -> Result<Bound> {
    let mut bound = Bound { kind: Kind::Int, int: 0, float: 0.0, byte: 0 };
    match value {
        Value::Float(f) => return float_bound(interp, *f, number, name),
        Value::String(s) if s.is_empty() => {
            interp.warning(format!("range(): Argument #{number} (${name}) must not be empty, casted to 0"))?;
        }
        Value::String(s) => {
            bound.byte = s[0];
            match numeric::parse(s) {
                Some(Number::Float(f)) => return float_bound(interp, f, number, name),
                Some(Number::Int(i)) => {
                    bound.int = i;
                    bound.float = i as f64;
                    if s.len() == 1 {
                        bound.kind = Kind::Digit;
                    }
                }
                None => {
                    if s.len() != 1 {
                        interp.warning(format!(
                            "range(): Argument #{number} (${name}) must be a single byte, subsequent bytes are ignored"
                        ))?;
                    }
                    bound.kind = Kind::Byte;
                }
            }
        }
        other => {
            bound.int = blitz_runtime::convert::to_int(other);
            bound.float = bound.int as f64;
        }
    }
    Ok(bound)
}

fn float_bound(interp: &Interp, f: f64, number: usize, name: &str) -> Result<Bound> {
    check_finite(interp, f, number, name)?;
    Ok(Bound { kind: Kind::Float, int: f as i64, float: f, byte: 0 })
}

fn check_finite(interp: &Interp, f: f64, number: usize, name: &str) -> Result<()> {
    let what = if f.is_infinite() {
        "INF"
    } else if f.is_nan() {
        "NAN"
    } else {
        return Ok(());
    };
    Err(interp.value_error(format!("range(): Argument #{number} (${name}) must be a finite number, {what} provided")))
}

/// The step without its sign.
struct Step {
    negative: bool,
    int: i64,
    float: f64,
    /// A float with a fraction makes the range one of floats.
    fractional: bool,
}

fn step(interp: &Interp, value: Value) -> Result<Step> {
    let mut step = Step { negative: false, int: 1, float: 1.0, fractional: false };
    match value {
        Value::Float(f) => {
            check_finite(interp, f, 3, "step")?;
            step.negative = f < 0.0;
            step.float = f.abs();
            step.int = step.float as i64;
            step.fractional = step.int as f64 != step.float;
        }
        Value::Null => {}
        other => {
            let i = blitz_runtime::convert::to_int(&other);
            if i == i64::MIN {
                return Err(interp.value_error(format!("range(): Argument #3 ($step) must be greater than {i}")));
            }
            step.negative = i < 0;
            step.int = i.abs();
            step.float = step.int as f64;
        }
    }
    if step.float == 0.0 {
        return Err(interp.value_error("range(): Argument #3 ($step) cannot be 0"));
    }
    Ok(step)
}

const EXCEEDS_STEP: &str =
    "range(): Argument #3 ($step) must be less than the range spanned by argument #1 ($start) and argument #2 ($end)";
const NEGATIVE_STEP: &str = "range(): Argument #3 ($step) must be greater than 0 for increasing ranges";

fn range(interp: &Interp, args: &mut Args) -> Result<Value> {
    let step = step(interp, args.get(2))?;
    let mut start = bound(interp, &args.get(0), 1, "start")?;
    let mut end = bound(interp, &args.get(1), 2, "end")?;

    if start.kind >= Kind::Byte || end.kind >= Kind::Byte {
        // Is this a range of bytes? Only if both sides can be read as bytes.
        let mut bytes = true;
        if start.kind < Kind::Byte {
            if end.kind != Kind::Digit {
                interp.warning(
                    "range(): Argument #1 ($start) must be a single byte string if argument #2 ($end) is a single byte string, argument #2 ($end) converted to 0",
                )?;
            }
            end.kind = Kind::Int;
            bytes = false;
        } else if end.kind < Kind::Byte {
            if start.kind != Kind::Digit {
                interp.warning(
                    "range(): Argument #2 ($end) must be a single byte string if argument #1 ($start) is a single byte string, argument #1 ($start) converted to 0",
                )?;
            }
            start.kind = Kind::Int;
            bytes = false;
        }
        if bytes {
            if !step.fractional {
                return byte_range(interp, start.byte, end.byte, &step);
            }
            if start.kind == Kind::Byte || end.kind == Kind::Byte {
                interp.warning(
                    "range(): Argument #3 ($step) must be of type int when generating an array of characters, inputs converted to 0",
                )?;
            }
            start.kind = Kind::Int;
            end.kind = Kind::Int;
        }
    }

    if start.kind == Kind::Float || end.kind == Kind::Float || step.fractional {
        float_range(interp, start.float, end.float, &step)
    } else {
        int_range(interp, start.int, end.int, &step)
    }
}

fn byte_range(interp: &Interp, low: u8, high: u8, step: &Step) -> Result<Value> {
    let (from, to) = (i64::from(low), i64::from(high));
    int_values(interp, from, to, step, |byte| Value::str(vec![byte as u8]))
}

fn int_range(interp: &Interp, start: i64, end: i64, step: &Step) -> Result<Value> {
    int_values(interp, start, end, step, Value::Int)
}

fn int_values(interp: &Interp, start: i64, end: i64, step: &Step, make: fn(i64) -> Value) -> Result<Value> {
    if start == end {
        return Ok(Value::array(Array::from_values([make(start)])));
    }
    if end > start && step.negative {
        return Err(interp.value_error(NEGATIVE_STEP));
    }
    let span = start.abs_diff(end);
    let unit = step.int as u64;
    if span < unit {
        return Err(interp.value_error(EXCEEDS_STEP));
    }
    let count = span / unit;
    let maximum = MAX_ARRAY_SIZE as u64;
    if count >= maximum - 1 {
        return Err(interp.value_error(format!(
            "The supplied range exceeds the maximum array size by {} elements: start={}, end={}, step={}. Calculated size: {count}. Maximum size: {maximum}.",
            count - (maximum - 1),
            start.min(end),
            start.max(end),
            step.int,
        )));
    }
    interp.check_allocation(count.saturating_mul(16) as usize)?;
    let mut out = Array::new();
    for i in 0..=count {
        let distance = (i * unit) as i64;
        let value = if end > start { start.wrapping_add(distance) } else { start.wrapping_sub(distance) };
        out.push(make(value));
    }
    Ok(Value::array(out))
}

fn float_range(interp: &Interp, start: f64, end: f64, step: &Step) -> Result<Value> {
    if start == end {
        return Ok(Value::array(Array::from_values([Value::Float(start)])));
    }
    let rising = end > start;
    if rising && step.negative {
        return Err(interp.value_error(NEGATIVE_STEP));
    }
    let span = (end - start).abs();
    if span < step.float {
        return Err(interp.value_error(EXCEEDS_STEP));
    }
    let size = span / step.float + 1.0;
    let maximum = MAX_ARRAY_SIZE as f64;
    if size >= maximum {
        return Err(interp.value_error(format!(
            "The supplied range exceeds the maximum array size by {:.1} elements: start={:.1}, end={:.1}, step={:.1}. Max size: {maximum:.0}",
            size - maximum,
            start.min(end),
            start.max(end),
            step.float,
        )));
    }
    interp.check_allocation((size as usize).saturating_mul(16))?;
    let mut out = Array::new();
    for i in 0..size.round() as u64 {
        let distance = i as f64 * step.float;
        let element = if rising { start + distance } else { start - distance };
        if (rising && element > end) || (!rising && element < end) {
            break;
        }
        out.push(Value::Float(element));
    }
    Ok(Value::array(out))
}
