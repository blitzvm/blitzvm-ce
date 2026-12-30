//! Cutting and joining: `array_slice`, `array_splice`, `array_merge`, `array_replace`, `array_reverse`, `array_pad`, `array_chunk`.
//!
//! Ported from php-src `ext/standard/array.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::stack::{append_entry, append_renumbered};
use super::{array_variable, assign_moved, change_array, take_entries};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Key, Slot, Value};
use std::rc::Rc;

/// The largest array PHP's hash table allows.
pub const MAX_ARRAY_SIZE: i64 = 0x4000_0000;

pub fn register(table: &mut Table) {
    table.add("array_slice", array_slice);
    table.add("array_splice", array_splice);
    table.add("array_merge", array_merge);
    table.add("array_merge_recursive", array_merge_recursive);
    table.add("array_replace", array_replace);
    table.add("array_replace_recursive", array_replace_recursive);
    table.add("array_reverse", array_reverse);
    table.add("array_pad", array_pad);
    table.add("array_chunk", array_chunk);
}

/// Where a slice starts and how many elements it takes. A negative offset
/// counts from the end; a negative length stops that far before the end.
fn window(count: usize, offset: i64, length: Option<i64>) -> (usize, usize) {
    let count = count as i64;
    let start = if offset < 0 { count.saturating_add(offset).max(0) } else { offset.min(count) };
    let size = match length {
        None => count - start,
        Some(length) if length < 0 => (count - start).saturating_add(length).max(0),
        Some(length) => length.min(count - start),
    };
    (start as usize, size as usize)
}

fn array_slice(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let array = args.array(0);
    let (start, size) = window(array.len(), args.int(1), args.non_null(2).map(|v| convert::to_int(&v)));
    let preserve_keys = args.bool(3);
    let mut out = Array::new();
    for (key, slot) in array.iter().skip(start).take(size) {
        append_entry(&mut out, key, slot.clone(), preserve_keys);
    }
    Ok(Value::array(out))
}

/// Replaces a window of the variable with the replacement, and returns what
/// was there.
fn array_splice(interp: &Interp, args: &mut Args) -> Result<Value> {
    let cell = array_variable(interp, args, 0)?;
    let length = change_array(&cell, |array| array.len()).unwrap_or(0);
    let (start, size) = window(length, args.int(1), args.non_null(2).map(|v| convert::to_int(&v)));
    // References in the replacement stay references.
    let slots = |array: &Array| array.iter().map(|(_, slot)| slot.clone()).collect();
    let replacement: Vec<Slot> = match args.values.get(3) {
        None => Vec::new(),
        Some(Value::Array(a)) => slots(a),
        Some(Value::Null) => Vec::new(),
        Some(Value::Object(object)) => slots(&interp.object_to_array(object)),
        Some(scalar) => vec![Slot::Value(scalar.clone())],
    };
    let mut kept = Array::new();
    let mut removed = Array::new();
    let added = replacement.len();
    let mut entries = take_entries(&cell).into_iter();
    for (key, slot) in entries.by_ref().take(start) {
        append_entry(&mut kept, &key, slot, false);
    }
    for (key, slot) in entries.by_ref().take(size) {
        append_entry(&mut removed, &key, slot, false);
    }
    for slot in replacement {
        kept.push_slot(slot);
    }
    for (key, slot) in entries {
        append_entry(&mut kept, &key, slot, false);
    }
    // A loop standing on a removed element goes on after the replacement.
    assign_moved(&cell, kept, |passed| match passed {
        passed if passed < start => passed,
        passed if passed < start + size => start + added,
        passed => passed - size + added,
    });
    if !args.discarded {
        return Ok(Value::array(removed));
    }
    // Nothing takes the removed values: their destructors run here, and the
    // array must still be the one the splice made.
    let made = cell.borrow().clone();
    drop(removed);
    interp.run_destructors()?;
    let unchanged = matches!((&made, &*cell.borrow()), (Value::Array(made), Value::Array(now)) if Rc::ptr_eq(made, now));
    if !unchanged {
        return Err(interp.error("Array was modified during array_splice operation"));
    }
    Ok(Value::Null)
}

/// The arguments from the first on, which the core has checked to be arrays.
fn arrays(args: &Args) -> Vec<Rc<Array>> {
    (0..args.len()).map(|i| args.array(i)).collect()
}

/// The most elements an array holds, `HT_MAX_SIZE`.
const MOST_ELEMENTS: usize = 0x4000_0000;

/// Refuses inputs that together are more than an array can hold, as
/// `php_array_merge_wrapper` does before it builds anything.
pub(super) fn check_total(interp: &Interp, arrays: &[Rc<Array>]) -> Result<()> {
    let total = arrays.iter().fold(0usize, |total, array| total.saturating_add(array.len()));
    if total >= MOST_ELEMENTS {
        return Err(interp.error(format!("The total number of elements must be lower than {MOST_ELEMENTS}")));
    }
    Ok(())
}

/// String keys overwrite, integer keys are appended and renumbered.
fn array_merge(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut out = Array::new();
    let arrays = arrays(args);
    check_total(interp, &arrays)?;
    for array in arrays {
        append_renumbered(&mut out, &array, 0);
    }
    Ok(Value::array(out))
}

fn array_merge_recursive(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut out = Array::new();
    for array in arrays(args) {
        merge_into(interp, &mut out, &array, &mut Vec::new())?;
    }
    Ok(Value::array(out))
}

