//! `array_sum()` and `array_product()`.
//!
//! Ported from php-src `ext/standard/array.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{numeric, Value};
use blitz_syntax::ast::BinaryOp;

pub fn register(table: &mut Table) {
    table.add("array_sum", array_sum);
    table.add("array_product", array_product);
}

/// Folds the elements with `+` or `*`. What the operator would reject is
/// reported with a warning instead: arrays and objects are skipped, a
/// non-numeric string counts as 0 and a resource as its number.
fn fold(interp: &Interp, args: &mut Args, op: BinaryOp, operation: &str, initial: i64) -> Result<Value> {
    let mut result = Value::Int(initial);
    for value in args.array(0).values() {
        #[cfg(feature = "gmp")]
        if let Some(number) = crate::ext::gmp::number(&value) {
            result = interp.arithmetic(op, result, number)?;
            continue;
        }
        let (operand, unsupported) = match &value {
            Value::Array(_) | Value::Object(_) => (None, true),
            Value::Resource(resource) => (Some(Value::Int(resource.id)), true),
            Value::String(s) if numeric::number_prefix(s).is_none() => (Some(Value::Int(0)), true),
            _ => (Some(value.clone()), false),
        };
        if let Some(operand) = operand {
            result = interp.arithmetic(op, result, operand)?;
        }
        if unsupported {
            interp.warning(format!(
                "{}(): {operation} is not supported on type {}",
                args.function.name,
                value.type_name()
            ))?;
        }
    }
    Ok(result)
}

fn array_sum(interp: &Interp, args: &mut Args) -> Result<Value> {
    fold(interp, args, BinaryOp::Add, "Addition", 0)
}

fn array_product(interp: &Interp, args: &mut Args) -> Result<Value> {
    fold(interp, args, BinaryOp::Multiply, "Multiplication", 1)
}
