//! The `array_diff*` and `array_intersect*` families.
//!
//! Ported from php-src `ext/standard/array.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.
//!
//! All of them keep the elements of the first array that are in none (diff) or
//! in all (intersect) of the others. They differ in what makes two elements
//! "the same": the key, the value, both, and who compares them.

use super::call;
use super::sort::UserCompare;
use super::sorted_setops::Comparison;
use crate::builtin::{callback_reason, Args, Table};
use crate::call::callable::Target;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Key, Str, Value};
use std::collections::HashSet;
use std::rc::Rc;

/// How keys must match.
#[derive(Clone, Copy, PartialEq)]
enum Keys {
    Ignored,
    Equal,
    ByCallback,
}

/// How values must match: not at all, as strings, or as the callback says.
#[derive(Clone, Copy, PartialEq)]
enum Values {
    Ignored,
    AsStrings,
    ByCallback,
}

#[derive(Clone, Copy, PartialEq)]
enum Operation {
    Diff,
    Intersect,
}

macro_rules! set_functions {
    ($($name:ident: $operation:ident, $keys:ident, $values:ident;)*) => {
        $(
            fn $name(interp: &Interp, args: &mut Args) -> Result<Value> {
                set_operation(interp, args, Operation::$operation, Keys::$keys, Values::$values)
            }
        )*

        pub fn register(table: &mut Table) {
            $( table.add(stringify!($name), $name); )*
        }
    };
}

set_functions! {
    array_diff: Diff, Ignored, AsStrings;
    array_udiff: Diff, Ignored, ByCallback;
    array_diff_key: Diff, Equal, Ignored;
    array_diff_ukey: Diff, ByCallback, Ignored;
    array_diff_assoc: Diff, Equal, AsStrings;
    array_diff_uassoc: Diff, ByCallback, AsStrings;
    array_udiff_assoc: Diff, Equal, ByCallback;
    array_udiff_uassoc: Diff, ByCallback, ByCallback;
    array_intersect: Intersect, Ignored, AsStrings;
    array_uintersect: Intersect, Ignored, ByCallback;
    array_intersect_key: Intersect, Equal, Ignored;
    array_intersect_ukey: Intersect, ByCallback, Ignored;
    array_intersect_assoc: Intersect, Equal, AsStrings;
    array_intersect_uassoc: Intersect, ByCallback, AsStrings;
    array_uintersect_assoc: Intersect, Equal, ByCallback;
    array_uintersect_uassoc: Intersect, ByCallback, ByCallback;
}

/// One of the arrays the first one is checked against.
struct Other {
    array: Rc<Array>,
    /// The values as strings, for the comparison without keys.
    texts: HashSet<Str>,
}

struct Matcher {
    keys: Keys,
    values: Values,
    key_callback: Option<Target>,
    value_callback: Option<Target>,
}

