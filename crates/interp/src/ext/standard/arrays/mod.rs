//! The array functions of the "standard" extension, split by topic.

mod compare;
mod count;
mod functional;
mod keys;
mod multisort;
mod natural;
mod pointer;
mod random;
mod range;
mod search;
mod setops;
mod slice;
mod sort;
mod sorted_setops;
mod stack;
mod zend_sort;
#[cfg(feature = "intl")]
pub(crate) use zend_sort::zend_sort;

use crate::builtin::{Args, Table};
use crate::call::callable::Target;
use crate::call::Passed;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Cell, Key, Slot, Value};
use std::rc::Rc;

pub fn register(table: &mut Table) {
    count::register(table);
    functional::register(table);
    keys::register(table);
    multisort::register(table);
    pointer::register(table);
    random::register(table);
    range::register(table);
    search::register(table);
    setops::register(table);
    slice::register(table);
    sort::register(table);
    stack::register(table);
}

/// Gives up the core's copy of a by-reference argument in the argument list
/// of this call. The variable then is the only owner of its array: changing it copies nothing, and references among its elements
/// stay references, as in PHP.
fn release_argument(args: &mut Args, index: usize) {
    args.values[index] = Value::Null;
}

/// The variable behind a by-reference array parameter. The argument check of
/// the core does not look at by-reference values, so the type is checked here.
fn array_variable(interp: &Interp, args: &mut Args, index: usize) -> Result<Cell> {
    let cell = args.cell(index);
    let value = cell.borrow().clone();
    if !matches!(value, Value::Array(_)) {
        let parameter = &args.function.params[index.min(args.function.params.len() - 1)];
        return Err(interp.type_error(format!(
            "{}(): Argument #{} (${}) must be of type array, {} given",
            args.function.name,
            index + 1,
            parameter.name,
            value.type_name()
        )));
    }
    release_argument(args, index);
    Ok(cell)
}

/// Moves the elements out of the array of a variable, leaving it empty.
fn take_entries(cell: &Cell) -> Vec<(Key, Slot)> {
    change_array(cell, Array::drain_entries).unwrap_or_default()
}

/// Changes the array held by `cell`, copying it first if it is shared.
fn change_array<T>(cell: &Cell, change: impl FnOnce(&mut Array) -> T) -> Option<T> {
    match &mut *cell.borrow_mut() {
        Value::Array(array) => Some(change(Rc::make_mut(array))),
        _ => None,
    }
}

/// Puts a new array into a variable.
fn assign(cell: &Cell, array: Array) {
    assign_moved(cell, array, |passed| passed);
}

/// Like `assign`, telling loops by reference over the old array where they are
/// in the new one, from the number of elements they have passed.
fn assign_moved(cell: &Cell, mut array: Array, moved: impl Fn(usize) -> usize) {
    if let Some(followers) = change_array(cell, |old| old.followers()) {
        array.take_over(followers, moved);
    }
    // The old value is dropped after the borrow ends: destructors may run.
    let old = cell.replace(Value::array(array));
    drop(old);
}

/// Calls a callback with values.
fn call(interp: &Interp, target: &Target, values: Vec<Value>) -> Result<Value> {
    interp.call_with_values(target, values.into_iter().map(Passed::value).collect())
}
