//! Keys and values: `array_keys`, `array_values`, `array_flip`, `array_combine`, `array_fill`, `array_unique`, `array_column` and friends.
//!
//! Ported from php-src `ext/standard/array.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::compare::SortKind;
use super::slice::MAX_ARRAY_SIZE;
use super::zend_sort::zend_sort;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Key, Value};
use std::cmp::Ordering;
use std::collections::HashSet;

pub fn register(table: &mut Table) {
    table.add("array_keys", array_keys);
    table.add("array_values", array_values);
    table.add("array_key_exists", array_key_exists);
    table.alias("key_exists", "array_key_exists");
    table.add("array_key_first", array_key_first);
    table.add("array_is_list", array_is_list);
    table.add("array_key_last", array_key_last);
    table.add("array_first", array_first);
    table.add("array_last", array_last);
    table.add("array_flip", array_flip);
    table.add("array_combine", array_combine);
    table.add("array_fill", array_fill);
    table.add("array_fill_keys", array_fill_keys);
    table.add("array_change_key_case", array_change_key_case);
    table.add("array_count_values", array_count_values);
    table.add("array_unique", array_unique);
    table.add("array_column", array_column);
}

/// All keys, or with a second argument the keys of the elements equal to it.
fn array_keys(interp: &Interp, args: &mut Args) -> Result<Value> {
    let array = args.array(0);
    let filter = (args.len() > 1).then(|| args.get(1));
    let strict = args.bool(2);
    let mut keys = Array::new();
    for (key, slot) in array.iter() {
        let wanted = match &filter {
            None => true,
            Some(filter) if strict => interp.identical(&slot.get(), filter)?,
            Some(filter) => interp.loose_equals(&slot.get(), filter)?,
        };
        if wanted {
            keys.push(key.to_value());
        }
    }
    Ok(Value::array(keys))
}

fn array_values(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut out = Array::new();
    for (_, slot) in args.array(0).iter() {
        out.push_slot(slot.clone());
    }
    Ok(Value::array(out))
}

fn array_key_exists(interp: &Interp, args: &mut Args) -> Result<Value> {
    let array = args.array(1);
    let key = match args.get(0) {
        Value::Null => {
            interp.deprecated(format!(
                "Using null as the key parameter for array_key_exists() is deprecated, use an empty string instead"
            ))?;
            Key::from("")
        }
        // Called as a function, not by the instruction PHP compiles it to.
        Value::Array(_) | Value::Object(_) if !interp.stack.borrow().last().is_some_and(|entry| entry.inlined) => {
            let name = &args.function.name;
            return Err(interp.type_error(format!("{name}(): Argument #1 ($key) must be a valid array offset type")));
        }
        other => interp.array_key(&other)?,
    };
    Ok(Value::Bool(array.contains_key(&key)))
}

fn array_is_list(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = args.array(0).iter().enumerate().all(|(i, (key, _))| *key == Key::Int(i as i64));
    Ok(Value::Bool(list))
}

fn array_key_first(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(args.array(0).first().map_or(Value::Null, |(key, _)| key.to_value()))
}

fn array_key_last(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(args.array(0).last().map_or(Value::Null, |(key, _)| key.to_value()))
}

fn array_first(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(args.array(0).first().map_or(Value::Null, |(_, slot)| slot.get()))
}

fn array_last(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(args.array(0).last().map_or(Value::Null, |(_, slot)| slot.get()))
}

/// Only strings and integers can become keys here.
fn array_flip(interp: &Interp, args: &mut Args) -> Result<Value> {
    let array = args.array(0);
    let mut out = Array::new();
    for (key, slot) in array.iter() {
        match slot.get() {
            Value::Int(i) => out.set(Key::Int(i), key.to_value()),
            Value::String(s) => out.set(Key::from_str_value(&s), key.to_value()),
            _ => interp.warning("array_flip(): Can only flip string and integer values, entry skipped")?,
        }
    }
    Ok(Value::array(out))
}

/// The key `array_combine` and `array_fill_keys` make of a value: an integer
/// as is, anything else through its string form.
fn value_key(interp: &Interp, value: &Value) -> Result<Key> {
    Ok(match value {
        Value::Int(i) => Key::Int(*i),
        other => Key::from_str_value(&interp.to_string(other)?),
    })
}

fn array_combine(interp: &Interp, args: &mut Args) -> Result<Value> {
    let keys = args.array(0);
    let values = args.array(1);
    if keys.len() != values.len() {
        return Err(interp.value_error(
            "array_combine(): Argument #1 ($keys) and argument #2 ($values) must have the same number of elements",
        ));
    }
    let mut out = Array::new();
    // A referenced value stays a reference.
    for (key, (_, slot)) in keys.values().zip(values.iter()) {
        out.set_slot(value_key(interp, &key)?, slot.clone());
    }
    Ok(Value::array(out))
}

