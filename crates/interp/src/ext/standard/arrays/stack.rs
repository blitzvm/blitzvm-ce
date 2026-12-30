//! Adding and removing at the ends: `array_push`, `array_pop`, `array_shift`, `array_unshift`.
//!
//! Ported from php-src `ext/standard/array.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::{array_variable, assign_moved, change_array, take_entries};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Slot, Value};
use std::rc::Rc;

pub fn register(table: &mut Table) {
    table.add("array_push", array_push);
    table.add("array_pop", array_pop);
    table.add("array_shift", array_shift);
    table.add("array_unshift", array_unshift);
}

fn array_push(interp: &Interp, args: &mut Args) -> Result<Value> {
    let cell = array_variable(interp, args, 0)?;
    let values = args.rest(1);
    let length = change_array(&cell, |array| {
        for value in values {
            if !array.push(value) {
                return None;
            }
        }
        Some(array.len() as i64)
    });
    match length.flatten() {
        Some(length) => Ok(Value::Int(length)),
        None => Err(interp.error("Cannot add element to the array as the next element is already occupied")),
    }
}

/// Removes the last element; the next free integer key moves back.
fn array_pop(interp: &Interp, args: &mut Args) -> Result<Value> {
    let cell = array_variable(interp, args, 0)?;
    let removed = change_array(&cell, |array| {
        array.reset();
        let next = array.next_key();
        let removed = array.pop();
        // PHP also moves the next key back when the keys are negative.
        if let (Some((Key::Int(key), _)), Some(next)) = (&removed, next)
            && key.checked_add(1) == Some(next)
        {
            array.set_next_free(Some(*key));
        }
        removed
    });
    // Read outside the change: the element may refer to the array itself.
    Ok(removed.flatten().map_or(Value::Null, |(_, slot)| slot.get()))
}

/// Removes the first element and renumbers the integer keys from 0.
fn array_shift(interp: &Interp, args: &mut Args) -> Result<Value> {
    let cell = array_variable(interp, args, 0)?;
    let mut entries = take_entries(&cell).into_iter();
    let first = entries.next();
    let mut rest = Array::new();
    for (key, slot) in entries {
        append_entry(&mut rest, &key, slot, false);
    }
    assign_moved(&cell, rest, |passed| passed.saturating_sub(1));
    Ok(first.map_or(Value::Null, |(_, slot)| slot.get()))
}

fn array_unshift(interp: &Interp, args: &mut Args) -> Result<Value> {
    let cell = array_variable(interp, args, 0)?;
    let mut array = Array::from_values(args.rest(1));
    let added = array.len();
    for (key, slot) in take_entries(&cell) {
        append_entry(&mut array, &key, slot, false);
    }
    let length = array.len() as i64;
    assign_moved(&cell, array, |passed| passed + added);
    Ok(Value::Int(length))
}

/// Appends the elements from the `skip`th on: string keys stay, integer keys
/// are given anew.
pub fn append_renumbered(into: &mut Array, from: &Array, skip: usize) {
    for (key, slot) in from.iter().skip(skip) {
        // A reference nothing else holds is copied as its value.
        let slot = match slot {
            Slot::Ref(cell) if Rc::strong_count(cell) == 1 => Slot::Value(cell.borrow().clone()),
            other => other.clone(),
        };
        append_entry(into, key, slot, false);
    }
}

/// Appends one element, keeping an integer key only if asked to.
/// False if an integer key was to be renumbered and there is no next one.
pub fn append_entry(into: &mut Array, key: &Key, slot: Slot, keep_int_key: bool) -> bool {
    match key {
        Key::Int(_) if !keep_int_key => into.push_slot(slot),
        _ => {
            into.set_slot(key.clone(), slot);
            true
        }
    }
}
