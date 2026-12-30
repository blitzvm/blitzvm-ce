//! `Transliterator` and the `transliterator_` functions.
//!
//! Ported from php-src `ext/intl/transliterator` (PHP 8.6).
//! Licence: Modified BSD License (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

use super::error::{failed, reset, set_code};
use super::message::syntax_error_text;
use super::object::{self, error_code, error_message, target, wrap};
use super::{add_methods, argument_value};
use crate::builtin::{Args, Builtin, Handler, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::translit::{self, Transliterator};
use blitz_intl::{utf16, utf8};
use blitz_runtime::{Array, Value};
use indexmap::IndexMap;
use std::rc::Rc;

const CLASS: &str = "Transliterator";

/// The ID of one made from rules.
const RULES_ID: &str = "RulesTransPHP";

const SHARED: [(&str, &str, Handler); 7] = [
    ("create", "transliterator_create", create),
    ("createFromRules", "transliterator_create_from_rules", create_from_rules),
    ("createInverse", "transliterator_create_inverse", create_inverse),
    ("listIDs", "transliterator_list_ids", list_ids),
    ("transliterate", "transliterator_transliterate", transliterate),
    ("getErrorCode", "transliterator_get_error_code", error_code::<Transliterator>),
    ("getErrorMessage", "transliterator_get_error_message", error_message::<Transliterator>),
];

pub(super) fn register(table: &mut Table) {
    for (_, function, handler) in SHARED {
        table.add(function, handler);
    }
}

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_methods(table, CLASS, &SHARED.map(|(method, _, handler)| (method, handler)));
    add_methods(table, CLASS, &[("__clone", |interp, args| {
        object::clone::<Transliterator>(interp, args, CLASS, Transliterator::duplicate)?;
        Ok(Value::Null)
    })]);
}

/// A new object, its `id` filled in.
fn object_of(interp: &Interp, transliterator: Transliterator) -> Result<Value> {
    let id = utf8(&transliterator.id()).unwrap_or_default();
    let value = wrap(interp, CLASS, transliterator, 0)?;
    if let Value::Object(object) = &value {
        object.props.borrow_mut().set_str("id", Value::str(id));
    }
    Ok(value)
}

fn direction(interp: &Interp, args: &Args, index: usize) -> Result<i32> {
    match args.int_or(index, 0) {
        direction @ 0..=1 => Ok(direction as i32),
        _ => {
            let message = "must be either Transliterator::FORWARD or Transliterator::REVERSE";
            Err(argument_value(interp, args, index, message))
        }
    }
}

/// The transliterator of an ID; `null`, with the global error set, if there is
/// none.
fn open(interp: &Interp, args: &Args, id: &[u8], direction: i32) -> Result<Option<Transliterator>> {
    let units = match utf16(id) {
        Ok(units) => units,
        Err(code) => {
            set_code(interp, code);
            failed(interp, args, None, code, "String conversion of id to UTF-16 failed")?;
            return Ok(None);
        }
    };
    match Transliterator::open(&units, direction, None) {
        Ok(transliterator) => Ok(Some(transliterator)),
        Err(error) => {
            let message = [b"unable to open ICU transliterator with id \"", id, b"\""].concat();
            set_code(interp, error.status);
            failed(interp, args, None, error.status, &message)?;
            Ok(None)
        }
    }
}

fn create(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let direction = direction(interp, args, 1)?;
    match open(interp, args, &args.str(0), direction)? {
        Some(transliterator) => object_of(interp, transliterator),
        None => Ok(Value::Null),
    }
}

fn create_from_rules(interp: &Interp, args: &mut Args) -> Result<Value> {
    // PHP's does not forget the last error.
    let direction = direction(interp, args, 1)?;
    let rules = match utf16(&args.str(0)) {
        Ok(rules) => rules,
        Err(code) => {
            failed(interp, args, None, code, "String conversion of rules to UTF-16 failed")?;
            return Ok(Value::Null);
        }
    };
    let id: Vec<u16> = RULES_ID.encode_utf16().collect();
    match Transliterator::open(&id, direction, Some(&rules)) {
        Ok(transliterator) => {
            set_code(interp, 0);
            object_of(interp, transliterator)
        }
        Err(error) => {
            let text = syntax_error_text(&error);
            let message = format!("unable to create ICU transliterator from rules ({text})");
            failed(interp, args, None, error.status, &message)?;
            Ok(Value::Null)
        }
    }
}

fn create_inverse(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (original, _) = target::<Transliterator>(interp, args)?;
    match original.value.inverse() {
        Ok(inverse) => object_of(interp, inverse),
        Err(code) => {
            failed(interp, args, Some(&original.error), code, "could not create inverse ICU transliterator")?;
            Ok(Value::Null)
        }
    }
}

fn list_ids(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    match translit::ids() {
        Ok(ids) => {
            let ids = ids.iter().map(|id| Value::str(utf8(id).unwrap_or_default()));
            Ok(Value::array(Array::from_values(ids)))
        }
        Err(code) => failed(interp, args, None, code, "Failed to obtain registered transliterators"),
    }
}

fn transliterate(interp: &Interp, args: &mut Args) -> Result<Value> {
    // The function also takes an ID in place of an object.
    let by_id = args.this.is_none() && args.object(0).is_none();
    let made;
    let (given, first) = if by_id {
        reset(interp);
        let id = args.str(0).to_vec();
        let Some(transliterator) = open(interp, args, &id, 0)? else {
            let shown = super::error::global_message(interp);
            let message = [b"transliterator_transliterate(): Could not create transliterator with ID \"", &id[..],
                b"\" (", &shown, b")"].concat();
            interp.warning(message)?;
            return Ok(Value::Bool(false));
        };
        made = Some(transliterator);
        (None, 1)
    } else {
        made = None;
        let (instance, first) = target::<Transliterator>(interp, args)?;
        (Some(instance), first)
    };
    let (string, start, end) = (args.str(first), args.int_or(first + 1, 0), args.int_or(first + 2, -1));
    if end < -1 {
        return Err(argument_value(interp, args, first + 2, "must be greater than or equal to -1"));
    }
    if start < 0 {
        return Err(argument_value(interp, args, first + 1, "must be greater than or equal to 0"));
    }
    if end != -1 && start > end {
        let message = format!("must be less than or equal to argument #{} ($end)", first + 3);
        return Err(argument_value(interp, args, first + 1, &message));
    }
    let error = given.as_ref().map(|instance| &instance.error);
    let Some(transliterator) = given.as_ref().map(|instance| &instance.value).or(made.as_ref()) else {
        return Ok(Value::Bool(false));
    };
    let text = match utf16(&string) {
        Ok(text) => text,
        Err(code) => return failed(interp, args, error, code, "String conversion of string to UTF-16 failed"),
    };
    let length = text.len() as i64;
    if start > length || end > length {
        let message = format!(
            "Neither \"start\" nor the \"end\" arguments can exceed the number of UTF-16 code units (in this case, \
             {length})"
        );
        return failed(interp, args, error, blitz_intl::ILLEGAL_ARGUMENT_ERROR, &message);
    }
    let end = usize::try_from(end).unwrap_or(text.len());
    match transliterator.transliterate(&text, start as usize, end).and_then(|out| utf8(&out)) {
        Ok(out) => Ok(Value::str(out)),
        Err(code) => failed(interp, args, error, code, "transliteration failed"),
    }
}
