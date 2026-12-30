//! The user save handler: the calls of what `session_set_save_handler` was
//! given.
//
// A close port of `ext/session/mod_user.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Author: Sascha Schumann.

use super::{random_id, warn, Session};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{Str, Value};
use std::cell::{Cell as Flag, RefCell};

pub(super) const OPEN: usize = 0;
pub(super) const CLOSE: usize = 1;
pub(super) const READ: usize = 2;
pub(super) const WRITE: usize = 3;
pub(super) const DESTROY: usize = 4;
pub(super) const GC: usize = 5;
pub(super) const CREATE_SID: usize = 6;
pub(super) const VALIDATE_SID: usize = 7;
pub(super) const UPDATE_TIMESTAMP: usize = 8;

#[derive(Default)]
pub(super) struct User {
    handlers: RefCell<[Option<Value>; 9]>,
    /// Between a call of `open` and one of `close`.
    open: Flag<bool>,
    /// Whether `SessionHandler::open` opened the handler below.
    pub parent_open: Flag<bool>,
    pub in_handler: Flag<bool>,
}

impl User {
    pub fn set(&self, handlers: [Option<Value>; 9]) {
        let old = self.handlers.replace(handlers);
        drop(old);
    }

    pub fn has(&self, which: usize) -> bool {
        self.handlers.borrow()[which].is_some()
    }

    pub fn get(&self, which: usize) -> Value {
        self.handlers.borrow()[which].clone().unwrap_or_default()
    }

    pub fn is_open(&self) -> bool {
        self.open.get()
    }

    pub fn reset(&self) {
        self.parent_open.set(false);
        self.in_handler.set(false);
    }

    pub fn release(&self) {
        self.set(Default::default());
    }

    /// The name of the `write` or `update_timestamp` handler, for a message.
    pub fn callable_name(&self, interp: &Interp, which: &str) -> Result<String> {
        let handler = self.get(if which == "write" { WRITE } else { UPDATE_TIMESTAMP });
        // A method is named by the object's class, not the one declaring it.
        if let Value::Array(pair) = &handler
            && let (Some(Value::Object(object)), Some(Value::String(method))) = (pair.get(&0.into()), pair.get(&1.into()))
        {
            let class = interp.class_of(&object).name_str();
            return Ok(format!("{class}::{}", String::from_utf8_lossy(&method)));
        }
        let target = interp.require_callable(&handler)?;
        Ok(interp.target_name(&target))
    }
}

/// Calls one handler. `None` if a handler is running already.
fn call(interp: &Interp, at: &str, which: usize, args: Vec<Value>) -> Result<Option<Value>> {
    let session = interp.state::<Session>();
    let user = &session.user;
    if user.in_handler.get() {
        user.in_handler.set(false);
        warn(interp, at, "Cannot call session save handler in a recursive manner")?;
        return Ok(None);
    }
    let outside_script = interp.line.get() == 0;
    user.in_handler.set(true);
    let result = interp.call_value(&user.get(which), args);
    // At the end of the request, what nothing can catch ends PHP's call of the
    // handler where it is: the next one counts as recursive.
    if outside_script && matches!(result, Err(Unwind::Throw(_))) {
        return result.map(Some);
    }
    user.in_handler.set(false);
    // PHP calls no handler while an exception is pending, `close` included.
    if result.is_err() {
        user.open.set(false);
    }
    result.map(Some)
}

/// What a handler that answers yes or no returned.
fn succeeded(interp: &Interp, at: &str, returned: Option<Value>) -> Result<bool> {
    let Some(value) = returned else {
        return Ok(false);
    };
    match value {
        Value::Bool(answer) => Ok(answer),
        // What PHP 5 handlers returned.
        Value::Int(number @ (-1 | 0)) => {
            interp.deprecated(format!("{at}: Session callback must have a return value of type bool, int returned"))?;
            Ok(number == 0)
        }
        other => Err(interp.type_error(format!(
            "Session callback must have a return value of type bool, {} returned",
            match &other {
                Value::Object(object) => interp.class_of(object).name_str(),
                _ => other.type_name(),
            }
        ))),
    }
}

fn answer(interp: &Interp, at: &str, which: usize, args: Vec<Value>) -> Result<bool> {
    let returned = call(interp, at, which, args)?;
    succeeded(interp, at, returned)
}

pub(super) fn open(interp: &Interp, path: &[u8], name: &[u8]) -> Result<bool> {
    let session = interp.state::<Session>();
    let args = vec![Value::str(path.to_vec()), Value::str(name.to_vec())];
    let returned = call(interp, "session_start()", OPEN, args)?;
    session.user.open.set(true);
    succeeded(interp, "session_start()", returned)
}

pub(super) fn close(interp: &Interp, at: &str) -> Result<bool> {
    let session = interp.state::<Session>();
    if !session.user.is_open() {
        return Ok(true);
    }
    let returned = call(interp, at, CLOSE, Vec::new());
    session.user.open.set(false);
    succeeded(interp, at, returned?)
}

pub(super) fn read(interp: &Interp, at: &str, id: &Str) -> Result<Option<Str>> {
    Ok(match call(interp, at, READ, vec![Value::String(id.clone())])? {
        Some(Value::String(data)) => Some(data),
        _ => None,
    })
}

pub(super) fn write(interp: &Interp, at: &str, id: &Str, data: &Str) -> Result<bool> {
    answer(interp, at, WRITE, vec![Value::String(id.clone()), Value::String(data.clone())])
}

pub(super) fn destroy(interp: &Interp, at: &str, id: &Str) -> Result<bool> {
    answer(interp, at, DESTROY, vec![Value::String(id.clone())])
}

pub(super) fn gc(interp: &Interp, at: &str, lifetime: i64) -> Result<i64> {
    Ok(match call(interp, at, GC, vec![Value::Int(lifetime)])? {
        Some(Value::Int(removed)) => removed,
        Some(Value::Bool(true)) => 1,
        _ => -1,
    })
}

pub(super) fn create_sid(interp: &Interp, at: &str) -> Result<Option<Str>> {
    if !interp.state::<Session>().user.has(CREATE_SID) {
        return Ok(Some(random_id(interp)));
    }
    match call(interp, at, CREATE_SID, Vec::new())? {
        Some(Value::String(id)) => Ok(Some(id)),
        Some(other) => {
            let given = match &other {
                Value::Bool(_) => "bool".to_string(),
                Value::Object(object) => interp.class_of(object).name_str(),
                _ => other.type_name(),
            };
            // An exception from the value's destructor takes precedence.
            drop(other);
            interp.run_destructors()?;
            Err(interp.type_error(format!("Session id must be of type string, {given} given")))
        }
        None => Ok(None),
    }
}

pub(super) fn validate_sid(interp: &Interp, at: &str, id: &Str) -> Result<bool> {
    if !interp.state::<Session>().user.has(VALIDATE_SID) {
        return Ok(true);
    }
    answer(interp, at, VALIDATE_SID, vec![Value::String(id.clone())])
}

pub(super) fn update_timestamp(interp: &Interp, at: &str, id: &Str, data: &Str) -> Result<bool> {
    let which = if interp.state::<Session>().user.has(UPDATE_TIMESTAMP) { UPDATE_TIMESTAMP } else { WRITE };
    answer(interp, at, which, vec![Value::String(id.clone()), Value::String(data.clone())])
}