fn array_fill(interp: &Interp, args: &mut Args) -> Result<Value> {
    let start = args.int(0);
    let count = args.int(1);
    if count < 0 {
        return Err(interp.value_error("array_fill(): Argument #2 ($count) must be greater than or equal to 0"));
    }
    // More than this cannot be allocated; PHP's own limit is INT_MAX.
    if count > MAX_ARRAY_SIZE {
        return Err(interp.value_error("array_fill(): Argument #2 ($count) is too large"));
    }
    if count > 0 && start.checked_add(count - 1).is_none() {
        return Err(interp.error("Cannot add element to the array as the next element is already occupied"));
    }
    // `zend_hash_init` refuses what a hash table cannot hold, 32 bytes a
    // bucket.
    if count > 0x4000_0000 {
        return Err(interp.fatal(format!("Possible integer overflow in memory allocation ({count} * 32 + 32)")));
    }
    // A slot is 16 bytes in PHP, which decides whether this is too much.
    interp.check_allocation((count as usize).saturating_mul(16))?;
    let value = args.get(2);
    let mut out = Array::new();
    for i in 0..count {
        out.set(Key::Int(start + i), value.clone());
    }
    Ok(Value::array(out))
}

fn array_fill_keys(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(1);
    let mut out = Array::new();
    for key in args.array(0).values() {
        out.set(value_key(interp, &key)?, value.clone());
    }
    Ok(Value::array(out))
}

fn array_change_key_case(interp: &Interp, args: &mut Args) -> Result<Value> {
    let array = args.array(0);
    let case = args.int_or(1, 0);
    if case != 0 && case != 1 {
        return Err(interp.value_error("array_change_key_case(): Argument #2 ($case) must be either CASE_LOWER or CASE_UPPER"));
    }
    let mut out = Array::new();
    for (key, slot) in array.iter() {
        let key = match key {
            Key::Int(i) => Key::Int(*i),
            Key::Str(s) if case == 0 => Key::from_bytes(&s.to_ascii_lowercase()),
            Key::Str(s) => Key::from_bytes(&s.to_ascii_uppercase()),
        };
        out.set_slot(key, slot.clone());
    }
    Ok(Value::array(out))
}

fn array_count_values(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut counts = Array::new();
    for value in args.array(0).values() {
        let key = match value {
            Value::Int(i) => Key::Int(i),
            Value::String(s) => Key::from_str_value(&s),
            _ => {
                interp.warning("array_count_values(): Can only count string and integer values, entry skipped")?;
                continue;
            }
        };
        let count = counts.get(&key).map_or(0, |v| convert::to_int(&v));
        counts.set(key, Value::Int(count + 1));
    }
    Ok(Value::array(counts))
}

/// Keeps the first of the elements that are equal under the sort flags.
fn array_unique(interp: &Interp, args: &mut Args) -> Result<Value> {
    let array = args.array(0);
    let flags = args.int_or(1, 2);
    let mut out = (*array).clone();
    let kind = SortKind::from_flags(flags);
    if kind == SortKind::String {
        let mut seen = HashSet::new();
        for (key, slot) in array.iter() {
            let text = interp.to_string(&slot.get())?;
            if !seen.insert(text) {
                out.remove(key);
            }
        }
        return Ok(Value::array(out));
    }
    // Sort, then of each run of equal elements drop all but the first of
    // the array.
    let mut entries: Vec<(usize, Key, Value)> =
        array.pairs().into_iter().enumerate().map(|(i, (k, v))| (i, k, v)).collect();
    zend_sort(&mut entries, &mut |a, b| kind.compare(interp, &a.2, &b.2))?;
    let mut entries = entries.iter();
    let Some(mut kept) = entries.next() else {
        return Ok(Value::array(out));
    };
    for entry in entries {
        if kind.compare(interp, &kept.2, &entry.2)? != Ordering::Equal {
            kept = entry;
        } else if kept.0 > entry.0 {
            out.remove(&kept.1);
            kept = entry;
        } else {
            out.remove(&entry.1);
        }
    }
    Ok(Value::array(out))
}

/// A column name given as a number or string; `None` for null.
fn column_key(interp: &Interp, value: &Value) -> Result<Option<Key>> {
    Ok(match value {
        Value::Null => None,
        Value::Int(i) => Some(Key::Int(*i)),
        Value::String(s) => Some(Key::from_str_value(s)),
        other => Some(Key::Int(interp.int_operand(other)?)),
    })
}

/// The column of one row: an array element or an object property.
fn column_of(interp: &Interp, row: &Value, column: &Key) -> Result<Option<Value>> {
    match row {
        Value::Array(array) => Ok(array.get(column)),
        Value::Object(object) => {
            let name = interp.to_string(&column.to_value())?;
            let declared = object.props.borrow().contains_key(&Key::Str(name.clone()))
                || object.props.borrow().contains_key(column);
            if declared || interp.property_isset(object, &name)? {
                Ok(Some(interp.read_property(object, &name)?))
            } else {
                Ok(None)
            }
        }
        _ => Ok(None),
    }
}

fn array_column(interp: &Interp, args: &mut Args) -> Result<Value> {
    let rows = args.array(0);
    let column = column_key(interp, &args.get(1))?;
    let index = column_key(interp, &args.get(2))?;
    let mut out = Array::new();
    for row in rows.values() {
        let value = match &column {
            None => row.clone(),
            Some(column) => match column_of(interp, &row, column)? {
                Some(value) => value,
                None => continue,
            },
        };
        let key = match &index {
            Some(index) => column_of(interp, &row, index)?,
            None => None,
        };
        match key {
            Some(key) => out.set(interp.array_key(&key)?, value),
            None => {
                out.push(value);
            }
        }
    }
    Ok(Value::array(out))
}
