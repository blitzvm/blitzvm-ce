//! `ResourceBundle` and the `resourcebundle_` functions.
//!
//! Ported from php-src `ext/intl/resourcebundle` (PHP 8.6).
//! Licence: Modified BSD License (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

use super::error::{failed, reset, set_code};
use super::object::{self, default_locale, error_code, error_message, target, wrap, Instance};
use super::{add_methods, argument_value};
use crate::builtin::{Args, Builtin, Handler, Table, method};
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::resource::{self, Bundle, Resource};
use blitz_intl::{utf8, Status, ILLEGAL_ARGUMENT_ERROR, ZERO_ERROR};
use blitz_runtime::{Array, Object, Value};
use indexmap::IndexMap;
use std::ffi::CString;
use std::rc::Rc;

const CLASS: &str = "ResourceBundle";

/// The longest path of a bundle's name.
const MAX_NAME: usize = 4096;

const USING_FALLBACK_WARNING: Status = -128;
const USING_DEFAULT_WARNING: Status = -127;

type This = Rc<Instance<Bundle>>;

const SHARED: [(&str, &str, Handler); 6] = [
    ("create", "resourcebundle_create", construct),
    ("get", "resourcebundle_get", get),
    ("count", "resourcebundle_count", count),
    ("getLocales", "resourcebundle_locales", locales),
    ("getErrorCode", "resourcebundle_get_error_code", error_code::<Bundle>),
    ("getErrorMessage", "resourcebundle_get_error_message", error_message::<Bundle>),
];

pub(super) fn register(table: &mut Table) {
    for (_, function, handler) in SHARED {
        table.add(function, handler);
    }
}

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_methods(table, CLASS, &SHARED.map(|(method, _, handler)| (method, handler)));
    add_methods(table, CLASS, &[("__construct", construct), ("__entry", entry)]);
}

/// The text up to its first NUL, as C reads it.
fn terminated(text: &[u8]) -> CString {
    let end = text.iter().position(|&byte| byte == 0).unwrap_or(text.len());
    CString::new(&text[..end]).unwrap_or_default()
}

fn optional_name(interp: &Interp, args: &Args, index: usize, name: &[u8]) -> Result<Option<CString>> {
    if name.len() >= MAX_NAME {
        return Err(argument_value(interp, args, index, "is too long"));
    }
    Ok(Some(terminated(name)))
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let locale = match args.non_null(0) {
        Some(_) => args.str(0).to_vec(),
        None => default_locale(interp),
    };
    let name = match args.non_null(1) {
        Some(_) => optional_name(interp, args, 1, &args.str(1))?,
        None => None,
    };
    let fallback = args.len() < 3 || args.bool(2);
    object::construct(interp, args, CLASS, |_, _| {
        const MAX_LOCALE: usize = 156;
        if locale.len() > MAX_LOCALE {
            let message = format!("Locale string too long, should be no longer than {MAX_LOCALE} characters");
            return Ok(Err((ILLEGAL_ARGUMENT_ERROR, message)));
        }
        let locale = terminated(&locale);
        let (bundle, status) = Bundle::open(name.as_deref(), &locale, !fallback);
        let Some(bundle) = bundle else {
            return Ok(Err((status, "Cannot load libICU resource bundle".to_string())));
        };
        if !fallback && matches!(status, USING_FALLBACK_WARNING | USING_DEFAULT_WARNING) {
            let message = format!(
                "Cannot load libICU resource '{}' without fallback from {} to {}",
                name.as_deref().map_or("(default data)".into(), |name| name.to_string_lossy()),
                locale.to_string_lossy(),
                String::from_utf8_lossy(&bundle.actual_locale())
            );
            return Ok(Err((status, message)));
        }
        Ok(Ok((bundle, status)))
    })
}

/// The PHP value of a resource that has been loaded with `status`.
fn value(interp: &Interp, args: &Args, this: &This, child: Bundle, status: Status) -> Result<Value> {
    let (resource, status) = child.resource(status);
    if matches!(resource, Resource::Bundle) {
        set_code(interp, ZERO_ERROR);
        this.error.replace(Default::default());
        return wrap(interp, CLASS, child, ZERO_ERROR);
    }
    set_code(interp, status);
    this.error.borrow_mut().code = status;
    let fail = |status, message| failed(interp, args, Some(&this.error), status, message);
    Ok(match resource {
        _ if status > ZERO_ERROR => return fail(status, "Failed to retrieve resource value"),
        Resource::String(units) => match utf8(&units) {
            // As in PHP, the conversion's status takes the place of the
            // loading's.
            Ok(bytes) => {
                set_code(interp, ZERO_ERROR);
                this.error.borrow_mut().code = ZERO_ERROR;
                Value::str(bytes)
            }
            Err(status) => return fail(status, "Failed to convert string"),
        },
        Resource::Binary(bytes) => Value::str(bytes),
        Resource::Int(number) => Value::Int(number.into()),
        Resource::Ints(numbers) => {
            Value::array(Array::from_values(numbers.into_iter().map(|number| Value::Int(number.into()))))
        }
        Resource::Bundle => Value::Null,
    })
}

