//! `array_multisort`: sorts several arrays at once, as columns of a table.
//!
//! Ported from php-src `ext/standard/array.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::assign;
use super::compare::{SortKind, SORT_ASC, SORT_DESC, SORT_FLAG_CASE, SORT_REGULAR};
use super::zend_sort::zend_sort;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Cell, Key, Slot, Value};
use std::cmp::Ordering;
use std::rc::Rc;

pub fn register(table: &mut Table) {
    table.add("array_multisort", array_multisort);
}

/// One array argument with the flags that followed it.
struct Column {
    cell: Cell,
    array: Rc<Array>,
    descending: bool,
    kind: SortKind,
}

/// Each array may be followed by one order flag and one type flag.
fn columns(interp: &Interp, args: &mut Args) -> Result<Vec<Column>> {
    let mut columns: Vec<Column> = Vec::new();
    let (mut order_allowed, mut type_allowed) = (false, false);
    for index in 0..args.len() {
        // Only the first parameter has a name in messages.
        let argument = if index == 0 { "Argument #1 ($array)".to_string() } else { format!("Argument #{}", index + 1) };
        let cell = args.cell(index);
        let value = cell.borrow().clone();
        match value {
            Value::Array(array) => {
                columns.push(Column { cell, array, descending: false, kind: SortKind::Regular });
                (order_allowed, type_allowed) = (true, true);
            }
            Value::Int(flag) => {
                let allowed = match flag & !SORT_FLAG_CASE {
                    SORT_ASC | SORT_DESC => std::mem::replace(&mut order_allowed, false),
                    SORT_REGULAR | 1 | 2 | 5 | 6 => std::mem::replace(&mut type_allowed, false),
                    _ => {
                        return Err(interp.value_error(format!("array_multisort(): {argument} must be a valid sort flag")));
                    }
                };
                let Some(column) = columns.last_mut().filter(|_| allowed) else {
                    return Err(interp.type_error(format!(
                        "array_multisort(): {argument} must be an array or a sort flag that has not already been specified"
                    )));
                };
                match flag & !SORT_FLAG_CASE {
                    SORT_ASC => column.descending = false,
                    SORT_DESC => column.descending = true,
                    _ => column.kind = SortKind::from_flags(flag),
                }
            }
            _ => {
                return Err(interp.type_error(format!("array_multisort(): {argument} must be an array or a sort flag")));
            }
        }
    }
    Ok(columns)
}

fn array_multisort(interp: &Interp, args: &mut Args) -> Result<Value> {
    let columns = columns(interp, args)?;
    let rows = columns.first().map_or(0, |c| c.array.len());
    if columns.iter().any(|c| c.array.len() != rows) {
        return Err(interp.value_error("Array sizes are inconsistent"));
    }
    if rows == 0 {
        return Ok(Value::Bool(true));
    }
    let entries: Vec<Vec<(Key, Slot)>> = columns
        .iter()
        .map(|c| c.array.iter().map(|(k, s)| (k.clone(), s.clone())).collect())
        .collect();
    // Sort the row numbers: by the first column, ties by the next, and last by
    // the original position.
    let mut order: Vec<usize> = (0..rows).collect();
    zend_sort(&mut order, &mut |&a, &b| {
        for (column, cells) in columns.iter().zip(&entries) {
            let mut result = column.kind.compare(interp, &cells[a].1.get(), &cells[b].1.get())?;
            if column.descending {
                result = result.reverse();
            }
            if result != Ordering::Equal {
                return Ok(result);
            }
        }
        Ok(a.cmp(&b))
    })?;
    // String keys move with their values, integer keys are numbered anew.
    for (column, cells) in columns.iter().zip(&entries) {
        let mut sorted = Array::new();
        for &row in &order {
            let (key, slot) = &cells[row];
            super::stack::append_entry(&mut sorted, key, slot.clone(), false);
        }
        assign(&column.cell, sorted);
    }
    Ok(Value::Bool(true))
}
