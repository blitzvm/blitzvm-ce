//! PDO: the classes `PDO`, `PDOStatement`, `PDORow` and `PDOException`, over
//! the drivers of the other `pdo_*` folders.
//
// A close port of `ext/pdo` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Wez Furlong, Marcus Boerger, Sterling Hughes.

mod dbh;
pub use dbh::{dbh_of, option_long};
mod driver;
mod fetch;
mod params;
pub mod sql_parser;
mod sqlstate;
mod stmt;

pub use driver::{Column, Connection, Fail, Op, Param, Statement, PARAM_BOOL, PARAM_INT, PARAM_LOB, PARAM_NULL, PARAM_STMT, PARAM_STR, PARAM_STR_CHAR, PARAM_STR_NATL};

use crate::builtin::{method, Args, Builtin, Handler, Table};
use crate::class::{Method, MethodBody};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::{Array, Object, Str, Value};
use blitz_syntax::ast::Visibility;
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const PRELUDE: &str = include_str!("pdo.php");

pub const ERRMODE_SILENT: i64 = 0;
pub const ERRMODE_WARNING: i64 = 1;
pub const ERRMODE_EXCEPTION: i64 = 2;

pub const ATTR_AUTOCOMMIT: i64 = 0;
pub const ATTR_TIMEOUT: i64 = 2;
pub const ATTR_ERRMODE: i64 = 3;
pub const ATTR_SERVER_VERSION: i64 = 4;
pub const ATTR_CLIENT_VERSION: i64 = 5;
pub const ATTR_CASE: i64 = 8;
pub const ATTR_DEFAULT_STR_PARAM: i64 = 21;
pub const ATTR_FETCH_TABLE_NAMES: i64 = 14;
pub const ATTR_CONNECTION_STATUS: i64 = 7;
pub const ATTR_SERVER_INFO: i64 = 6;
pub const ATTR_CURSOR: i64 = 10;
pub const ATTR_ORACLE_NULLS: i64 = 11;
pub const ATTR_PERSISTENT: i64 = 12;
pub const ATTR_STATEMENT_CLASS: i64 = 13;
pub const ATTR_DRIVER_NAME: i64 = 16;
pub const ATTR_STRINGIFY_FETCHES: i64 = 17;
pub const ATTR_DEFAULT_FETCH_MODE: i64 = 19;
pub const ATTR_EMULATE_PREPARES: i64 = 20;

const NO_ERROR: &str = "00000";

/// The drivers, in the order `PDO::getAvailableDrivers` names them.
const DRIVERS: &[&str] = &[
    "sqlite",
    "mysql",
    #[cfg(feature = "pdo_pgsql")]
    "pgsql",
    #[cfg(feature = "pdo_firebird")]
    "firebird",
    #[cfg(feature = "pdo_dblib")]
    "dblib",
    #[cfg(feature = "pdo_odbc")]
    "odbc",
];

/// Those of them whose client library is on this machine.
fn drivers() -> impl Iterator<Item = &'static str> {
    DRIVERS.iter().copied().filter(|driver| crate::ext::optional::present(&format!("pdo_{driver}")))
}

/// What a `PDO` object holds. A persistent one is shared between objects.
pub struct Dbh {
    pub driver_name: &'static str,
    pub connection: Box<dyn Connection>,
    error_mode: Cell<i64>,
    case: Cell<i64>,
    oracle_nulls: Cell<i64>,
    default_fetch: Cell<i64>,
    stringify: Cell<bool>,
    persistent: bool,
    /// The `PDO` objects that are using it.
    objects: Cell<usize>,
    statement_class: RefCell<(Str, Option<Value>)>,
    /// The SQLSTATE of the last operation, empty before the first.
    error_code: RefCell<String>,
    /// The statement of a `query()` that failed: the source of the error.
    query_statement: RefCell<Option<Object>>,
}

impl Dbh {
    pub fn case(&self) -> i64 {
        self.case.get()
    }

    #[cfg(feature = "pdo_pgsql")]
    pub fn default_fetch(&self) -> i64 {
        self.default_fetch.get()
    }

    pub fn stringifies(&self) -> bool {
        self.stringify.get()
    }

    pub fn oracle_nulls(&self) -> i64 {
        self.oracle_nulls.get()
    }

    /// Where errors of the connection itself are kept.
    #[cfg(feature = "pdo_pgsql")]
    pub(crate) fn target(&self) -> ErrorTarget<'_> {
        ErrorTarget { dbh: self, statement: None }
    }

    pub(crate) fn clear_error(&self) {
        *self.error_code.borrow_mut() = NO_ERROR.to_string();
        let old = self.query_statement.borrow_mut().take();
        drop(old);
    }
}

