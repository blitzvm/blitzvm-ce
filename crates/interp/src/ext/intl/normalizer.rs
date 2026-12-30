//! `Normalizer` and the `normalizer_` functions.

use super::error::{fail, failed, reset};
use super::{add_methods, argument_value};
use crate::builtin::{Args, Builtin, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::normalizer::{Form, Normalizer};
use blitz_intl::{utf16, utf8, ILLEGAL_ARGUMENT_ERROR};
use blitz_runtime::Value;
use indexmap::IndexMap;
use std::rc::Rc;

pub(super) fn register(table: &mut Table) {
    table.add("normalizer_normalize", normalize);
    table.add("normalizer_is_normalized", is_normalized);
    table.add("normalizer_get_raw_decomposition", get_raw_decomposition);
}

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_methods(
        table,
        "Normalizer",
        &[("normalize", normalize), ("isNormalized", is_normalized), ("getRawDecomposition", get_raw_decomposition)],
    );
}

/// The form an argument names, by the numbers of `Normalizer::FORM_*`.
fn form(number: i64) -> Option<Form> {
    Some(match number {
        4 => Form::D,
        8 => Form::Kd,
        16 => Form::C,
        32 => Form::Kc,
        48 => Form::KcCasefold,
        _ => return None,
    })
}

fn checked_form(interp: &Interp, args: &Args) -> Result<Form> {
    form(args.int_or(1, 16)).ok_or_else(|| argument_value(interp, args, 1, "must be a valid normalization form"))
}

fn normalize(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let form = checked_form(interp, args)?;
    // PHP holds the text and the result in UTF-16.
    interp.check_allocation(4 * args.str(0).len())?;
    let text = match utf16(&args.str(0)) {
        Ok(text) => text,
        Err(code) => return failed(interp, args, None, code, "Error converting input string to UTF-16"),
    };
    match Normalizer::new(form).and_then(|n| n.normalize(&text)).and_then(|text| utf8(&text)) {
        Ok(text) => Ok(Value::str(text)),
        Err(code) => failed(interp, args, None, code, "Error normalizing string"),
    }
}

fn is_normalized(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let form = checked_form(interp, args)?;
    let text = match utf16(&args.str(0)) {
        Ok(text) => text,
        Err(code) => return failed(interp, args, None, code, "Error converting string to UTF-16."),
    };
    match Normalizer::new(form).and_then(|n| n.is_normalized(&text)) {
        Ok(is) => Ok(Value::Bool(is)),
        Err(code) => failed(interp, args, None, code, "Error testing if string is the given normalization form."),
    }
}

fn get_raw_decomposition(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let normalizer = form(args.int_or(1, 16)).and_then(|form| Normalizer::new(form).ok());
    let text = args.str(0);
    // Exactly one code point.
    let decoded = std::str::from_utf8(&text);
    // One broken sequence reads as no code point.
    let broken = decoded.is_err_and(|e| e.valid_up_to() == 0 && e.error_len().unwrap_or(text.len()) == text.len());
    if broken {
        fail(interp, args, None, ILLEGAL_ARGUMENT_ERROR, "Code point out of range")?;
        return Ok(Value::Null);
    }
    let mut characters = decoded.unwrap_or_default().chars();
    let (Some(character), None) = (characters.next(), characters.next()) else {
        let message = "Input string must be exactly one UTF-8 encoded code point long.";
        fail(interp, args, None, ILLEGAL_ARGUMENT_ERROR, message)?;
        return Ok(Value::Null);
    };
    let mapping = normalizer.and_then(|n| n.raw_decomposition(u32::from(character)));
    Ok(mapping.and_then(|m| utf8(&m).ok()).map_or(Value::Null, Value::str))
}