fn set_operation(interp: &Interp, args: &mut Args, operation: Operation, keys: Keys, values: Values) -> Result<Value> {
    // The callbacks are the last arguments: values first, then keys.
    let callbacks = usize::from(keys == Keys::ByCallback) + usize::from(values == Values::ByCallback);
    if args.len() < callbacks + 1 {
        return Err(interp.argument_count_error(format!(
            "{}() expects at least {} argument{}, {} given",
            args.function.name,
            callbacks + 1,
            if callbacks == 0 { "" } else { "s" },
            args.len()
        )));
    }
    let arrays = args.len() - callbacks;
    let mut next = arrays;
    let mut take_callback = |wanted: bool| -> Result<Option<Target>> {
        if !wanted {
            return Ok(None);
        }
        let value = args.get(next);
        next += 1;
        match interp.resolve_callable(&value)? {
            Ok(target) => Ok(Some(target)),
            Err(reason) => Err(interp.type_error(format!(
                "{}(): Argument #{next} must be a valid callback, {}",
                args.function.name,
                callback_reason(&value, &reason)
            ))),
        }
    };
    let value_callback = take_callback(values == Values::ByCallback)?;
    let key_callback = take_callback(keys == Keys::ByCallback)?;
    let matcher = Matcher { keys, values, key_callback, value_callback };

    let mut inputs = Vec::with_capacity(arrays);
    for index in 0..arrays {
        match args.get(index) {
            Value::Array(array) => inputs.push(array),
            other => {
                return Err(interp.type_error(format!(
                    "{}(): Argument #{} must be of type array, {} given",
                    args.function.name,
                    index + 1,
                    other.type_name()
                )));
            }
        }
    }
    if operation == Operation::Diff {
        super::slice::check_total(interp, inputs.get(1..).unwrap_or_default())?;
    }
    // With nothing to intersect with, no value is converted to a string.
    if operation == Operation::Intersect
        && keys == Keys::Ignored
        && values == Values::AsStrings
        && inputs.iter().any(|array| array.is_empty())
    {
        let mut result = (*inputs[0]).clone();
        let all: Vec<Key> = result.keys().cloned().collect();
        for key in all {
            result.remove(&key);
        }
        return Ok(Value::array(result));
    }
    // What calls the script goes through sorted lists, except when the keys
    // alone say which elements to compare.
    if keys == Keys::ByCallback || (keys == Keys::Ignored && values == Values::ByCallback) {
        let user = |callback: &Option<Target>| {
            callback.clone().map(|callback| UserCompare {
                interp,
                callback,
                function: args.function.name.clone(),
                reported: false,
            })
        };
        let mut comparison = Comparison {
            interp,
            by_key: keys == Keys::ByCallback,
            values_too: values != Values::Ignored,
            keys: user(&matcher.key_callback),
            values: user(&matcher.value_callback),
            values_in_place: false,
        };
        return Ok(Value::array(match operation {
            Operation::Diff => comparison.diff(&inputs)?,
            Operation::Intersect => comparison.intersect(&inputs)?,
        }));
    }

    let first = inputs.remove(0);
    let mut others = Vec::new();
    for array in inputs {
        let mut texts = HashSet::new();
        if keys == Keys::Ignored && values == Values::AsStrings && !first.is_empty() {
            for value in array.values() {
                texts.insert(interp.to_string(&value)?);
            }
        }
        others.push(Other { array, texts });
    }

    // `array_intersect` removes from a copy of the first array, which keeps
    // the next free key; the others fill a new one.
    let copies = operation == Operation::Intersect && keys == Keys::Ignored;
    let mut out = if copies { (*first).clone() } else { Array::new() };
    for (key, slot) in first.iter() {
        let value = slot.get();
        // Turned into a string once, however many arrays there are.
        let value = match (keys, values) {
            (Keys::Ignored, Values::AsStrings) if !others.is_empty() => Value::String(interp.to_string(&value)?),
            _ => value,
        };
        let mut keep = true;
        for other in &others {
            let found = matcher.contains(interp, other, key, &value)?;
            if found == (operation == Operation::Diff) {
                keep = false;
                break;
            }
        }
        match (copies, keep) {
            (false, true) => out.set_slot(key.clone(), slot.clone()),
            (true, false) => drop(out.remove(key)),
            _ => {}
        }
    }
    Ok(Value::array(out))
}

impl Matcher {
    /// Does the other array have an element that is the same as this one?
    fn contains(&self, interp: &Interp, other: &Other, key: &Key, value: &Value) -> Result<bool> {
        match self.keys {
            Keys::Equal => match other.array.get(key) {
                Some(found) => self.values_match(interp, value, &found),
                None => Ok(false),
            },
            Keys::Ignored if self.values == Values::AsStrings => Ok(other.texts.contains(&interp.to_string(value)?)),
            Keys::Ignored => {
                for found in other.array.values() {
                    if self.values_match(interp, value, &found)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Keys::ByCallback => {
                for (found_key, slot) in other.array.iter() {
                    if callback_says_equal(interp, &self.key_callback, key.to_value(), found_key.to_value())?
                        && self.values_match(interp, value, &slot.get())?
                    {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }

    fn values_match(&self, interp: &Interp, a: &Value, b: &Value) -> Result<bool> {
        match self.values {
            Values::Ignored => Ok(true),
            Values::AsStrings => Ok(interp.to_string(a)? == interp.to_string(b)?),
            Values::ByCallback => callback_says_equal(interp, &self.value_callback, a.clone(), b.clone()),
        }
    }
}

/// A comparison callback says "the same" by returning 0.
fn callback_says_equal(interp: &Interp, callback: &Option<Target>, a: Value, b: Value) -> Result<bool> {
    match callback {
        Some(callback) => Ok(convert::to_int(&call(interp, callback, vec![a, b])?) == 0),
        None => Ok(false),
    }
}