/// What a `PDO` object holds of its connection.
struct Handle(Rc<Dbh>);

impl Handle {
    fn new(dbh: Rc<Dbh>) -> Handle {
        dbh.objects.set(dbh.objects.get() + 1);
        Handle(dbh)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let dbh = &self.0;
        dbh.objects.set(dbh.objects.get() - 1);
        if dbh.persistent && dbh.objects.get() == 0 {
            dbh.connection.release();
        }
    }
}

/// Persistent connections, by data source and credentials.
#[derive(Default)]
struct Persistent(RefCell<IndexMap<Vec<u8>, Rc<Dbh>>>);

fn value_list(values: impl IntoIterator<Item = Value>) -> Value {
    Value::array(Array::from_values(values))
}

fn exception(interp: &Interp, message: &[u8], code: Value, info: Option<Value>) -> Unwind {
    let thrown = interp.throw_new("PDOException", message);
    if let Unwind::Throw(object) = &thrown {
        interp.set_throwable_property(object, "code", code);
        if let Some(info) = info {
            object.props.borrow_mut().set_str("errorInfo", info);
        }
    }
    thrown
}

/// A `PDOException` with only a message.
pub fn throw(interp: &Interp, message: impl AsRef<[u8]>) -> Unwind {
    interp.throw_new("PDOException", message)
}

/// The exception of a driver that could not connect.
pub fn connect_error(interp: &Interp, state: &str, code: i64, message: &[u8]) -> Unwind {
    let mut text = format!("SQLSTATE[{state}] [{code}] ").into_bytes();
    text.extend_from_slice(message);
    let info = value_list([Value::from(state), Value::Int(code), Value::str(message.to_vec())]);
    exception(interp, &text, Value::Int(code), Some(info))
}

/// A `PDOException` with a message and a SQLSTATE for its code.
#[cfg(feature = "pdo_dblib")]
pub fn connect_error_as(interp: &Interp, message: &str, state: &str) -> Unwind {
    let info = value_list([Value::from(state), Value::Int(0)]);
    exception(interp, message.as_bytes(), Value::from(state), Some(info))
}

/// Where an error is kept: the statement's state if there is one.
pub struct ErrorTarget<'a> {
    pub dbh: &'a Dbh,
    pub statement: Option<&'a RefCell<String>>,
}

impl ErrorTarget<'_> {
    fn state(&self) -> &RefCell<String> {
        self.statement.unwrap_or(&self.dbh.error_code)
    }

    /// An error PDO itself found (`pdo_raise_impl_error`).
    pub fn raise(&self, interp: &Interp, function: &str, state: &str, detail: Option<&str>) -> Result<()> {
        *self.state().borrow_mut() = state.to_string();
        if self.dbh.error_mode.get() == ERRMODE_SILENT {
            return Ok(());
        }
        let mut message = format!("SQLSTATE[{state}]: {}", sqlstate::description(state));
        if let Some(detail) = detail {
            message.push_str(": ");
            message.push_str(detail);
        }
        if self.dbh.error_mode.get() != ERRMODE_EXCEPTION {
            return interp.warning(format!("{function}(): {message}"));
        }
        let info = value_list([Value::from(state), Value::Int(0)]);
        Err(exception(interp, message.as_bytes(), Value::from(state), Some(info)))
    }

    /// Reports what the driver said, if the operation left an error.
    pub fn report(&self, interp: &Interp, function: &str) -> Result<()> {
        let state = self.state().borrow().clone();
        if state == NO_ERROR || self.dbh.error_mode.get() == ERRMODE_SILENT {
            return Ok(());
        }
        let mut info = Array::from_values([Value::str(state.as_bytes().to_vec())]);
        let mut message = format!("SQLSTATE[{state}]: {}", sqlstate::description(&state)).into_bytes();
        if let Some((code, text)) = self.dbh.connection.error_info() {
            info.push(Value::Int(code));
            info.push(Value::str(text.clone()));
            for extra in self.dbh.connection.error_extra() {
                info.push(extra);
            }
            message.extend_from_slice(b": ");
            if code != 0 {
                message.extend_from_slice(format!("{code} ").as_bytes());
            }
            message.extend_from_slice(&text);
        }
        if self.dbh.error_mode.get() == ERRMODE_WARNING {
            let mut warning = format!("{function}(): ").into_bytes();
            warning.extend_from_slice(&message);
            return interp.warning(warning);
        }
        Err(exception(interp, &message, Value::str(state.into_bytes()), Some(Value::array(info))))
    }

    /// Takes a failed driver call, keeping its state to be reported later.
    pub fn keep(&self, interp: &Interp, function: &str, fail: Fail) -> Result<()> {
        match fail {
            Fail::Driver(state) => {
                *self.state().borrow_mut() = state.to_string();
                Ok(())
            }
            other => self.fail(interp, function, other),
        }
    }

    /// Takes a failed driver call: keeps its state and reports it.
    pub fn fail(&self, interp: &Interp, function: &str, fail: Fail) -> Result<()> {
        match fail {
            Fail::Raised(unwind) => Err(unwind),
            Fail::Driver(state) => {
                *self.state().borrow_mut() = state;
                self.report(interp, function)
            }
            Fail::Pdo(state, detail) => self.raise(interp, function, state, Some(&detail)),
            Fail::Quiet => Ok(()),
        }
    }
}

