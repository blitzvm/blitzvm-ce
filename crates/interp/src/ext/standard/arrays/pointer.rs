//! The internal array pointer: `current`, `key`, `next`, `prev`, `reset`, `end`.
//!
//! Ported from php-src `ext/standard/array.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::{change_array, release_argument};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Slot, Value};

pub fn register(table: &mut Table) {
    table.add("current", current);
    table.alias("pos", "current");
    table.add("key", key);
    table.add("next", next);
    table.add("prev", prev);
    table.add("reset", reset);
    table.add("end", end);
}

/// Runs `read` on the array, or on the property table of an object.
fn look<T>(interp: &Interp, args: &mut Args, read: impl FnOnce(&Array) -> T) -> Result<T> {
    match args.get(0) {
        Value::Object(object) => {
            object_deprecation(interp, args)?;
            let object = interp.lazy_target(&object)?;
            let mut properties = object.props.borrow_mut();
            // PHP moves the pointer past properties without a value.
            while properties.current().is_some_and(|(_, slot)| matches!(slot.get(), Value::Uninit)) {
                properties.move_next();
            }
            Ok(read(&properties))
        }
        _ => Ok(read(&args.array(0))),
    }
}

fn object_deprecation(interp: &Interp, args: &Args) -> Result<()> {
    interp.deprecated(format!("{}(): Calling {0}() on an object is deprecated", args.function.name))
}

/// The element pointed at. Typed properties without a value are passed over.
fn pointed(array: &Array) -> Option<(&Key, &Slot)> {
    let mut found = array.current();
    while let Some((key, slot)) = found
        && matches!(slot.get(), Value::Uninit)
    {
        found = array.position_of(key).and_then(|at| array.entry_from(at + 1)).map(|(_, k, s)| (k, s));
    }
    found
}

fn current(interp: &Interp, args: &mut Args) -> Result<Value> {
    look(interp, args, |array| pointed(array).map_or(Value::Bool(false), |(_, slot)| slot.get()))
}

fn key(interp: &Interp, args: &mut Args) -> Result<Value> {
    look(interp, args, |array| pointed(array).map_or(Value::Null, |(key, _)| key.to_value()))
}

/// Moves the pointer of the variable and returns the element it then points
/// to. `backwards` says which way to go on from a property without a value.
fn move_pointer(interp: &Interp, args: &mut Args, step: fn(&mut Array), backwards: bool) -> Result<Value> {
    let cell = args.cell(0);
    let value = cell.borrow().clone();
    let move_and_find = |array: &mut Array| {
        if array.is_empty() {
            return None;
        }
        step(array);
        array.current().map(|(_, slot)| slot.clone())
    };
    let found = match value {
        Value::Object(object) => {
            object_deprecation(interp, args)?;
            let object = interp.lazy_target(&object)?;
            let mut properties = object.props.borrow_mut();
            let mut found = move_and_find(&mut properties);
            // Only properties can be without a value: go on past those.
            while found.as_ref().is_some_and(|slot| matches!(slot.get(), Value::Uninit)) {
                if backwards {
                    properties.move_prev();
                } else {
                    properties.move_next();
                }
                found = properties.current().map(|(_, slot)| slot.clone());
            }
            found
        }
        Value::Array(_) => {
            drop(value);
            release_argument(args, 0);
            change_array(&cell, move_and_find).flatten()
        }
        other => {
            return Err(interp.type_error(format!(
                "{}(): Argument #1 ($array) must be of type array, {} given",
                args.function.name,
                other.type_name()
            )));
        }
    };
    // Read after the change: the element may refer to the array itself.
    Ok(found.map_or(Value::Bool(false), |slot| slot.get()))
}

fn next(interp: &Interp, args: &mut Args) -> Result<Value> {
    move_pointer(interp, args, Array::move_next, false)
}

fn prev(interp: &Interp, args: &mut Args) -> Result<Value> {
    move_pointer(interp, args, Array::move_prev, true)
}

fn reset(interp: &Interp, args: &mut Args) -> Result<Value> {
    move_pointer(interp, args, Array::reset, false)
}

fn end(interp: &Interp, args: &mut Args) -> Result<Value> {
    move_pointer(interp, args, Array::end, true)
}
