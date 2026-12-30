//! `idn_to_ascii` and `idn_to_utf8`.
//!
//! Ported from php-src `ext/intl/idn` (PHP 8.6).
//! Licence: Modified BSD License (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

use super::error::{failed, reset, set_code};
use super::argument_value;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

/// `INTL_IDNA_VARIANT_UTS46`.
const UTS46: i64 = 1;

pub(super) fn register(table: &mut Table) {
    table.add("idn_to_ascii", |interp, args| convert(interp, args, true));
    table.add("idn_to_utf8", |interp, args| convert(interp, args, false));
}

fn assign(args: &mut Args, index: usize, value: Value) {
    let old = args.cell(index).replace(value);
    drop(old);
}

fn convert(interp: &Interp, args: &mut Args, to_ascii: bool) -> Result<Value> {
    reset(interp);
    let domain = args.str(0);
    if domain.is_empty() {
        return Err(argument_value(interp, args, 0, "must not be empty"));
    }
    if domain.len() >= i32::MAX as usize {
        return Err(argument_value(interp, args, 0, "must be less than 2147483647 bytes"));
    }
    if args.int_or(2, UTS46) != UTS46 {
        return Err(argument_value(interp, args, 2, "must be INTL_IDNA_VARIANT_UTS46"));
    }
    let report = args.len() > 3;
    if report {
        assign(args, 3, Value::array(Array::new()));
    }
    let converted = blitz_intl::idn::convert(&domain, args.int_or(1, 0) as u32, to_ascii);
    let (converted, status) = match converted {
        Ok(converted) => converted,
        Err((status, opening)) => {
            set_code(interp, status);
            if status <= 0 {
                return Ok(Value::Bool(false));
            }
            let message = if opening { "failed to open UIDNA instance" } else { "failed to convert name" };
            return failed(interp, args, None, status, message);
        }
    };
    set_code(interp, status);
    if report {
        let mut info = Array::new();
        info.set_str("result", Value::str(converted.name.clone()));
        info.set_str("isTransitionalDifferent", converted.transitional_different);
        info.set_str("errors", i64::from(converted.errors));
        assign(args, 3, Value::array(info));
    }
    Ok(if converted.errors == 0 { Value::str(converted.name) } else { Value::Bool(false) })
}
