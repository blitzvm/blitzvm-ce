//! Single-number functions: `abs`, `floor`, `intdiv`, `fmod`, `sqrt`, logarithms, trigonometry, `clamp`.
//!
//! Ported from php-src `ext/standard/math.c` (PHP 8.6).
//! Authors: Jim Winstead, Stig Sæther Bakken, Zeev Suraski, Thies C. Arntzen.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
use blitz_syntax::ast::BinaryOp;
use std::cmp::Ordering;

/// Functions of one float that give a float.
macro_rules! float_functions {
    ($($name:ident: $compute:expr;)*) => {
        $(
            fn $name(_interp: &Interp, args: &mut Args) -> Result<Value> {
                let compute: fn(f64) -> f64 = $compute;
                Ok(Value::Float(compute(args.float(0))))
            }
        )*

        fn register_float_functions(table: &mut Table) {
            $( table.add(stringify!($name), $name); )*
        }
    };
}

float_functions! {
    sin: f64::sin;
    cos: f64::cos;
    tan: f64::tan;
    asin: f64::asin;
    acos: f64::acos;
    atan: f64::atan;
    sinh: f64::sinh;
    cosh: f64::cosh;
    tanh: f64::tanh;
    // `asinh` and `atanh`: the C library's formulas, which Rust's own differ
    // from in the last digits.
    asinh: libm::asinh;
    acosh: f64::acosh;
    atanh: libm::atanh;
    exp: f64::exp;
    expm1: f64::exp_m1;
    log1p: f64::ln_1p;
    log10: f64::log10;
    sqrt: f64::sqrt;
    deg2rad: |degrees| degrees / 180.0 * std::f64::consts::PI;
    rad2deg: |radians| radians / std::f64::consts::PI * 180.0;
}

pub fn register(table: &mut Table) {
    register_float_functions(table);
    table.add("abs", abs);
    table.add("ceil", ceil);
    table.add("floor", floor);
    table.add("intdiv", intdiv);
    table.add("fmod", fmod);
    table.add("fdiv", fdiv);
    table.add("fpow", fpow);
    table.add("pow", pow);
    table.add("atan2", atan2);
    table.add("hypot", hypot);
    table.add("log", log);
    table.add("pi", pi);
    table.add("is_nan", is_nan);
    table.add("is_finite", is_finite);
    table.add("is_infinite", is_infinite);
    table.add("clamp", clamp);
}

/// The one int without a positive counterpart becomes a float.
fn abs(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(match args.get(0) {
        Value::Int(i) => i.checked_abs().map_or_else(|| Value::Float(-(i as f64)), Value::Int),
        _ => Value::Float(args.float(0).abs()),
    })
}

fn ceil(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Float(args.float(0).ceil()))
}

fn floor(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Float(args.float(0).floor()))
}

fn intdiv(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (dividend, divisor) = (args.int(0), args.int(1));
    if divisor == 0 {
        return Err(interp.throw_new("DivisionByZeroError", "Division by zero"));
    }
    match dividend.checked_div(divisor) {
        Some(quotient) => Ok(Value::Int(quotient)),
        None => Err(interp.throw_new("ArithmeticError", "Division of PHP_INT_MIN by -1 is not an integer")),
    }
}

fn fmod(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Float(args.float(0) % args.float(1)))
}

/// Division by the rules of IEEE 754: by zero gives INF or NAN.
fn fdiv(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Float(args.float(0) / args.float(1)))
}

fn fpow(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Float(args.float(0).powf(args.float(1))))
}

/// The same as the `**` operator.
fn pow(interp: &Interp, args: &mut Args) -> Result<Value> {
    interp.arithmetic(BinaryOp::Power, args.get(0), args.get(1))
}

fn atan2(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Float(args.float(0).atan2(args.float(1))))
}

fn hypot(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Float(args.float(0).hypot(args.float(1))))
}

fn log(interp: &Interp, args: &mut Args) -> Result<Value> {
    let number = args.float(0);
    if args.len() == 1 {
        return Ok(Value::Float(number.ln()));
    }
    let base = args.float(1);
    Ok(Value::Float(if base == 2.0 {
        number.log2()
    } else if base == 10.0 {
        number.log10()
    } else if base == 1.0 {
        f64::NAN
    } else if base <= 0.0 {
        return Err(interp.value_error("log(): Argument #2 ($base) must be greater than 0"));
    } else {
        number.ln() / base.ln()
    }))
}

fn pi(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Float(std::f64::consts::PI))
}

fn is_nan(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(args.float(0).is_nan()))
}

fn is_finite(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(args.float(0).is_finite()))
}

fn is_infinite(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(args.float(0).is_infinite()))
}

fn clamp(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (value, min, max) = (args.get(0), args.get(1), args.get(2));
    for (number, name, bound) in [(2, "min", &min), (3, "max", &max)] {
        if matches!(bound, Value::Float(f) if f.is_nan()) {
            return Err(interp.value_error(format!("clamp(): Argument #{number} (${name}) must not be NAN")));
        }
    }
    let less = |a: &Value, b: &Value| -> Result<bool> { Ok(interp.compare(a, b)? == Some(Ordering::Less)) };
    if less(&max, &min)? {
        return Err(interp.value_error("clamp(): Argument #2 ($min) must be smaller than or equal to argument #3 ($max)"));
    }
    Ok(if less(&max, &value)? {
        max
    } else if less(&value, &min)? {
        min
    } else {
        value
    })
}