/// The long an attribute value stands for.
pub fn long_attribute(interp: &Interp, value: &Value) -> Result<i64> {
    match value {
        Value::Int(i) => return Ok(*i),
        Value::Bool(b) => return Ok(i64::from(*b)),
        Value::String(s) => {
            if let Some(blitz_runtime::numeric::Number::Int(i)) = blitz_runtime::numeric::parse(s) {
                return Ok(i);
            }
        }
        _ => {}
    }
    Err(interp.type_error(format!(
        "Attribute value must be of type int for selected attribute, {} given",
        value.type_name()
    )))
}

pub fn bool_attribute(interp: &Interp, value: &Value) -> Result<bool> {
    match value {
        Value::Bool(b) => Ok(*b),
        Value::Int(i) => Ok(*i != 0),
        _ => Err(interp.type_error(format!(
            "Attribute value must be of type bool for selected attribute, {} given",
            value.type_name()
        ))),
    }
}

pub fn register(table: &mut Table) {
    table.add("pdo_drivers", available_drivers);
}

fn available_drivers(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(value_list(drivers().map(Value::from)))
}

/// Adds one method of a built-in class.
pub fn add_method(
    table: &mut IndexMap<String, Rc<Builtin>>,
    name: &str,
    params: &str,
    required: usize,
    handler: Handler,
) {
    table.insert(name.to_string(), Rc::new(method(name, params, required, handler)));
}

/// The methods a driver adds to a plain `PDO` object, deprecated for those
/// of the driver's own class.
pub fn driver_method(interp: &Interp, object: &Object, name: &[u8]) -> Result<Option<Rc<Method>>> {
    let Some(dbh) = object.internal::<Handle>().map(|handle| handle.0.clone()) else {
        return Ok(None);
    };
    let (class, methods): (&str, &[(&str, &str)]) = match dbh.driver_name {
        "sqlite" => ("Pdo\\Sqlite", &[
            ("sqliteCreateAggregate", "createAggregate"),
            ("sqliteCreateCollation", "createCollation"),
            ("sqliteCreateFunction", "createFunction"),
        ]),
        "pgsql" => ("Pdo\\Pgsql", &[
            ("pgsqlCopyFromArray", "copyFromArray"),
            ("pgsqlCopyFromFile", "copyFromFile"),
            ("pgsqlCopyToArray", "copyToArray"),
            ("pgsqlCopyToFile", "copyToFile"),
            ("pgsqlLOBCreate", "lobCreate"),
            ("pgsqlLOBOpen", "lobOpen"),
            ("pgsqlLOBUnlink", "lobUnlink"),
            ("pgsqlGetNotify", "getNotify"),
            ("pgsqlGetPid", "getPid"),
        ]),
        _ => return Ok(None),
    };
    let found = methods.iter().find(|(old, _)| old.as_bytes().eq_ignore_ascii_case(name));
    let Some(&(old, own)) = found else {
        return Ok(None);
    };
    let Some(builtin) = interp.native_methods.get(&format!("PDO::{old}")).cloned() else {
        return Ok(None);
    };
    interp.deprecated(format!("Method PDO::{old}() is deprecated since 8.5, use {class}::{own}() instead"))?;
    Ok(Some(Rc::new(Method {
        name: Rc::new(old.as_bytes().to_vec()),
        body: MethodBody::Native(builtin),
        visibility: Visibility::Public,
        is_static: false,
        is_final: false,
        class_id: interp.require_class(b"PDO")?.id,
        declared: None,
    })))
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    dbh::methods(table);
    stmt::methods(table);
}
