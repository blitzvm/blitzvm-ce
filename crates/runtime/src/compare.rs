//! PHP 8's `==`, `===` and `<=>`.
//!
//! An object compared with a string must be converted with `__toString`
//! first; that needs the interpreter, so it happens before these functions.
//!
//! Follows `Zend/zend_operators.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::array::Array;
use crate::convert::{to_bool, to_float};
use crate::object::Object;
use crate::numeric::{self, Number};
use crate::value::Value;
use std::cmp::Ordering;

/// Returned when two structures contain themselves.
pub struct TooDeep;

/// Deeper structures would use up the native stack.
const MAX_DEPTH: usize = 4096;

/// What a comparison asks of an object that meets a string: its
/// `__toString`, if it has one.
pub type Cast<'a> = dyn FnMut(&Object) -> Option<Value> + 'a;

/// The left arrays a comparison is inside of. As PHP, one that is entered a
/// second time is taken to contain itself.
#[derive(Default)]
struct Inside<'a, 'b> {
    arrays: Vec<*const Array>,
    cast: Option<&'a mut Cast<'b>>,
}

impl Inside<'_, '_> {
    fn enter(&mut self, array: *const Array) -> Result<(), TooDeep> {
        if self.arrays.len() >= MAX_DEPTH || self.arrays.contains(&array) {
            return Err(TooDeep);
        }
        self.arrays.push(array);
        Ok(())
    }

    fn leave(&mut self) {
        self.arrays.pop();
    }
}

pub fn identical(a: &Value, b: &Value) -> Result<bool, TooDeep> {
    identical_in(a, b, &mut Inside::default())
}

fn identical_in(a: &Value, b: &Value, inside: &mut Inside) -> Result<bool, TooDeep> {
    Ok(match (a, b) {
        (Value::Null | Value::Uninit, Value::Null | Value::Uninit) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Int(a), Value::Int(b)) => a == b,
        (Value::Float(a), Value::Float(b)) => a == b,
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Object(a), Value::Object(b)) => a.ptr_eq(b),
        (Value::Resource(a), Value::Resource(b)) => a.id == b.id,
        (Value::Array(a), Value::Array(b)) => {
            if std::rc::Rc::ptr_eq(a, b) {
                return Ok(true);
            }
            inside.enter(std::ptr::from_ref(a))?;
            let mut same = a.len() == b.len();
            // Same keys in the same order, with identical values.
            for ((ka, va), (kb, vb)) in a.iter().zip(b.iter()) {
                if !same {
                    break;
                }
                same = ka == kb && identical_in(&va.get(), &vb.get(), inside)?;
            }
            inside.leave();
            same
        }
        _ => false,
    })
}

pub fn loose_equals(a: &Value, b: &Value) -> Result<bool, TooDeep> {
    Ok(compare(a, b)? == Some(Ordering::Equal))
}

/// `a <=> b`. `None` means "uncomparable": not equal, and neither smaller nor
/// greater (NaN, or arrays with different keys).
pub fn compare(a: &Value, b: &Value) -> Result<Option<Ordering>, TooDeep> {
    compare_in(a, b, &mut Inside::default())
}

/// `compare`, with objects inside `a` and `b` made strings by `cast` where
/// they meet one.
pub fn compare_casting(a: &Value, b: &Value, cast: &mut Cast) -> Result<Option<Ordering>, TooDeep> {
    compare_in(a, b, &mut Inside { arrays: Vec::new(), cast: Some(cast) })
}

fn numbers(a: Number, b: Number) -> Option<Ordering> {
    match (a, b) {
        (Number::Int(a), Number::Int(b)) => Some(a.cmp(&b)),
        _ => a.to_f64().partial_cmp(&b.to_f64()),
    }
}

/// Two strings compare as numbers when both are numeric, else byte by byte.
pub fn compare_strings(a: &[u8], b: &[u8]) -> Option<Ordering> {
    let (Some(x), Some(y)) = (numeric::parse(a), numeric::parse(b)) else {
        return Some(a.cmp(b));
    };
    // Where doubles cannot tell large numbers apart, the bytes decide, and
    // an integer too large for an int is beyond every int (zendi_smart_strcmp).
    match (x, overflow(a, x), y, overflow(b, y)) {
        (Number::Float(x), Some(i), Number::Float(y), Some(j)) if i == j && x == y => Some(a.cmp(b)),
        (Number::Int(_), _, _, Some(side)) => Some(side.reverse()),
        (_, Some(side), Number::Int(_), _) => Some(side),
        (Number::Float(x), _, Number::Float(y), _) if x == y && x.is_infinite() => Some(a.cmp(b)),
        _ => numbers(x, y),
    }
}

