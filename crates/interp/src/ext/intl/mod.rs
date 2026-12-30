//! The intl extension on the system's ICU (`blitz-intl`).
//!
//! Behaviour and messages follow php-src ext/intl (BSD-3-Clause, The PHP Group
//! and Contributors; see THIRD_PARTY_NOTICES.md). The functions and the static
//! and object methods of one name share a handler.

mod collator;
mod date;
mod error;
mod grapheme;
mod idn;
mod locale;
mod message;
mod normalizer;
mod number;
mod object;
mod transliterator;
mod uchar;
mod breakiterator;
mod calendar;
mod iterator;
mod timezone;
mod formats;
mod converter;
mod resourcebundle;
mod spoofchecker;
pub(crate) use error::reset;

use crate::builtin::{declared, method, Args, Builtin, Handler, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::{Array, Object, Value};
use std::cmp::Ordering;
use indexmap::IndexMap;
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "intl",
    listed: true,
    functions: register,
    methods,
    prelude: include_str!("intl.php"),
    constants: include_str!("constants.tsv"),
    ini: &[("intl.default_locale", ""), ("intl.error_level", "0"), ("intl.use_exceptions", "0")],
    owns,
    start: |_| Ok(()),
    alter,
};

fn owns(name: &str) -> bool {
    ["intl_", "normalizer_", "grapheme_", "collator_", "numfmt_", "datefmt_", "locale_", "msgfmt_", "idn_", "transliterator_", "resourcebundle_", "intltz_", "intlcal_", "intlgregcal_"].iter().any(|prefix| name.starts_with(prefix))
}

fn alter(interp: &Interp, name: &str, value: &[u8]) -> Result<bool> {
    if name == "intl.error_level" && blitz_runtime::convert::to_int(&Value::str(value)) != 0 {
        interp.deprecated(
            "ini_set(): Using a value different than 0 for intl.error_level is deprecated, as the intl.error_level INI \
             setting is deprecated. Instead the intl.use_exceptions INI setting should be enabled to throw exceptions on \
             errors or intl_get_error_code()/intl_get_error_message() should be used to manually deal with errors",
        )?;
    }
    Ok(true)
}

/// `$object[$key]` on a `ResourceBundle`, which does not implement ArrayAccess.
pub fn has_dimensions(object: &Object) -> bool {
    resourcebundle::is_bundle(object)
}

pub fn read_dimension(interp: &Interp, object: &Object, key: &Value) -> Result<Option<Value>> {
    resourcebundle::dimension(interp, object, key)
}

fn register(table: &mut Table) {
    resourcebundle::register(table);
    error::register(table);
    collator::register(table);
    date::register(table);
    grapheme::register(table);
    idn::register(table);
    transliterator::register(table);
    locale::register(table);
    message::register(table);
    calendar::register(table);
    timezone::register(table);
    number::register(table);
    normalizer::register(table);
}

fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    collator::methods(table);
    date::methods(table);
    locale::methods(table);
    message::methods(table);
    transliterator::methods(table);
    uchar::methods(table);
    breakiterator::methods(table);
    calendar::methods(table);
    iterator::methods(table);
    timezone::methods(table);
    formats::methods(table);
    converter::methods(table);
    resourcebundle::methods(table);
    spoofchecker::methods(table);
    normalizer::methods(table);
    number::methods(table);
}

/// What `var_dump` shows of an object that hides ICU's.
pub(crate) fn debug_properties(interp: &Interp, object: &Object) -> Option<Array> {
    if let Some(shown) = breakiterator::debug_info(interp, object) {
        return Some(shown);
    }
    if let Some(held) = calendar::held(object) {
        return Some(calendar::debug_info(&held.value));
    }
    if timezone::is_a(interp, object, b"IntlCalendar") {
        let mut shown = Array::new();
        shown.set_str("valid", false);
        return Some(shown);
    }
    if let Some(zone) = timezone::held(object) {
        return Some(timezone::debug_info(&zone.value));
    }
    timezone::is_a(interp, object, b"IntlTimeZone").then(|| {
        let mut shown = Array::new();
        shown.set_str("valid", false);
        shown
    })
}

/// The objects intl compares by what is inside them.
pub(crate) fn compare(interp: &Interp, a: &Object, b: &Object) -> Result<Option<Option<Ordering>>> {
    if let Some(order) = breakiterator::order(a, b) {
        return Ok(Some(order));
    }
    timezone::order(interp, a, b)
}

/// The methods of a class.
fn add_methods(table: &mut IndexMap<String, Rc<Builtin>>, class: &str, methods: &[(&str, Handler)]) {
    for (method, handler) in methods {
        let name = format!("{class}::{method}");
        table.insert(name.clone(), Rc::new(declared(&name, *handler)));
    }
}

/// `setTimeZone`, whose C function takes any value and refuses it in words of
/// its own, though the class declares a type.
fn add_set_time_zone(table: &mut IndexMap<String, Rc<Builtin>>, class: &str, handler: Handler) {
    let name = format!("{class}::setTimeZone");
    table.insert(name.clone(), Rc::new(method(&name, "timezone:", 1, handler)));
}

/// `name(): Argument #n ($parameter) message`, counted from 0 here.
fn argument(args: &Args, index: usize, message: &str) -> String {
    let parameter = match args.function.params.get(index) {
        Some(parameter) if !parameter.variadic => format!(" (${})", parameter.name),
        _ => String::new(),
    };
    format!("{}(): Argument #{}{parameter} {message}", args.function.name, index + 1)
}

fn argument_value(interp: &Interp, args: &Args, index: usize, message: &str) -> crate::control::Unwind {
    interp.value_error(argument(args, index, message))
}
