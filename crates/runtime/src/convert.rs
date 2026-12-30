//! Conversions that cannot fail and report nothing. Conversions that warn,
//! throw or call `__toString` belong to the interpreter.

use crate::object::Scalar;
use crate::numeric::{self, Number};
use crate::value::Value;

pub fn to_bool(value: &Value) -> bool {
    match value {
        Value::Uninit | Value::Null => false,
        Value::Bool(b) => *b,
        Value::Int(i) => *i != 0,
        Value::Float(f) => *f != 0.0,
        Value::String(s) => !(s.is_empty() || ***s == *b"0"),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => o.as_scalar(Scalar::Bool).is_none_or(|v| matches!(v, Value::Bool(true))),
        Value::Resource(_) => true,
    }
}

/// PHP's float to int: NaN and infinity give 0, other values out of range
/// wrap around.
pub fn float_to_int(f: f64) -> i64 {
    if !f.is_finite() {
        return 0;
    }
    if f >= -9.223_372_036_854_775_8e18 && f < 9.223_372_036_854_775_8e18 {
        return f as i64;
    }
    let two_to_64 = 18_446_744_073_709_551_616.0;
    let mut rest = f % two_to_64;
    if rest < 0.0 {
        rest += two_to_64;
    }
    rest as u64 as i64
}

/// The number a string starts with, or 0.
pub fn str_to_number(s: &[u8]) -> Number {
    numeric::number_prefix(s).map_or(Number::Int(0), |(n, _)| n)
}

pub fn to_int(value: &Value) -> i64 {
    match value {
        Value::Uninit | Value::Null => 0,
        Value::Bool(b) => i64::from(*b),
        Value::Int(i) => *i,
        Value::Float(f) => float_to_int(*f),
        Value::String(s) => match str_to_number(s) {
            Number::Int(i) => i,
            // Unlike a float, a numeric string too large saturates.
            Number::Float(f) if f.is_finite() => f as i64,
            Number::Float(_) => 0,
        },
        Value::Array(a) => i64::from(!a.is_empty()),
        Value::Object(o) => {
            let own = o.as_scalar(Scalar::Int).or_else(|| o.as_scalar(Scalar::Text));
            own.map_or(1, |value| to_int(&value))
        }
        Value::Resource(r) => r.id,
    }
}

pub fn to_float(value: &Value) -> f64 {
    match value {
        Value::Float(f) => *f,
        Value::String(s) => match numeric::number_prefix(s) {
            // "-0" is a negative zero as a float.
            Some((Number::Int(0), _)) if s.trim_ascii_start().starts_with(b"-") => -0.0,
            Some((number, _)) => number.to_f64(),
            None => 0.0,
        },
        Value::Object(o) => o.as_scalar(Scalar::Text).map_or(1.0, |text| to_float(&text)),
        other => to_int(other) as f64,
    }
}
