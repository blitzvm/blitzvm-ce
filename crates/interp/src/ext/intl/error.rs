//! The errors of intl: a global one, one for each object, and the settings
//! that turn them into messages and exceptions. Follows ext/intl/intl_error.c.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::Status;
use blitz_runtime::Value;
use std::cell::RefCell;

#[derive(Default, Clone)]
pub struct Error {
    pub code: Status,
    /// The words that go before the code's name.
    pub message: Option<Vec<u8>>,
}

impl Error {
    pub fn full_message(&self) -> Vec<u8> {
        let name = blitz_intl::error_name(self.code).into_bytes();
        match &self.message {
            Some(message) => [message.as_slice(), b": ", &name].concat(),
            None => name,
        }
    }
}

/// The global error.
#[derive(Default)]
struct IntlState {
    error: RefCell<Error>,
}

/// Every function starts by forgetting the last error.
pub fn reset(interp: &Interp) {
    *interp.state::<IntlState>().error.borrow_mut() = Error::default();
}

/// Sets the global error, and that of the object if there is one; reports it
/// as the settings say.
pub fn fail(
    interp: &Interp,
    args: &Args,
    object: Option<&RefCell<Error>>,
    code: Status,
    message: &(impl AsRef<[u8]> + ?Sized),
) -> Result<()> {
    let prefixed = [args.function.name.as_bytes(), b"(): ", message.as_ref()].concat();
    let error = Error { code, message: Some(prefixed.clone()) };
    if let Some(object) = object {
        *object.borrow_mut() = error.clone();
    }
    *interp.state::<IntlState>().error.borrow_mut() = error;
    let level = interp.ini.get("intl.error_level").map_or(0, |v| blitz_runtime::convert::to_int(&Value::str(v)));
    if level != 0 {
        interp.diagnose(level, &prefixed)?;
    }
    if interp.ini.get_bool("intl.use_exceptions") {
        return Err(interp.throw_new("IntlException", prefixed));
    }
    Ok(())
}

/// Forgets an object's error, as its methods do when they start.
pub fn reset_object(interp: &Interp, object: &RefCell<Error>) {
    reset(interp);
    *object.borrow_mut() = Error::default();
}

/// What a call left: the global code is set, and a failure reported with
/// `message`. Whether it succeeded.
pub fn check(interp: &Interp, args: &Args, object: &RefCell<Error>, code: Status, message: &str) -> Result<bool> {
    interp.state::<IntlState>().error.borrow_mut().code = code;
    if code > 0 {
        fail(interp, args, Some(object), code, message)?;
        return Ok(false);
    }
    object.borrow_mut().code = code;
    Ok(true)
}

pub fn global_message(interp: &Interp) -> Vec<u8> {
    interp.state::<IntlState>().error.borrow().full_message()
}

pub fn code(interp: &Interp) -> Status {
    interp.state::<IntlState>().error.borrow().code
}

/// The global code, set without words.
pub fn set_code(interp: &Interp, code: Status) {
    interp.state::<IntlState>().error.borrow_mut().code = code;
}

/// `fail` for a function that then answers `false`.
pub fn failed(
    interp: &Interp,
    args: &Args,
    object: Option<&RefCell<Error>>,
    code: Status,
    message: &(impl AsRef<[u8]> + ?Sized),
) -> Result<Value> {
    fail(interp, args, object, code, message)?;
    Ok(Value::Bool(false))
}

pub(super) fn register(table: &mut Table) {
    table.add("intl_get_error_code", |interp, _| Ok(Value::Int(interp.state::<IntlState>().error.borrow().code.into())));
    table.add("intl_get_error_message", |interp, _| {
        Ok(Value::str(interp.state::<IntlState>().error.borrow().full_message()))
    });
    table.add("intl_is_failure", |_, args| Ok(Value::Bool(args.int(0) > 0)));
    table.add("intl_error_name", |_, args| {
        // One past the range of ICU's codes is as unknown as any other.
        let code = i32::try_from(args.int(0)).unwrap_or(i32::MAX);
        Ok(Value::str(blitz_intl::error_name(code)))
    });
}
