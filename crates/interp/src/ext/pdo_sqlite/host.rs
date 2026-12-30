//! The PHP functions SQL calls back into.
//
// A close port of `ext/pdo_sqlite/sqlite_driver.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Wez Furlong.

use super::{Callback, Database};
use crate::call::callable::Target;
use crate::call::{Passed, PassedValue};
use crate::control::{Result, Unwind};
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_runtime::{convert, Value};
use blitz_sqlite::{self as sqlite, Failed};
use std::any::Any;
use std::cell::RefCell;

/// The action code of `ATTACH`, as the authorizer sees it.
const ATTACH: i32 = 24;

struct Calls<'a> {
    interp: &'a Interp,
    database: &'a Database,
    /// What a callback threw; nothing more is called after it.
    thrown: RefCell<Option<Unwind>>,
}

/// Runs an operation of SQLite that may call PHP functions, and passes on what
/// they threw.
pub fn run<T>(interp: &Interp, database: &Database, action: impl FnOnce(&dyn sqlite::Host) -> T) -> Result<T> {
    let calls = Calls { interp, database, thrown: RefCell::new(None) };
    let result = action(&calls);
    match calls.thrown.into_inner() {
        Some(unwind) => Err(unwind),
        None => Ok(result),
    }
}

pub fn to_php(value: sqlite::Value) -> Value {
    match value {
        sqlite::Value::Null => Value::Null,
        sqlite::Value::Int(i) => Value::Int(i),
        sqlite::Value::Float(f) => Value::Float(f),
        sqlite::Value::Text(t) | sqlite::Value::Blob(t) => Value::str(t),
    }
}

/// The function or method running, as messages name it.
pub(super) fn active_function(interp: &Interp) -> String {
    let stack = interp.stack.borrow();
    let Some(entry) = stack.last() else {
        return String::new();
    };
    let function = String::from_utf8_lossy(&entry.function);
    match &entry.class {
        Some((class, _)) => format!("{}::{function}", String::from_utf8_lossy(class)),
        None => function.into_owned(),
    }
}

impl Calls<'_> {
    /// Keeps the first exception.
    fn keep<T>(&self, result: Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(unwind) => {
                self.thrown.borrow_mut().get_or_insert(unwind);
                None
            }
        }
    }

    fn may_attach(&self, file: Option<&[u8]>) -> bool {
        if !basedir::restricted(self.interp) {
            return true;
        }
        match file {
            None => false,
            Some(file) if file.is_empty() || file == b":memory:" => true,
            Some(file) if file.starts_with(b"file:") => false,
            Some(file) => self.keep(basedir::allowed(self.interp, &active_function(self.interp), file)) == Some(true),
        }
    }

    fn callback(&self, id: usize) -> Option<Callback> {
        if self.thrown.borrow().is_some() {
            return None;
        }
        self.database.callbacks.borrow().get(id).cloned()
    }

    fn call(&self, target: &Target, arguments: Vec<Value>) -> Option<Value> {
        let arguments = arguments.into_iter().map(Passed::value).collect();
        self.keep(self.interp.call_with_values(target, arguments))
    }

    /// The callbacks of an aggregate may take the context by reference.
    fn call_with_context(&self, target: &Target, context: Value, rest: Vec<Value>) -> Option<Value> {
        let mut arguments = vec![Passed { name: None, value: PassedValue::Ref(context.cell()) }];
        arguments.extend(rest.into_iter().map(Passed::value));
        self.keep(self.interp.call_with_values(target, arguments))
    }

    fn result(&self, value: Value) -> std::result::Result<sqlite::Value, Failed> {
        Ok(match value {
            Value::Null => sqlite::Value::Null,
            Value::Int(i) => sqlite::Value::Int(i),
            Value::Float(f) => sqlite::Value::Float(f),
            other => sqlite::Value::Text(self.keep(self.interp.to_string(&other)).ok_or(Failed)?.to_vec()),
        })
    }
}

impl sqlite::Host for Calls<'_> {
    fn scalar(&self, id: usize, arguments: Vec<sqlite::Value>) -> std::result::Result<sqlite::Value, Failed> {
        let Some(Callback::Scalar(target)) = self.callback(id) else {
            return Err(Failed);
        };
        let value = self.call(&target, arguments.into_iter().map(to_php).collect()).ok_or(Failed)?;
        self.result(value)
    }

    fn step(&self, id: usize, context: &mut Option<Box<dyn Any>>, row: i64, arguments: Vec<sqlite::Value>) {
        let Some(Callback::Aggregate { step, .. }) = self.callback(id) else {
            return;
        };
        let state = context.as_ref().and_then(|c| c.downcast_ref::<Value>()).cloned().unwrap_or_default();
        let mut passed = vec![Value::Int(row)];
        passed.extend(arguments.into_iter().map(to_php));
        if let Some(value) = self.call_with_context(&step, state, passed) {
            *context = Some(Box::new(value));
        }
    }

    fn finish(&self, id: usize, context: Option<Box<dyn Any>>, rows: i64) -> std::result::Result<sqlite::Value, Failed> {
        let Some(Callback::Aggregate { finish, .. }) = self.callback(id) else {
            return Err(Failed);
        };
        let state = context.and_then(|c| c.downcast::<Value>().ok()).map(|c| *c).unwrap_or_default();
        // PHP counts the call of the final function as a row too.
        let value = self.call_with_context(&finish, state, vec![Value::Int(rows + 1)]).ok_or(Failed)?;
        self.result(value)
    }

    fn compare(&self, id: usize, a: &[u8], b: &[u8]) -> i32 {
        let Some(Callback::Collation(target)) = self.callback(id) else {
            return 0;
        };
        match self.call(&target, vec![Value::str(a.to_vec()), Value::str(b.to_vec())]) {
            Some(Value::Int(order)) => order.signum() as i32,
            Some(other) => {
                let message = format!(
                    "{}(): Return value of the collation callback must be of type int, {} returned",
                    active_function(self.interp),
                    other.type_name()
                );
                let error: Result<()> = Err(self.interp.type_error(message));
                self.keep(error);
                0
            }
            None => 0,
        }
    }

    fn authorize(&self, action: i32, details: [Option<&[u8]>; 4]) -> i32 {
        // `open_basedir` comes first: it holds for attached databases too.
        if action == ATTACH && !self.may_attach(details[0]) {
            return sqlite::AUTH_DENY;
        }
        let Some(target) = self.database.authorizer.borrow().clone() else {
            return sqlite::AUTH_OK;
        };
        if self.thrown.borrow().is_some() {
            return sqlite::AUTH_DENY;
        }
        let mut arguments = vec![Value::Int(i64::from(action))];
        arguments.extend(details.iter().map(|d| d.map_or(Value::Null, |d| Value::str(d.to_vec()))));
        let Some(answer) = self.call(&target, arguments) else {
            return sqlite::AUTH_DENY;
        };
        let refused = match answer {
            Value::Int(answer) if (0..=2).contains(&answer) => return convert::to_int(&Value::Int(answer)) as i32,
            Value::Int(_) => self.interp.value_error(format!(
                "{}(): Return value of the authorizer callback must be one of Pdo\\Sqlite::OK, Pdo\\Sqlite::DENY, or \
                 Pdo\\Sqlite::IGNORE",
                active_function(self.interp)
            )),
            other => self.interp.type_error(format!(
                "{}(): Return value of the authorizer callback must be of type int, {} returned",
                active_function(self.interp),
                other.type_name()
            )),
        };
        let refused: Result<()> = Err(refused);
        self.keep(refused);
        sqlite::AUTH_DENY
    }
}
