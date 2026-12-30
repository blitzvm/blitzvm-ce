//! `min()` and `max()`.
//!
//! Ported from php-src `ext/standard/array.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::Value;
use std::cmp::Ordering;

pub fn register(table: &mut Table) {
    table.add("min", min);
    table.add("max", max);
}

/// The first of the extreme values: of one array's elements, or of the
/// arguments.
fn extreme(interp: &Interp, args: &mut Args, wanted: Ordering) -> Result<Value> {
    let name = &args.function.name;
    let candidates = if args.len() == 1 {
        let Value::Array(array) = args.get(0) else {
            return Err(interp.type_error(format!(
                "{name}(): Argument #1 ($value) must be of type array, {} given",
                args.get(0).type_name()
            )));
        };
        if array.is_empty() {
            return Err(interp.value_error(format!("{name}(): Argument #1 ($value) must contain at least one element")));
        }
        array.values().collect()
    } else {
        args.values.clone()
    };
    let greatest = wanted == Ordering::Greater;
    // What `zend_compare` gives for values without an order is 1.
    let compare = |a: &Value, b: &Value| Ok::<_, Unwind>(interp.compare(a, b)?.unwrap_or(Ordering::Greater));
    if args.len() == 1 {
        let mut candidates = candidates.into_iter();
        let mut best = candidates.next().unwrap_or_default();
        for candidate in candidates {
            if compare(&best, &candidate)? == wanted.reverse() {
                best = candidate;
            }
        }
        return Ok(best);
    }
    // PHP's code for exactly two arguments picks the second one unless the
    // first is smaller (min) or not smaller (max).
    if let [first, second] = candidates.as_slice() {
        let take_first = match floats(first, second) {
            Some((a, b)) if greatest => a >= b,
            Some((a, b)) => a < b,
            None if greatest => compare(first, second)? != Ordering::Less,
            None => compare(first, second)? == Ordering::Less,
        };
        return Ok(if take_first { first.clone() } else { second.clone() });
    }
    // Numbers are compared as such until something else turns up.
    let mut numbers = true;
    let mut candidates = candidates.into_iter();
    let mut best = candidates.next().unwrap_or_default();
    for candidate in candidates {
        let replaces = match floats(&best, &candidate).filter(|_| numbers) {
            Some((a, b)) if greatest => a < b,
            Some((a, b)) => a > b,
            None => {
                numbers = false;
                compare(&candidate, &best)? == wanted
            }
        };
        if replaces {
            best = candidate;
        }
    }
    Ok(best)
}

/// Both as floats, where PHP compares them so: numbers, an int only if the
/// float holds it exactly. Two ints are exact either way.
fn floats(a: &Value, b: &Value) -> Option<(f64, f64)> {
    let exact = |i: i64| (i as f64 as i128 == i128::from(i)).then_some(i as f64);
    match (a, b) {
        (Value::Float(a), Value::Float(b)) => Some((*a, *b)),
        (Value::Int(a), Value::Float(b)) => Some((exact(*a)?, *b)),
        (Value::Float(a), Value::Int(b)) => Some((*a, exact(*b)?)),
        _ => None,
    }
}

fn min(interp: &Interp, args: &mut Args) -> Result<Value> {
    extreme(interp, args, Ordering::Less)
}

fn max(interp: &Interp, args: &mut Args) -> Result<Value> {
    extreme(interp, args, Ordering::Greater)
}
