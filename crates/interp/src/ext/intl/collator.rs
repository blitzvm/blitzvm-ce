//! `Collator` and the `collator_` functions.
//!
//! Ported from php-src `ext/intl/collator` (PHP 8.6).
//! Licence: Modified BSD License (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

use super::error::{check, failed, set_code};
use super::object::{construct, error_code, error_message, locale_name, target};
use super::add_methods;
use crate::builtin::{Args, Builtin, Handler, Table};
use crate::control::Result;
use crate::ext::standard::zend_sort;
use crate::interp::Interp;
use blitz_intl::collator::Collator;
use blitz_intl::{utf16, ILLEGAL_ARGUMENT_ERROR, INVALID_CHAR_FOUND};
use blitz_runtime::convert::to_float;
use blitz_runtime::numeric::{self, Number};
use blitz_runtime::{Array, Key, Slot, Value};
use indexmap::IndexMap;
use std::cmp::Ordering;
use std::rc::Rc;

const SHARED: [(&str, &str, Handler); 13] = [
    ("create", "collator_create", create),
    ("compare", "collator_compare", compare),
    ("sort", "collator_sort", |interp, args| sort(interp, args, true)),
    ("sortWithSortKeys", "collator_sort_with_sort_keys", sort_with_sort_keys),
    ("asort", "collator_asort", |interp, args| sort(interp, args, false)),
    ("getAttribute", "collator_get_attribute", get_attribute),
    ("setAttribute", "collator_set_attribute", set_attribute),
    ("getStrength", "collator_get_strength", get_strength),
    ("setStrength", "collator_set_strength", set_strength),
    ("getLocale", "collator_get_locale", get_locale),
    ("getErrorCode", "collator_get_error_code", error_code::<Collator>),
    ("getErrorMessage", "collator_get_error_message", error_message::<Collator>),
    ("getSortKey", "collator_get_sort_key", get_sort_key),
];

pub(super) fn register(table: &mut Table) {
    for (_, function, handler) in SHARED {
        table.add(function, handler);
    }
}

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_methods(table, "Collator", &SHARED.map(|(method, _, handler)| (method, handler)));
    add_methods(table, "Collator", &[("__construct", create)]);
}

fn create(interp: &Interp, args: &mut Args) -> Result<Value> {
    construct(interp, args, "Collator", |interp, args| {
        let locale = match locale_name(interp, &args.str(0)) {
            Ok(locale) => locale,
            Err(error) => return Ok(Err(error)),
        };
        Ok(match Collator::open_with_status(&locale) {
            (Ok(collator), status) => Ok((collator, status)),
            (Err(_), status) => Err((status, "unable to open ICU collator".to_string())),
        })
    })
}

fn compare(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (collator, first) = target::<Collator>(interp, args)?;
    let mut texts = [Vec::new(), Vec::new()];
    for (at, (text, which)) in texts.iter_mut().zip(["first", "second"]).enumerate() {
        match utf16(&args.str(first + at)) {
            Ok(units) => *text = units,
            Err(code) => {
                let message = format!("Error converting {which} argument to UTF-16");
                return failed(interp, args, Some(&collator.error), code, &message);
            }
        }
    }
    let [a, b] = texts;
    Ok(Value::Int(collator.value.compare(&a, &b) as i64))
}

/// What a string is to the regular comparison: a number if it reads as one.
fn number(value: &Value) -> Option<Value> {
    let Value::String(text) = value else { return None };
    numeric::parse(text).map(|number| match number {
        Number::Int(i) => Value::Int(i),
        Number::Float(f) => Value::Float(f),
    })
}

/// The comparisons of a sort by `Collator::SORT_*`. After a string that is not
/// UTF-8 they all answer "equal", and the sort is given up.
struct Comparison<'a> {
    interp: &'a Interp,
    collator: &'a Collator,
    flags: i64,
    failure: Option<&'static str>,
}

impl Comparison<'_> {
    fn order(&mut self, a: &Value, b: &Value) -> Result<Ordering> {
        if self.failure.is_some() {
            return Ok(Ordering::Equal);
        }
        match self.flags {
            // Strings, as numbers.
            2 => {
                let double = |value: &Value| match value {
                    Value::String(_) => number(value).map_or(0.0, |n| to_float(&n)),
                    other => to_float(other),
                };
                Ok(double(a).partial_cmp(&double(b)).unwrap_or(Ordering::Greater))
            }
            1 => self.collate(a, b),
            _ => self.regular(a, b),
        }
    }

    /// The UTF-16 of a value as a string.
    fn text(&mut self, value: &Value, message: &'static str) -> Result<Option<Vec<u16>>> {
        let units = utf16(&self.interp.to_string(value)?).ok();
        if units.is_none() {
            self.failure = Some(message);
        }
        Ok(units)
    }

    fn collate(&mut self, a: &Value, b: &Value) -> Result<Ordering> {
        const MESSAGE: &str = "Error converting string from UTF-8 to UTF-16";
        let Some(a) = self.text(a, MESSAGE)? else { return Ok(Ordering::Equal) };
        let Some(b) = self.text(b, MESSAGE)? else { return Ok(Ordering::Equal) };
        Ok(self.collator.compare(&a, &b))
    }

    /// Objects with `__toString` count as their strings. Two strings are
    /// collated unless both are numbers; all else is as PHP's `<=>`.
    fn regular(&mut self, a: &Value, b: &Value) -> Result<Ordering> {
        let mut values = [a.clone(), b.clone()];
        for value in &mut values {
            let Value::Object(object) = value else { continue };
            if self.interp.class_of(object).method(b"__tostring").is_none() {
                continue;
            }
            let text = self.interp.to_string(value)?;
            if utf16(&text).is_err() {
                self.failure = Some("Error converting object string from UTF-8 to UTF-16");
                return Ok(Ordering::Equal);
            }
            *value = Value::String(text);
        }
        let [a, b] = values;
        let (first, second) = (number(&a), number(&b));
        if matches!((&a, &b), (Value::String(_), Value::String(_))) && (first.is_none() || second.is_none()) {
            return self.collate(&a, &b);
        }
        let (a, b) = (first.unwrap_or(a), second.unwrap_or(b));
        Ok(self.interp.compare(&a, &b)?.unwrap_or(Ordering::Greater))
    }
}

