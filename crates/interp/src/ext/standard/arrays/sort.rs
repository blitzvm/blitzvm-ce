//! `sort`, `rsort`, `asort`, `arsort`, `ksort`, `krsort`, `natsort`, `natcasesort`, `usort`, `uasort`, `uksort`. All are stable.
//!
//! Ported from php-src `ext/standard/array.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::compare::SortKind;
use super::zend_sort::zend_sort;
use super::{array_variable, assign};
use crate::builtin::{Args, Table};
use crate::call::callable::Target;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Key, Slot, Value};
use std::cmp::Ordering;

pub fn register(table: &mut Table) {
    table.add("sort", sort);
    table.add("rsort", rsort);
    table.add("asort", asort);
    table.add("arsort", arsort);
    table.add("ksort", ksort);
    table.add("krsort", krsort);
    table.add("natsort", natsort);
    table.add("natcasesort", natcasesort);
    table.add("usort", usort);
    table.add("uasort", uasort);
    table.add("uksort", uksort);
}

/// An element being sorted; `position` breaks ties so that equal elements
/// keep their order.
struct Item {
    position: usize,
    key: Key,
    slot: Slot,
}

/// Sorts the array in the first argument. `renumber` turns it into a list.
fn sort_variable(
    interp: &Interp,
    args: &mut Args,
    renumber: bool,
    compare: &mut dyn FnMut(&Key, &Value, &Key, &Value) -> Result<Ordering>,
) -> Result<Value> {
    let cell = array_variable(interp, args, 0)?;
    // A callback sees the array as it was until the sort is over.
    let Value::Array(array) = cell.borrow().clone() else {
        return Ok(Value::Bool(true));
    };
    let mut items: Vec<Item> = array
        .iter()
        .enumerate()
        .map(|(position, (key, slot))| Item { position, key: key.clone(), slot: slot.clone() })
        .collect();
    drop(array);
    // As PHP, a comparison that throws does not end the sort: the rest are
    // ties, and the array is left in the order reached.
    let mut thrown = None;
    zend_sort(&mut items, &mut |a, b| {
        let mut order = Ordering::Equal;
        if thrown.is_none() {
            match compare(&a.key, &a.slot.get(), &b.key, &b.slot.get()) {
                Ok(found) => order = found,
                Err(error) => thrown = Some(error),
            }
        }
        Ok(order.then(a.position.cmp(&b.position)))
    })?;
    let mut sorted = Array::new();
    for item in items {
        if renumber {
            sorted.push_slot(item.slot);
        } else {
            sorted.set_slot(item.key, item.slot);
        }
    }
    assign(&cell, sorted);
    match thrown {
        Some(error) => Err(error),
        None => Ok(Value::Bool(true)),
    }
}

fn by_value(interp: &Interp, args: &mut Args, renumber: bool, reverse: bool) -> Result<Value> {
    let kind = SortKind::from_flags(args.int_or(1, 0));
    sort_variable(interp, args, renumber, &mut |_, a, _, b| {
        let order = kind.compare(interp, a, b)?;
        Ok(if reverse { order.reverse() } else { order })
    })
}

fn by_key(interp: &Interp, args: &mut Args, reverse: bool) -> Result<Value> {
    let kind = SortKind::from_flags(args.int_or(1, 0));
    sort_variable(interp, args, false, &mut |a, _, b, _| {
        let order = kind.compare_keys(interp, a, b)?;
        Ok(if reverse { order.reverse() } else { order })
    })
}

fn sort(interp: &Interp, args: &mut Args) -> Result<Value> {
    by_value(interp, args, true, false)
}

fn rsort(interp: &Interp, args: &mut Args) -> Result<Value> {
    by_value(interp, args, true, true)
}

fn asort(interp: &Interp, args: &mut Args) -> Result<Value> {
    by_value(interp, args, false, false)
}

fn arsort(interp: &Interp, args: &mut Args) -> Result<Value> {
    by_value(interp, args, false, true)
}

fn ksort(interp: &Interp, args: &mut Args) -> Result<Value> {
    by_key(interp, args, false)
}

fn krsort(interp: &Interp, args: &mut Args) -> Result<Value> {
    by_key(interp, args, true)
}

fn natural(interp: &Interp, args: &mut Args, kind: SortKind) -> Result<Value> {
    sort_variable(interp, args, false, &mut |_, a, _, b| kind.compare(interp, a, b))
}

fn natsort(interp: &Interp, args: &mut Args) -> Result<Value> {
    natural(interp, args, SortKind::Natural)
}

fn natcasesort(interp: &Interp, args: &mut Args) -> Result<Value> {
    natural(interp, args, SortKind::NaturalCase)
}

/// A user's comparison function. Returning a bool (an old habit, "is a
/// greater than b?") is deprecated, and reported once per sort.
pub(super) struct UserCompare<'a> {
    pub interp: &'a Interp,
    pub callback: Target,
    /// The sorting function, for the deprecation message.
    pub function: String,
    pub reported: bool,
}

impl UserCompare<'_> {
    pub fn compare(&mut self, a: Value, b: Value) -> Result<Ordering> {
        let answer = super::call(self.interp, &self.callback, vec![a.clone(), b.clone()])?;
        if let Value::Bool(greater) = answer {
            if !self.reported {
                self.interp.deprecated(format!(
                    "{}(): Returning bool from comparison function is deprecated, return an integer less than, equal to, or greater than zero",
                    self.function
                ))?;
                self.reported = true;
            }
            if !greater {
                // "No" may mean smaller or equal: ask the other way round.
                let swapped = super::call(self.interp, &self.callback, vec![b, a])?;
                return Ok(convert::to_int(&swapped).cmp(&0).reverse());
            }
        }
        Ok(convert::to_int(&answer).cmp(&0))
    }
}

fn user_sort(interp: &Interp, args: &mut Args, renumber: bool, keys: bool) -> Result<Value> {
    let callback = interp.require_callable(&args.get(1))?;
    let mut user = UserCompare { interp, callback, function: args.function.name.clone(), reported: false };
    sort_variable(interp, args, renumber, &mut |a_key, a, b_key, b| {
        if keys {
            user.compare(a_key.to_value(), b_key.to_value())
        } else {
            user.compare(a.clone(), b.clone())
        }
    })
}

fn usort(interp: &Interp, args: &mut Args) -> Result<Value> {
    user_sort(interp, args, true, false)
}

fn uasort(interp: &Interp, args: &mut Args) -> Result<Value> {
    user_sort(interp, args, false, false)
}

fn uksort(interp: &Interp, args: &mut Args) -> Result<Value> {
    user_sort(interp, args, false, true)
}
