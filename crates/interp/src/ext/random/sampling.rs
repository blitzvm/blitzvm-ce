//! Shuffling and picking with an engine: what `shuffle()`, `str_shuffle()`,
//! `array_rand()` and the `Randomizer` share.
//!
//! Ported from php-src `ext/standard/array.c and string.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Go Kudo, Tim Düsterhus.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::engine::{broken, Engine, ATTEMPTS};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use std::collections::HashSet;

/// Fisher-Yates from the end, as PHP does it, so that a seed gives the same
/// order.
pub fn shuffle<T>(interp: &Interp, engine: &Engine, items: &mut [T]) -> Result<()> {
    for last in (1..items.len()).rev() {
        let picked = engine.range(interp, 0, last as i64)? as usize;
        items.swap(last, picked);
    }
    Ok(())
}

/// The keys of `wanted` elements in the order of the array; one of them as a
/// plain value. `function` names the caller in errors.
pub fn pick_keys(interp: &Interp, engine: &Engine, array: &Array, wanted: i64, function: &str) -> Result<Value> {
    let available = array.len() as i64;
    if available == 0 {
        return Err(interp.value_error(format!("{function}(): Argument #1 ($array) must not be empty")));
    }
    if wanted == 1 {
        return Ok(pick_key(interp, engine, array)?.to_value());
    }
    if wanted <= 0 || wanted > available {
        return Err(interp.value_error(format!(
            "{function}(): Argument #2 ($num) must be between 1 and the number of elements in argument #1 ($array)"
        )));
    }
    // Picking more than half: pick the ones to leave out instead.
    let inverted = wanted > available / 2;
    let mut left = if inverted { available - wanted } else { wanted };
    let mut picked = HashSet::new();
    let mut failures = 0;
    while left > 0 {
        if picked.insert(engine.range(interp, 0, available - 1)?) {
            left -= 1;
            failures = 0;
        } else {
            failures += 1;
            if failures > ATTEMPTS {
                return Err(broken(interp));
            }
        }
    }
    let mut out = Array::new();
    for (position, key) in array.keys().enumerate() {
        if picked.contains(&(position as i64)) != inverted {
            out.push(key.to_value());
        }
    }
    Ok(Value::array(out))
}

/// One key. PHP draws positions of its table, removed elements included, and
/// tries again when one is empty, unless most of them are.
fn pick_key(interp: &Interp, engine: &Engine, array: &Array) -> Result<Key> {
    let (available, used) = (array.len(), array.slot_count());
    if available < used - used / 2 {
        let picked = engine.range(interp, 0, available as i64 - 1)? as usize;
        return Ok(array.keys().nth(picked).cloned().unwrap_or(Key::Int(0)));
    }
    loop {
        let position = engine.range(interp, 0, used as i64 - 1)? as usize;
        if let Some(key) = array.key_in_slot(position) {
            return Ok(key.clone());
        }
    }
}