/// Which element is asked for.
enum Index {
    Key(Vec<u8>),
    Number(i64),
}

/// The element of a bundle; `argument` is where the index was given.
fn fetch(
    interp: &Interp,
    args: &Args,
    this: &This,
    index: Index,
    fallback: bool,
    argument: usize,
) -> Result<Value> {
    let ((child, status), shown) = match &index {
        Index::Key(key) if key.is_empty() => {
            return Err(argument_value(interp, args, argument, "must not be empty"));
        }
        Index::Key(key) => {
            let key = terminated(key);
            (this.value.by_key(&key), format!("'{}'", key.to_string_lossy()))
        }
        Index::Number(number) => {
            let Ok(number) = i32::try_from(*number) else {
                let range = format!("index must be between {} and {}", i32::MIN, i32::MAX);
                return Err(argument_value(interp, args, argument, &range));
            };
            (this.value.by_index(number), number.to_string())
        }
    };
    set_code(interp, status);
    this.error.borrow_mut().code = status;
    let Some(child) = child else {
        let message = format!("Cannot load resource element {shown}");
        failed(interp, args, Some(&this.error), status, &message)?;
        return Ok(Value::Null);
    };
    if !fallback && matches!(status, USING_FALLBACK_WARNING | USING_DEFAULT_WARNING) {
        let locale = this.value.actual_locale();
        let locale = String::from_utf8_lossy(&locale);
        let message = format!("Cannot load element {shown} without fallback to {locale}");
        failed(interp, args, Some(&this.error), status, &message)?;
        return Ok(Value::Null);
    }
    value(interp, args, this, child, status)
}

/// An argument that is an index into a bundle.
fn index_of(value: Value) -> Index {
    match value {
        Value::String(key) => Index::Key(key.to_vec()),
        number => Index::Number(blitz_runtime::convert::to_int(&number)),
    }
}

fn get(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (this, first) = target::<Bundle>(interp, args)?;
    reset(interp);
    let fallback = args.len() <= first + 1 || args.bool(first + 1);
    fetch(interp, args, &this, index_of(args.get(first)), fallback, first)
}

pub(super) fn is_bundle(object: &Object) -> bool {
    object.internal::<Instance<Bundle>>().is_some()
}

/// `$bundle[$key]`: `None` if the object is no bundle.
pub(super) fn dimension(interp: &Interp, object: &Object, key: &Value) -> Result<Option<Value>> {
    let Some(this) = object.internal::<Instance<Bundle>>() else {
        return Ok(None);
    };
    // No function is named where `get` would name its argument.
    match key {
        Value::String(text) if text.is_empty() => return Err(interp.value_error("Offset must not be empty".to_string())),
        Value::Int(number) if i32::try_from(*number).is_err() => {
            let message = format!("Index must be between {} and {}", i32::MIN, i32::MAX);
            return Err(interp.value_error(message));
        }
        _ => {}
    }
    if !matches!(key, Value::Int(_) | Value::String(_)) {
        let message = format!("Cannot access offset of type {} on ResourceBundle", key.type_name());
        return Err(interp.type_error(message));
    }
    reset(interp);
    // A failure is told in the name of the function that is running, as
    // `get_active_function_name` gives it.
    let running = interp.stack.borrow().last().map_or_else(
        || "main".to_string(),
        |entry| String::from_utf8_lossy(&entry.function).into_owned(),
    );
    let args = Args::none(Rc::new(method(&running, "", 0, get)));
    fetch(interp, &args, &this, index_of(key.clone()), true, 0).map(Some)
}

fn count(interp: &Interp, args: &mut Args) -> Result<Value> {
    // Counting keeps the object's error.
    reset(interp);
    let object = args.this.clone().or_else(|| args.object(0));
    let Some(this) = object.and_then(|object| object.internal::<Instance<Bundle>>()) else {
        return Err(interp.error("Found unconstructed ResourceBundle"));
    };
    Ok(Value::Int(this.value.len().into()))
}

/// The key and the value at a position, for `getIterator`; `null` past the
/// last.
fn entry(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(this) = args.this.as_ref().and_then(|object| object.internal::<Instance<Bundle>>()) else {
        return Ok(Value::Null);
    };
    let position = args.int(0);
    if position >= i64::from(this.value.len()) {
        return Ok(Value::Null);
    }
    let (child, _) = this.value.by_index(position as i32);
    let Some(child) = child else {
        return Ok(Value::Null);
    };
    let key = if this.value.is_table() { Value::str(child.key()) } else { Value::Int(position) };
    let item = value(interp, args, &this, child, ZERO_ERROR)?;
    Ok(Value::array(Array::from_values([key, item])))
}

fn locales(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let name = args.str(0);
    let name = match name.is_empty() {
        true => None,
        false => optional_name(interp, args, 0, &name)?,
    };
    match resource::locales(name.as_deref()) {
        Ok(locales) => Ok(Value::array(Array::from_values(locales.into_iter().map(Value::str)))),
        Err(status) => {
            set_code(interp, status);
            failed(interp, args, None, status, "Cannot fetch locales list")
        }
    }
}