/// The side on which an integer written in `text` is out of the range of int.
fn overflow(text: &[u8], number: Number) -> Option<Ordering> {
    let Number::Float(value) = number else {
        return None;
    };
    let digits = text.trim_ascii();
    let digits = digits.strip_prefix(b"-").or_else(|| digits.strip_prefix(b"+")).unwrap_or(digits);
    let side = if value < 0.0 { Ordering::Less } else { Ordering::Greater };
    digits.iter().all(u8::is_ascii_digit).then_some(side)
}

/// A number against a string: numerically if the string is numeric, else the
/// number is written out and the two strings are compared.
fn number_and_string(number: &Value, string: &[u8]) -> Option<Ordering> {
    let left = match number {
        Value::Float(f) => Number::Float(*f),
        other => Number::Int(crate::convert::to_int(other)),
    };
    match numeric::parse(string) {
        Some(right) => numbers(left, right),
        None => {
            let text = match left {
                Number::Int(i) => i.to_string(),
                Number::Float(f) => crate::float::format(f, 14, false),
            };
            Some(text.as_bytes().cmp(string))
        }
    }
}

fn compare_in(a: &Value, b: &Value, inside: &mut Inside) -> Result<Option<Ordering>, TooDeep> {
    use Value::*;
    Ok(match (a, b) {
        (Int(a), Int(b)) => Some(a.cmp(b)),
        (String(a), String(b)) => compare_strings(a, b),
        (Null | Uninit, Null | Uninit) => Some(Ordering::Equal),
        (Null | Uninit, String(s)) => Some([].as_slice().cmp(s.as_slice())),
        (String(s), Null | Uninit) => Some(s.as_slice().cmp(&[])),
        (Bool(_) | Null | Uninit, _) | (_, Bool(_) | Null | Uninit) => Some(to_bool(a).cmp(&to_bool(b))),
        // NaN is not comparable with any string.
        (Float(f), String(_)) | (String(_), Float(f)) if f.is_nan() => None,
        (Int(_) | Float(_), String(s)) => number_and_string(a, s),
        (String(s), Int(_) | Float(_)) => number_and_string(b, s).map(Ordering::reverse),
        (Array(a), Array(b)) => compare_arrays(a, b, inside)?,
        (Object(a), Object(b)) => {
            if a.ptr_eq(b) {
                Some(Ordering::Equal)
            } else if let Some(order) = a.order().and_then(|compare| compare(a, b)) {
                order
            } else if a.class_id() != b.class_id() {
                None
            } else {
                // A `__toString` met on the way may change either object, so
                // copies are walked.
                let (first, second) = (a.props.borrow().clone(), b.props.borrow().clone());
                inside.enter(a.props.as_ptr())?;
                let order = compare_elements(&first, &second, inside);
                inside.leave();
                order?
            }
        }
        // An object is greater than any array.
        (Object(_), Array(_)) => Some(Ordering::Greater),
        (Array(_), Object(_)) => Some(Ordering::Less),
        (Array(_), _) => Some(Ordering::Greater),
        (_, Array(_)) => Some(Ordering::Less),
        (Object(o), String(_)) | (String(_), Object(o)) if inside.cast.is_some() => {
            let made = inside.cast.as_mut().and_then(|cast| cast(o));
            match (made, a) {
                (Some(made), Object(_)) => compare_in(&made, b, inside)?,
                (Some(made), _) => compare_in(a, &made, inside)?,
                (None, Object(_)) => Some(Ordering::Greater),
                (None, _) => Some(Ordering::Less),
            }
        }
        (Object(_), Int(_) | Float(_)) | (Int(_) | Float(_), Object(_)) => {
            to_float(a).partial_cmp(&to_float(b))
        }
        (Object(_), _) => Some(Ordering::Greater),
        (_, Object(_)) => Some(Ordering::Less),
        _ => to_float(a).partial_cmp(&to_float(b)),
    })
}

/// The shorter array is smaller. Arrays of equal length are compared element
/// by element, in the order of the left one; a key missing on the right makes
/// them uncomparable.
fn compare_arrays(a: &Array, b: &Array, inside: &mut Inside) -> Result<Option<Ordering>, TooDeep> {
    inside.enter(std::ptr::from_ref(a))?;
    let order = compare_elements(a, b, inside);
    inside.leave();
    order
}

fn compare_elements(a: &Array, b: &Array, inside: &mut Inside) -> Result<Option<Ordering>, TooDeep> {
    // A property without a value counts as none, as one unset does.
    let count = |array: &Array| array.iter().filter(|(_, slot)| !matches!(slot.get(), Value::Uninit)).count();
    let (a_count, b_count) = (count(a), count(b));
    if a_count != b_count {
        return Ok(Some(a_count.cmp(&b_count)));
    }
    for (key, left) in a.iter() {
        if matches!(left.get(), Value::Uninit) {
            continue;
        }
        let Some(right) = b.get(key) else {
            return Ok(None);
        };
        let order = compare_in(&left.get(), &right, inside)?;
        if order != Some(Ordering::Equal) {
            return Ok(order);
        }
    }
    Ok(Some(Ordering::Equal))
}
