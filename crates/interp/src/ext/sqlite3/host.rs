//! The PHP functions SQL calls back into.
//!
//! Follows `ext/sqlite3/sqlite3.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::database::{Callback, Database, Open};
use crate::call::callable::Target;
use crate::call::Passed;
use crate::control::{Result, Unwind};
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_runtime::Value;
use blitz_sqlite::{self as sqlite, Failed};
use std::any::Any;
use std::cell::RefCell;

/// The action code of `ATTACH`, as the authorizer sees it.
const ATTACH: i32 = 24;

struct Calls<'a> {
    interp: &'a Interp,
    database: &'a Database,
    open: &'a Open,
    /// The method that is running SQL.
    function: &'a str,
    /// What a callback threw; nothing more is called after it.
    thrown: RefCell<Option<Unwind>>,
}

/// Runs an operation of SQLite that may call PHP functions: its result and
/// what they threw.
pub(super) fn run<T>(
    interp: &Interp,
    database: &Database,
    open: &Open,
    function: &str,
    action: impl FnOnce(&dyn sqlite::Host) -> T,
) -> (T, Option<Unwind>) {
    let calls = Calls { interp, database, open, function, thrown: RefCell::new(None) };
    let result = action(&calls);
    (result, calls.thrown.into_inner())
}

/// Ends an operation whose failure is reported even after a callback threw.
pub(super) fn complete(
    interp: &Interp,
    database: &Database,
    function: &str,
    result: std::result::Result<(), sqlite::Error>,
    thrown: Option<Unwind>,
) -> Result<()> {
    let Err(error) = result else {
        return thrown.map_or(Ok(()), Err);
    };
    match thrown {
        // An exception of the report takes the callback's as its previous.
        Some(Unwind::Throw(first)) if database.throws() => {
            let report = database.report(interp, function, error.code, &error.message);
            if let Err(Unwind::Throw(second)) = &report {
                interp.set_throwable_property(second, "previous", Value::Object(first));
            }
            report
        }
        thrown => {
            database.report(interp, function, error.code, &error.message)?;
            thrown.map_or(Ok(()), Err)
        }
    }
}

pub(super) fn to_php(value: sqlite::Value) -> Value {
    match value {
        sqlite::Value::Null => Value::Null,
        sqlite::Value::Int(i) => Value::Int(i),
        sqlite::Value::Float(f) => Value::Float(f),
        sqlite::Value::Text(t) | sqlite::Value::Blob(t) => Value::str(t),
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

    fn callback(&self, id: usize) -> Option<Callback> {
        if self.thrown.borrow().is_some() {
            return None;
        }
        self.open.callbacks.borrow().get(id).cloned()
    }

    fn call(&self, target: &Target, arguments: Vec<Value>) -> Option<Value> {
        let arguments = arguments.into_iter().map(Passed::value).collect();
        self.open.running.set(self.open.running.get() + 1);
        let result = self.interp.call_with_values(target, arguments);
        self.open.running.set(self.open.running.get() - 1);
        self.keep(result)
    }

    fn result(&self, value: Value) -> std::result::Result<sqlite::Value, Failed> {
        Ok(match value {
            Value::Null => sqlite::Value::Null,
            Value::Int(i) => sqlite::Value::Int(i),
            Value::Float(f) => sqlite::Value::Float(f),
            other => sqlite::Value::Text(self.keep(self.interp.to_string(&other)).ok_or(Failed)?.to_vec()),
        })
    }

    fn warn(&self, message: &str) {
        let warning = self.interp.warning(format!("{}(): {message}", self.function));
        self.keep(warning);
    }

    /// Reports what is wrong with the authorizer's answer and denies.
    fn refuse(&self, message: &str) -> i32 {
        if self.database.throws() {
            let first = self.thrown.take();
            let report = self.database.report(self.interp, self.function, 0, message.as_bytes());
            if let (Some(Unwind::Throw(first)), Err(Unwind::Throw(second))) = (first, &report) {
                self.interp.set_throwable_property(second, "previous", Value::Object(first));
            }
            self.keep(report);
        } else {
            self.warn(message);
        }
        sqlite::AUTH_DENY
    }

    /// `open_basedir` holds for attached databases too.
    fn may_attach(&self, file: Option<&[u8]>) -> bool {
        if !basedir::restricted(self.interp) {
            return true;
        }
        match file {
            None => false,
            Some(file) if file.is_empty() || file == b":memory:" => true,
            Some(file) if file.starts_with(b"file:") => false,
            Some(file) => self.keep(basedir::allowed(self.interp, self.function, file)) == Some(true),
        }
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
        let mut passed = vec![state, Value::Int(row)];
        passed.extend(arguments.into_iter().map(to_php));
        if let Some(value) = self.call(&step, passed) {
            *context = Some(Box::new(value));
        }
    }

    fn finish(&self, id: usize, context: Option<Box<dyn Any>>, _: i64) -> std::result::Result<sqlite::Value, Failed> {
        let Some(Callback::Aggregate { finish, .. }) = self.callback(id) else {
            return Err(Failed);
        };
        let state = context.and_then(|c| c.downcast::<Value>().ok()).map(|c| *c).unwrap_or_default();
        // PHP gives the final function a row count of 0.
        let value = self.call(&finish, vec![state, Value::Int(0)]).ok_or(Failed)?;
        self.result(value)
    }

    fn compare(&self, id: usize, a: &[u8], b: &[u8]) -> i32 {
        let Some(Callback::Collation(target)) = self.callback(id) else {
            return 0;
        };
        match self.call(&target, vec![Value::str(a.to_vec()), Value::str(b.to_vec())]) {
            Some(Value::Int(order)) => order.signum() as i32,
            Some(_) => {
                self.warn(
                    "An error occurred while invoking the compare callback (invalid return type).  Collation \
                     behaviour is undefined.",
                );
                0
            }
            None => 0,
        }
    }

    fn authorize(&self, action: i32, details: [Option<&[u8]>; 4]) -> i32 {
        if action == ATTACH && !self.may_attach(details[0]) {
            return sqlite::AUTH_DENY;
        }
        let Some(target) = self.open.authorizer.borrow().clone() else {
            return sqlite::AUTH_OK;
        };
        if self.thrown.borrow().is_some() {
            return sqlite::AUTH_DENY;
        }
        let mut arguments = vec![Value::Int(i64::from(action))];
        arguments.extend(details.iter().map(|d| d.map_or(Value::Null, |d| Value::str(d.to_vec()))));
        match self.call(&target, arguments) {
            Some(Value::Int(answer @ 0..=2)) => answer as i32,
            Some(Value::Int(answer)) => {
                self.refuse(&format!("The authorizer callback returned an invalid value: {answer}"))
            }
            Some(_) => self.refuse("The authorizer callback returned an invalid type: expected int"),
            None => self.refuse("An error occurred while invoking the authorizer callback"),
        }
    }
}
