//! Arithmetic on C pointers (`zend_ffi_cdata_do_operation`).
//!
//! Follows php-src ext/ffi/ffi.c (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

use super::data::{self, Data, load_pointer};
use super::types::{self, Kind, Type};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
use blitz_syntax::ast::BinaryOp;

/// The element type and the address a pointer or an array stands for.
fn base(interp: &Interp, data: &Data) -> Result<Option<(Type, usize)>> {
    Ok(match &data.type_.kind {
        Kind::Pointer(to) => Some((to.clone(), load_pointer(data.live(interp)?))),
        Kind::Array { of, .. } => Some((of.clone(), data.live(interp)?)),
        _ => None,
    })
}

/// `pointer + n`, `n + pointer`, `pointer - n` and `pointer - pointer`;
/// `None` leaves the operator to the other types.
pub fn operate(interp: &Interp, op: BinaryOp, a: &Value, b: &Value) -> Result<Option<Value>> {
    use BinaryOp::*;
    // `zend_fake_compare_objects`.
    if matches!(op, Equal | NotEqual | Less | LessOrEqual | Greater | GreaterOrEqual)
        && (super::objects::is_instance(a) || super::objects::is_instance(b))
    {
        return Err(data::error(interp, "Cannot compare FFI objects"));
    }
    if !matches!(op, BinaryOp::Add | BinaryOp::Subtract) {
        return Ok(None);
    }
    let (left, right) = (data::of(a), data::of(b));
    let (data, offset) = match (&left, &right, a, b) {
        (Some(x), Some(y), ..) if op == BinaryOp::Subtract => {
            let (Some((of, from)), Some((other, to))) = (base(interp, x)?, base(interp, y)?) else {
                return Ok(None);
            };
            if !types::compatible(&of, &other) || of.size() == 0 {
                return Ok(None);
            }
            return Ok(Some(Value::Int((from as i64).wrapping_sub(to as i64) / of.size() as i64)));
        }
        (Some(data), None, _, Value::Int(n)) => {
            (data, if op == BinaryOp::Add { *n } else { n.wrapping_neg() })
        }
        (None, Some(data), Value::Int(n), _) if op == BinaryOp::Add => (data, *n),
        _ => return Ok(None),
    };
    let Some((of, address)) = base(interp, data)? else { return Ok(None) };
    let moved = address.wrapping_add((offset as usize).wrapping_mul(of.size()));
    let mut pointer = Data::pointer(types::pointer(of), moved);
    pointer.keep = data.keep.clone();
    pointer.keep.extend(data.block.clone());
    data::object(interp, pointer).map(Some)
}
