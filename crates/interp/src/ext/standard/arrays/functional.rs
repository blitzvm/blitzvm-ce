//! `array_map`, `array_filter`, `array_reduce`, `array_walk` and `array_walk_recursive`.
//!
//! Ported from php-src `ext/standard/array.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use blitz_runtime::Position;
use std::rc::Rc;
use super::{call, change_array};
use crate::builtin::{Args, Table};
use crate::call::callable::Target;
use crate::call::{Passed, PassedValue};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Cell, Slot, Value};

const USE_VALUE: i64 = 0;
const USE_BOTH: i64 = 1;
const USE_KEY: i64 = 2;

pub fn register(table: &mut Table) {
    table.add("array_map", array_map);
    table.add("array_filter", array_filter);
    table.add("array_reduce", array_reduce);
    table.add("array_walk", array_walk);
    table.add("array_walk_recursive", array_walk_recursive);
}

/// One array keeps its keys. Several arrays are walked side by side, the
/// shorter ones filled with null, and give a list.
fn array_map(interp: &Interp, args: &mut Args) -> Result<Value> {
    let callback = match args.non_null(0) {
        Some(value) => Some(interp.require_callable(&value)?),
        None => None,
    };
    let arrays: Vec<_> = (1..args.len()).map(|i| args.array(i)).collect();
    if let [array] = arrays.as_slice() {
        let Some(callback) = callback else {
            return Ok(args.get(1));
        };
        // Compiled into a loop, the call is given a value of its own, which
        // no reference parameter takes.
        let inlined = interp.stack.borrow().last().is_some_and(|entry| entry.inlined);
        if inlined && !array.is_empty() && callback.by_ref_parameter(0, None) {
            let name = interp.target_name(&callback);
            let parameter = interp.target_parameter_name(&callback, 0);
            return Err(interp.error(format!("{name}(): Argument #1 (${parameter}) could not be passed by reference")));
        }
        let mut out = Array::new();
        for (key, slot) in array.iter() {
            out.set(key.clone(), call(interp, &callback, vec![slot.get()])?);
        }
        return Ok(Value::array(out));
    }
    let columns: Vec<Vec<Slot>> = arrays.iter().map(|a| a.iter().map(|(_, slot)| slot.clone()).collect()).collect();
    let longest = columns.iter().map(Vec::len).max().unwrap_or(0);
    let mut out = Array::new();
    for row in 0..longest {
        let slots = columns.iter().map(|c| c.get(row).cloned().unwrap_or(Slot::Value(Value::Null)));
        out.push(match &callback {
            Some(callback) => call(interp, callback, slots.map(|slot| slot.get()).collect())?,
            // Without a callback, references stay references.
            None => {
                let mut tuple = Array::new();
                slots.for_each(|slot| {
                    tuple.push_slot(slot);
                });
                Value::array(tuple)
            }
        });
    }
    Ok(Value::array(out))
}

/// Keeps the elements the callback accepts, or without one the true ones.
fn array_filter(interp: &Interp, args: &mut Args) -> Result<Value> {
    let array = args.array(0);
    let mode = args.int_or(2, USE_VALUE);
    if ![USE_VALUE, USE_BOTH, USE_KEY].contains(&mode) {
        return Err(interp.value_error(
            "array_filter(): Argument #3 ($mode) must be one of ARRAY_FILTER_USE_VALUE, ARRAY_FILTER_USE_KEY, or ARRAY_FILTER_USE_BOTH",
        ));
    }
    let callback = match args.non_null(1) {
        Some(value) => Some(interp.require_callable(&value)?),
        None => None,
    };
    let mut out = Array::new();
    for (key, slot) in array.iter() {
        let answer = match &callback {
            None => slot.get(),
            Some(callback) => {
                let arguments = match mode {
                    USE_KEY => vec![key.to_value()],
                    USE_BOTH => vec![slot.get(), key.to_value()],
                    _ => vec![slot.get()],
                };
                call(interp, callback, arguments)?
            }
        };
        if convert::to_bool(&answer) {
            out.set_slot(key.clone(), slot.clone());
        }
    }
    Ok(Value::array(out))
}

