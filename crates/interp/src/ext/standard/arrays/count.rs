//! `count()` and `sizeof()`.
//!
//! Follows `ext/standard/array.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_syntax::ast::CastKind;
use blitz_runtime::{convert, Array, Value};

const COUNT_NORMAL: i64 = 0;
const COUNT_RECURSIVE: i64 = 1;

pub fn register(table: &mut Table) {
    table.add("count", count);
    table.add("sizeof", count);
}

fn count(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mode = args.int_or(1, COUNT_NORMAL);
    if mode != COUNT_NORMAL && mode != COUNT_RECURSIVE {
        return Err(interp.value_error(format!(
            "{}(): Argument #2 ($mode) must be either COUNT_NORMAL or COUNT_RECURSIVE",
            args.function.name
        )));
    }
    Ok(match args.get(0) {
        Value::Array(array) if mode == COUNT_NORMAL => Value::Int(array.len() as i64),
        Value::Array(array) => Value::Int(count_recursive(interp, &array, &mut Vec::new())?),
        Value::Object(object) => {
            if let Some(counted) = crate::ext::simplexml::counted(interp, &object) {
                return counted;
            }
            let size = interp.call_named_method(&object, "count", Vec::new())?;
            Value::Int(convert::to_int(&interp.cast(CastKind::Int, size)?))
        }
        // The argument check lets nothing else through.
        _ => Value::Int(0),
    })
}

/// Counts the elements of nested arrays too. An array that contains itself
/// (through a reference) is reported and counted as empty.
fn count_recursive(interp: &Interp, array: &Array, parents: &mut Vec<*const Array>) -> Result<i64> {
    if parents.contains(&(array as *const Array)) {
        interp.warning(format!("{}(): Recursion detected", "count"))?;
        return Ok(0);
    }
    interp.check_nesting(parents.len(), 64)?;
    parents.push(array);
    let mut total = array.len() as i64;
    for value in array.values() {
        if let Value::Array(inner) = value {
            total += count_recursive(interp, &inner, parents)?;
        }
    }
    parents.pop();
    Ok(total)
}
