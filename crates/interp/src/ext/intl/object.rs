//! What the classes of intl have alike: their objects, how they are made and
//! their errors.

use super::error::{fail, reset, reset_object, set_code, Error};
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::Status;
use blitz_runtime::{Object, Value};
use std::cell::RefCell;
use std::ffi::CString;
use std::rc::Rc;

/// The inside of an object.
pub struct Instance<T> {
    pub error: RefCell<Error>,
    pub value: T,
}

fn unconstructed(class: &[u8]) -> String {
    format!("Found unconstructed {}", String::from_utf8_lossy(class))
}

/// The object a method or its function works on, and where its other
/// arguments start. A method starts by forgetting the last errors.
pub fn target<T: 'static>(interp: &Interp, args: &Args) -> Result<(Rc<Instance<T>>, usize)> {
    let (object, first) = match &args.this {
        Some(this) => (Some(this.clone()), 0),
        None => (args.object(0), 1),
    };
    let Some(instance) = object.as_ref().and_then(|object| object.internal::<Instance<T>>()) else {
        let class = object.as_ref().map(|object| interp.class_of(object).name.clone()).unwrap_or_default();
        let collator = object.is_some_and(|object| interp.instance_of_name(interp.class_of(&object).id, b"Collator"));
        let message = if collator { "Object not initialized".to_string() } else { unconstructed(&class) };
        return Err(interp.error(message));
    };
    reset_object(interp, &instance.error);
    Ok((instance, first))
}

/// `getErrorCode` and its function.
pub fn error_code<T: 'static>(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(raw::<T>(interp, args)?.error.borrow().code.into()))
}

pub fn error_message<T: 'static>(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(raw::<T>(interp, args)?.error.borrow().full_message()))
}

/// `__clone`: the copy still has the inside of the original, and gets one of
/// its own.
pub fn clone<T: 'static>(interp: &Interp, args: &mut Args, class: &str, copy: fn(&T) -> Option<T>) -> Result<Value> {
    if let Some(object) = args.this.clone() {
        let Some(source) = object.internal::<Instance<T>>() else {
            return Err(interp.error(format!("Cannot clone uninitialized {class}")));
        };
        let Some(value) = copy(&source.value) else {
            return Err(interp.error(format!("Failed to clone {class}")));
        };
        put(&object, value, source.error.borrow().code);
    }
    Ok(Value::Null)
}

/// The object whose error is asked for: only the global one is forgotten.
fn raw<T: 'static>(interp: &Interp, args: &Args) -> Result<Rc<Instance<T>>> {
    reset(interp);
    let object = args.this.clone().or_else(|| args.object(0));
    object.and_then(|object| object.internal::<Instance<T>>()).ok_or_else(|| interp.error("Object not initialized"))
}

/// A new object of `class` with `value` inside.
pub fn wrap<T: 'static>(interp: &Interp, class: &str, value: T, status: Status) -> Result<Value> {
    let class = interp.require_class(class.as_bytes())?;
    let object = interp.instantiate(&class)?;
    put(&object, value, status);
    Ok(Value::Object(object))
}

fn put<T: 'static>(object: &Object, value: T, status: Status) {
    let error = RefCell::new(Error { code: status, message: None });
    object.set_internal(Rc::new(Instance { error, value }));
}

/// A constructor, or a function that does the same and answers `null` for a
/// failure. `build` gives the value and the status, or a status and words.
pub fn construct<T: 'static>(
    interp: &Interp,
    args: &mut Args,
    class: &str,
    build: impl FnOnce(&Interp, &Args) -> Result<std::result::Result<(T, Status), (Status, String)>>,
) -> Result<Value> {
    reset(interp);
    let constructing = args.function.name.ends_with("::__construct");
    let this = args.this.clone().filter(|_| constructing);
    // PHP's MessageFormatter may be constructed again.
    let again = class == "MessageFormatter";
    if !again && this.as_ref().is_some_and(|object| object.internal::<Instance<T>>().is_some()) {
        if class == "IntlDateFormatter" {
            let message = format!("{}(): cannot call constructor twice", args.function.name);
            return Err(interp.throw_new("IntlException", message));
        }
        return Err(interp.error(format!("{class} object is already constructed")));
    }
    match build(interp, args)? {
        Ok((value, status)) => {
            set_code(interp, status);
            match this {
                Some(object) => {
                    put(&object, value, status);
                    Ok(Value::Null)
                }
                None => wrap(interp, class, value, status),
            }
        }
        // A constructor always throws.
        Err((status, message)) => {
            fail(interp, args, None, status, &message)?;
            if constructing {
                let message = format!("{}(): {message}", args.function.name);
                return Err(interp.throw_new("IntlException", message));
            }
            Ok(Value::Null)
        }
    }
}

/// The locale in effect when none is named.
pub fn default_locale(interp: &Interp) -> Vec<u8> {
    match interp.ini.get("intl.default_locale") {
        Some(locale) if !locale.is_empty() => locale,
        _ => blitz_intl::default_locale(),
    }
}

/// A locale argument, the default one for an empty string. Names longer than
/// ICU takes are refused.
pub fn locale_name(interp: &Interp, name: &[u8]) -> std::result::Result<CString, (Status, String)> {
    const MAX: usize = 156;
    if name.len() > MAX {
        let message = format!("Locale string too long, should be no longer than {MAX} characters");
        return Err((blitz_intl::ILLEGAL_ARGUMENT_ERROR, message));
    }
    let name = if name.is_empty() { default_locale(interp) } else { name.to_vec() };
    let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    Ok(CString::new(&name[..end]).unwrap_or_default())
}