fn array_reduce(interp: &Interp, args: &mut Args) -> Result<Value> {
    let array = args.array(0);
    let callback = interp.require_callable(&args.get(1))?;
    let mut carry = args.get(2);
    for value in array.values() {
        carry = call(interp, &callback, vec![carry, value])?;
    }
    Ok(carry)
}

/// What a walk does with each element.
struct Walk {
    callback: Target,
    /// The third argument, passed to every call if given.
    extra: Option<Value>,
    recursive: bool,
}

fn array_walk(interp: &Interp, args: &mut Args) -> Result<Value> {
    walk_argument(interp, args, false)
}

fn array_walk_recursive(interp: &Interp, args: &mut Args) -> Result<Value> {
    walk_argument(interp, args, true)
}

fn walk_argument(interp: &Interp, args: &mut Args, recursive: bool) -> Result<Value> {
    let walk = Walk {
        callback: interp.require_callable(&args.get(1))?,
        extra: (args.len() > 2).then(|| args.get(2)),
        recursive,
    };
    let cell = args.cell(0);
    let value = cell.borrow().clone();
    match value {
        Value::Array(_) => {
            drop(value);
            // The backtrace keeps its copy: a callback can see it there.
            args.values[0] = Value::Null;
            walk.run(interp, &cell, &mut Vec::new())?;
        }
        Value::Object(object) => {
            interp.deprecated(format!(
                "{}(): Passing an object for argument #1 $array to {0}() is deprecated, call get_object_vars() first instead",
                args.function.name
            ))?;
            let object = interp.lazy_target(&object)?;
            let properties = object.props.borrow().pairs();
            for (key, _) in properties {
                let element = object.props.borrow_mut().get_slot_mut(&key).map(|slot| slot.make_ref());
                if let Some(element) = element {
                    interp.constrain_property_reference(&object, &key, &element);
                    walk.call(interp, element, key.to_value())?;
                }
            }
        }
        other => {
            return Err(interp.type_error(format!(
                "{}(): Argument #1 ($array) must be of type array, {} given",
                args.function.name,
                other.type_name()
            )));
        }
    }
    Ok(Value::Bool(true))
}

impl Walk {
    /// Visits the elements of the array in `cell`. Each is turned into a
    /// reference, so that a `&$value` parameter changes the array. The array
    /// is looked up again after every call, which may have changed it.
    fn run(&self, interp: &Interp, cell: &Cell, parents: &mut Vec<*const std::cell::RefCell<Value>>) -> Result<()> {
        interp.check_nesting(parents.len(), 305)?;
        // The walk follows the array as a loop by reference does: an array the
        // callback puts in its place is taken up at its internal pointer.
        let position: Rc<Position> = Rc::default();
        let mut started = false;
        loop {
            let found = change_array(cell, |array| {
                if !array.follow(&position) && started {
                    position.set(array.pointer());
                }
                started = true;
                let (at, key) = array.entry_from(position.get()).map(|(at, key, _)| (at, key.clone()))?;
                let element = array.get_slot_mut(&key)?.make_ref();
                Some((at, key, element))
            });
            let Some(found) = found else {
                return Err(interp.type_error("Iterated value is no longer an array or object"));
            };
            let Some((at, key, element)) = found else {
                return Ok(());
            };
            position.set(at + 1);
            let is_array = matches!(*element.borrow(), Value::Array(_));
            if self.recursive && is_array {
                let pointer = Rc::as_ptr(&element);
                if parents.contains(&pointer) {
                    return Err(interp.error("Recursion detected"));
                }
                parents.push(pointer);
                self.run(interp, &element, parents)?;
                parents.pop();
            } else {
                self.call(interp, element, key.to_value())?;
            }
        }
    }

    fn call(&self, interp: &Interp, element: Cell, key: Value) -> Result<()> {
        let mut arguments = vec![Passed { name: None, value: PassedValue::Ref(element) }, Passed::value(key)];
        if let Some(extra) = &self.extra {
            arguments.push(Passed::value(extra.clone()));
        }
        interp.call_with_values(&self.callback, arguments)?;
        Ok(())
    }
}