/// Like `array_merge`, but the values of equal string keys are collected in an
/// array, and arrays are merged the same way.
fn merge_into(interp: &Interp, into: &mut Array, from: &Array, parents: &mut Vec<*const Array>) -> Result<()> {
    interp.check_nesting(parents.len(), 96)?;
    for (key, slot) in from.iter() {
        let existing = match key {
            Key::Str(_) => into.get(key),
            Key::Int(_) => None,
        };
        let Some(existing) = existing else {
            if !append_entry(into, key, slot.clone(), false) {
                return Err(interp.error("Cannot add element to the array as the next element is already occupied"));
            }
            continue;
        };
        if let Value::Array(a) = &existing
            && parents.contains(&Rc::as_ptr(a))
        {
            return Err(interp.error("Recursion detected"));
        }
        let pointer = match &existing {
            Value::Array(a) => Some(Rc::as_ptr(a)),
            _ => None,
        };
        let mut merged = match existing {
            Value::Array(a) => (*a).clone(),
            // null becomes [null], other scalars a list of themselves.
            Value::Object(object) => interp.object_to_array(&object),
            scalar => Array::from_values([scalar]),
        };
        let source = match slot.get() {
            Value::Object(object) => Value::array(interp.object_to_array(&object)),
            other => other,
        };
        match source {
            Value::Array(source) => {
                parents.extend(pointer);
                merge_into(interp, &mut merged, &source, parents)?;
                if pointer.is_some() {
                    parents.pop();
                }
            }
            scalar => {
                if !merged.push(scalar) {
                    return Err(interp.error("Cannot add element to the array as the next element is already occupied"));
                }
            }
        }
        // The merged array takes the place of the old element, reference or not.
        into.set_slot(key.clone(), Slot::Value(Value::array(merged)));
    }
    Ok(())
}

fn array_replace(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut all = arrays(args).into_iter();
    let mut out = all.next().map(|a| (*a).clone()).unwrap_or_default();
    for array in all {
        for (key, slot) in array.iter() {
            out.set_slot(key.clone(), slot.clone());
        }
    }
    Ok(Value::array(out))
}

fn array_replace_recursive(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut all = arrays(args).into_iter();
    let mut out = all.next().map(|a| (*a).clone()).unwrap_or_default();
    for array in all {
        replace_into(interp, &mut out, &array, &mut Vec::new())?;
    }
    Ok(Value::array(out))
}

/// Replaces element by element where both sides are arrays.
fn replace_into(interp: &Interp, into: &mut Array, from: &Array, parents: &mut Vec<*const Array>) -> Result<()> {
    interp.check_nesting(parents.len(), 96)?;
    for (key, slot) in from.iter() {
        match (into.get(key), slot.get()) {
            (Some(Value::Array(old)), Value::Array(new)) => {
                if parents.contains(&Rc::as_ptr(&new)) {
                    return Err(interp.error("Recursion detected"));
                }
                let mut replaced = (*old).clone();
                parents.push(Rc::as_ptr(&new));
                replace_into(interp, &mut replaced, &new, parents)?;
                parents.pop();
                into.set_slot(key.clone(), Slot::Value(Value::array(replaced)));
            }
            _ => into.set_slot(key.clone(), slot.clone()),
        }
    }
    Ok(())
}

fn array_reverse(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let array = args.array(0);
    let preserve_keys = args.bool(1);
    let mut out = Array::new();
    for (key, slot) in array.iter().rev() {
        append_entry(&mut out, key, slot.clone(), preserve_keys);
    }
    Ok(Value::array(out))
}

/// Fills up to `|length|` elements, at the end or, if negative, at the start.
fn array_pad(interp: &Interp, args: &mut Args) -> Result<Value> {
    let array = args.array(0);
    let length = args.int(1);
    if !(-MAX_ARRAY_SIZE..=MAX_ARRAY_SIZE).contains(&length) {
        return Err(interp.value_error("array_pad(): Argument #2 ($length) must not exceed the maximum allowed array size"));
    }
    let wanted = length.unsigned_abs() as usize;
    if array.len() >= wanted {
        return Ok(Value::Array(array));
    }
    // A slot is 16 bytes in PHP, which decides whether this is too much.
    interp.check_allocation(wanted.saturating_mul(16))?;
    let value = args.get(2);
    let pads = wanted - array.len();
    let mut out = Array::new();
    if length < 0 {
        for _ in 0..pads {
            out.push(value.clone());
        }
    }
    append_renumbered(&mut out, &array, 0);
    if length > 0 {
        for _ in 0..pads {
            out.push(value.clone());
        }
    }
    Ok(Value::array(out))
}

fn array_chunk(interp: &Interp, args: &mut Args) -> Result<Value> {
    let array = args.array(0);
    let size = args.int(1);
    if size < 1 {
        return Err(interp.value_error("array_chunk(): Argument #2 ($length) must be greater than 0"));
    }
    let preserve_keys = args.bool(2);
    let mut chunks = Array::new();
    let mut chunk = Array::new();
    for (key, slot) in array.iter() {
        // Without preserve_keys the chunks are lists: string keys go too.
        if preserve_keys {
            chunk.set_slot(key.clone(), slot.clone());
        } else {
            chunk.push_slot(slot.clone());
        }
        if chunk.len() as i64 == size {
            chunks.push(Value::array(std::mem::take(&mut chunk)));
        }
    }
    if !chunk.is_empty() {
        chunks.push(Value::array(chunk));
    }
    Ok(Value::array(chunks))
}
