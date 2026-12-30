//! Looking for elements: `in_array`, `array_search`, `array_find`, `array_find_key`, `array_any`, `array_all`.
//!
//! Ported from php-src `ext/standard/array.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::call;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Key, Value};

pub fn register(table: &mut Table) {
    table.add("in_array", in_array);
    table.add("array_search", array_search);
    table.add("array_find", array_find);
    table.add("array_find_key", array_find_key);
    table.add("array_any", array_any);
    table.add("array_all", array_all);
}

/// The key of the first element equal to the needle, by `==` or `===`.
fn position(interp: &Interp, args: &Args) -> Result<Option<Key>> {
    let needle = args.get(0);
    let strict = args.bool(2);
    for (key, slot) in args.array(1).iter() {
        let value = slot.get();
        let equal = if strict { interp.identical(&needle, &value)? } else { interp.loose_equals(&needle, &value)? };
        if equal {
            return Ok(Some(key.clone()));
        }
    }
    Ok(None)
}

fn in_array(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(position(interp, args)?.is_some()))
}

fn array_search(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(position(interp, args)?.map_or(Value::Bool(false), |key| key.to_value()))
}

/// The first element for which `callback($value, $key)` is `wanted`.
fn first_where(interp: &Interp, args: &Args, wanted: bool) -> Result<Option<(Key, Value)>> {
    let array = args.array(0);
    let callback = interp.require_callable(&args.get(1))?;
    for (key, slot) in array.iter() {
        let value = slot.get();
        let answer = call(interp, &callback, vec![value.clone(), key.to_value()])?;
        if convert::to_bool(&answer) == wanted {
            return Ok(Some((key.clone(), value)));
        }
    }
    Ok(None)
}

fn array_find(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(first_where(interp, args, true)?.map_or(Value::Null, |(_, value)| value))
}

fn array_find_key(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(first_where(interp, args, true)?.map_or(Value::Null, |(key, _)| key.to_value()))
}

fn array_any(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(first_where(interp, args, true)?.is_some()))
}

fn array_all(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(first_where(interp, args, false)?.is_none()))
}