fn sort(interp: &Interp, args: &mut Args, renumber: bool) -> Result<Value> {
    let (collator, first) = target::<Collator>(interp, args)?;
    let flags = args.int_or(first + 1, 0);
    let cell = args.cell(first);
    let Value::Array(array) = cell.borrow().clone() else { return Ok(Value::Bool(false)) };
    let mut entries: Vec<(Key, Value)> = array.iter().map(|(key, slot)| (key.clone(), slot.get())).collect();
    for (_, value) in &entries {
        if let Value::String(text) = value
            && let Err(code) = utf16(text)
        {
            let message = "Error converting hash from UTF-8 to UTF-16";
            check(interp, args, &collator.error, code, message)?;
            return Ok(Value::Bool(false));
        }
    }
    // As PHP's sort, which compares mixed values in no consistent order.
    let mut comparison = Comparison { interp, collator: &collator.value, flags, failure: None };
    zend_sort(&mut entries, &mut |a, b| comparison.order(&a.1, &b.1))?;
    if let Some(message) = comparison.failure {
        return failed(interp, args, Some(&collator.error), INVALID_CHAR_FOUND, message);
    }
    let mut out = Array::new();
    for (key, value) in entries {
        if renumber {
            out.push(value);
        } else {
            out.set(key, value);
        }
    }
    let old = cell.replace(Value::array(out));
    drop(old);
    Ok(Value::Bool(true))
}

fn sort_with_sort_keys(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (collator, first) = target::<Collator>(interp, args)?;
    let cell = args.cell(first);
    let Value::Array(array) = cell.borrow().clone() else { return Ok(Value::Bool(false)) };
    if array.is_empty() {
        return Ok(Value::Bool(true));
    }
    let mut keyed = Vec::with_capacity(array.len());
    for slot in array.iter().map(|(_, slot): (&Key, &Slot)| slot) {
        let value = slot.get();
        // What is no string sorts as an empty one.
        let text = match &value {
            Value::String(text) => match utf16(text) {
                Ok(units) => units,
                Err(code) => return failed(interp, args, Some(&collator.error), code, "Sort with sort keys failed"),
            },
            _ => Vec::new(),
        };
        keyed.push((collator.value.sort_key(&text), value));
    }
    zend_sort(&mut keyed, &mut |a, b| Ok(a.0.cmp(&b.0)))?;
    let old = cell.replace(Value::array(Array::from_values(keyed.into_iter().map(|(_, value)| value))));
    drop(old);
    Ok(Value::Bool(true))
}

fn get_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (collator, first) = target::<Collator>(interp, args)?;
    let (value, status) = collator.value.attribute(args.int(first) as i32);
    let fine = check(interp, args, &collator.error, status, "Error getting attribute value")?;
    Ok(if fine { Value::Int(value.into()) } else { Value::Bool(false) })
}

fn set_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (collator, first) = target::<Collator>(interp, args)?;
    let status = collator.value.set_attribute(args.int(first) as i32, args.int(first + 1) as i32);
    Ok(Value::Bool(check(interp, args, &collator.error, status, "Error setting attribute value")?))
}

fn get_strength(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(target::<Collator>(interp, args)?.0.value.strength().into()))
}

fn set_strength(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (collator, first) = target::<Collator>(interp, args)?;
    collator.value.set_strength(args.int(first) as i32);
    Ok(Value::Bool(true))
}

fn get_locale(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (collator, first) = target::<Collator>(interp, args)?;
    let (name, status) = collator.value.locale(args.int(first) as i32);
    let fine = check(interp, args, &collator.error, status, "Error getting locale by type")?;
    Ok(name.filter(|_| fine).map_or(Value::Bool(false), Value::str))
}

fn get_sort_key(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (collator, first) = target::<Collator>(interp, args)?;
    match utf16(&args.str(first)) {
        Ok(text) => Ok(Value::str(collator.value.sort_key(&text))),
        Err(code) => {
            set_code(interp, ILLEGAL_ARGUMENT_ERROR);
            failed(interp, args, Some(&collator.error), code, "Error converting first argument to UTF-16")
        }
    }
}
