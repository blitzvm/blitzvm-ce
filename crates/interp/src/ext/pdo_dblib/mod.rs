//! The DB-Library driver of PDO (`dblib:`, for SQL Server and Sybase) and the
//! class `Pdo\Dblib`, over FreeTDS's libsybdb, loaded when the program runs.
//! Without that library there is no such driver.
//
// A close port of `ext/pdo_dblib/pdo_dblib.c` and `dblib_driver.c` of php-src
// 8.6, Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Wez Furlong, Frank M. Kromann.

mod statement;

use crate::control::{Result, Unwind};
use crate::ext::optional::Extension;
use crate::ext::pdo::{self, Connection, Fail, Op, Statement};
use crate::interp::Interp;
use blitz_dblib as db;
use blitz_runtime::{convert, Array, Key, Value};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "pdo_dblib",
    listed: true,
    functions: |_| {},
    methods: |_| {},
    prelude: include_str!("pdo_dblib.php"),
    constants: "",
    ini: &[],
    owns: |_| false,
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

const ATTR_CONNECTION_TIMEOUT: i64 = 1000;
const ATTR_QUERY_TIMEOUT: i64 = 1001;
const ATTR_STRINGIFY_UNIQUEIDENTIFIER: i64 = 1002;
const ATTR_VERSION: i64 = 1003;
const ATTR_TDS_VERSION: i64 = 1004;
const ATTR_SKIP_EMPTY_ROWSETS: i64 = 1005;
const ATTR_DATETIME_CONVERT: i64 = 1006;

/// What the library last said about one connection or statement
/// (`pdo_dblib_err`).
#[derive(Default)]
struct Error {
    /// Set by the error handler for the operation under way.
    state: Option<&'static str>,
    severity: i32,
    os_code: i32,
    code: i32,
    os_text: Option<Vec<u8>>,
    text: Option<Vec<u8>>,
    last_message: Option<Vec<u8>>,
}

impl Error {
    /// Takes what the handlers have heard since the last time
    /// (`pdo_dblib_error_handler`, `pdo_dblib_msg_handler`).
    fn hear(&mut self) {
        for event in db::take_events() {
            match event {
                db::Event::Message(text) => self.last_message = Some(text),
                db::Event::Error { severity, code, os_code, text, os_text } => {
                    (self.severity, self.code, self.os_code) = (severity, code, os_code);
                    (self.text, self.os_text) = (text, os_text);
                    self.state = Some(match code {
                        // SYBESEOF and SYBEFCON, SYBEMEM, SYBEPWD.
                        20017 | 20002 => "01002",
                        20010 => "HY001",
                        20014 => "28000",
                        _ => "HY000",
                    });
                }
            }
        }
    }

    fn state(&self) -> String {
        self.state.unwrap_or("00000").to_string()
    }

    /// What `errorInfo()` tells: the code, the message and the rest
    /// (`dblib_fetch_error`).
    fn details(&self, query: &[u8]) -> Option<Details> {
        let message = self.last_message.as_ref().or(self.text.as_ref());
        if message.is_none() && self.code == 0 && self.os_code == 0 && self.severity == 0 {
            return None;
        }
        let mut text = message.map_or_else(|| b"(null)".to_vec(), Clone::clone);
        text.extend_from_slice(format!(" [{}] (severity {}) [", self.code, self.severity).as_bytes());
        text.extend_from_slice(query);
        text.push(b']');
        let mut extra = vec![Value::Int(i64::from(self.os_code)), Value::Int(i64::from(self.severity))];
        extra.extend(self.os_text.as_ref().map(|text| Value::str(text.clone())));
        Some(Details { code: i64::from(self.code), text, extra })
    }
}

struct Details {
    code: i64,
    text: Vec<u8>,
    extra: Vec<Value>,
}

/// An open connection, shared by the driver and its statements.
pub struct Server {
    link: RefCell<db::Process>,
    /// What went wrong outside statements.
    error: RefCell<Error>,
    /// The details of the last failure.
    failure: RefCell<Option<Details>>,
    in_transaction: Cell<bool>,
    national: Cell<bool>,
    stringify: Cell<bool>,
    stringify_unique: Cell<bool>,
    skip_empty_rowsets: Cell<bool>,
    convert_datetime: Cell<bool>,
}

impl Server {
    /// Keeps the details of a failure; `query` is the statement's text.
    fn failed(&self, error: &Error, query: &[u8]) -> Fail {
        *self.failure.borrow_mut() = error.details(query);
        Fail::Driver(error.state())
    }

    /// Sends a batch for the connection itself.
    fn send(&self, sql: &[u8]) -> Op<()> {
        let sent = {
            let mut link = self.link.borrow_mut();
            link.command(sql) && link.execute()
        };
        let mut error = self.error.borrow_mut();
        error.hear();
        if sent { Ok(()) } else { Err(self.failed(&error, b"")) }
    }

    fn start(&self) {
        self.error.borrow_mut().state = None;
    }

    /// The text as a literal (`dblib_handle_quoter`).
    fn literal(&self, text: &[u8], kind: i64) -> Vec<u8> {
        let mut national = self.national.get();
        if kind & pdo::PARAM_STR_NATL == pdo::PARAM_STR_NATL {
            national = true;
        }
        if kind & pdo::PARAM_STR_CHAR == pdo::PARAM_STR_CHAR {
            national = false;
        }
        let mut out = Vec::with_capacity(text.len() + 3);
        if national {
            out.push(b'N');
        }
        out.push(b'\'');
        for &byte in text {
            if byte == b'\'' {
                out.push(byte);
            }
            out.push(byte);
        }
        out.push(b'\'');
        out
    }
}

/// The values of `name=value;` in a data source; `;;` stands for a semicolon
/// in a value (`php_pdo_parse_data_source`).
fn settings(source: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < source.len() {
        while source.get(at).is_some_and(u8::is_ascii_whitespace) {
            at += 1;
        }
        let Some(length) = source[at..].iter().position(|&b| b == b'=') else {
            break;
        };
        let name = source[at..at + length].to_vec();
        at += length + 1;
        let mut value = Vec::new();
        while at < source.len() {
            if source[at] == b';' {
                if source.get(at + 1) != Some(&b';') {
                    break;
                }
                at += 1;
            }
            value.push(source[at]);
            at += 1;
        }
        at += 1;
        found.push((name, value));
    }
    found
}

/// The protocol version a data source names, as `DBVERSION_*`.
fn protocol(name: &[u8]) -> Option<u8> {
    Some(match name {
        b"auto" => 0,
        b"4.6" => 1,
        b"10.0" => 2,
        b"4.2" => 3,
        b"5.0" | b"6.0" | b"7.0" => 4,
        b"7.1" => 5,
        b"7.2" | b"8.0" => 6,
        b"7.3" => 7,
        b"7.4" => 8,
        _ => return None,
    })
}

fn seconds(value: i64) -> i32 {
    value as i32
}

/// The exception of a connection that could not be made.
fn refused(interp: &Interp, error: &Error) -> Unwind {
    let mut message = format!("SQLSTATE[{}] ", error.state.unwrap_or_default()).into_bytes();
    message.extend_from_slice(error.text.as_deref().unwrap_or(b"(null)"));
    message.extend_from_slice(format!(" (severity {})", error.severity).as_bytes());
    let thrown = interp.throw_new("PDOException", message);
    if let Unwind::Throw(object) = &thrown {
        interp.set_throwable_property(object, "code", Value::Int(i64::from(error.code)));
    }
    thrown
}

/// Refuses a version the data source names: the exception that says so is the
/// one before that of the connection.
fn refused_version(interp: &Interp, detail: &str) -> Unwind {
    let message = format!("SQLSTATE[HY000]: General error: {detail}");
    let first = pdo::connect_error_as(interp, &message, "HY000");
    let second = refused(interp, &Error::default());
    if let (Unwind::Throw(first), Unwind::Throw(second)) = (first, &second) {
        interp.set_throwable_property(second, "previous", Value::Object(first));
    }
    second
}

pub fn connect(
    interp: &Interp,
    source: &[u8],
    user: Option<&[u8]>,
    password: Option<&[u8]>,
    options: Option<&Array>,
) -> Result<Box<dyn Connection>> {
    let settings = settings(source);
    let setting = |name: &[u8]| settings.iter().rev().find(|(n, _)| n == name).map(|(_, value)| value.as_slice());
    // Messages of an earlier connection say nothing about this one.
    db::take_events();
    let mut error = Error::default();
    let Some(mut login) = db::Login::new() else {
        return Err(refused(interp, &error));
    };
    let option = |attribute: i64, default: i64| {
        options.and_then(|o| o.get(&Key::Int(attribute))).map_or(default, |v| convert::to_int(&v))
    };
    if options.is_some() {
        let timeout = option(pdo::ATTR_TIMEOUT, 30);
        let or_timeout = |value: i64| if value == -1 { timeout } else { value };
        db::set_login_timeout(seconds(or_timeout(option(ATTR_CONNECTION_TIMEOUT, -1))));
        db::set_timeout(seconds(or_timeout(option(ATTR_QUERY_TIMEOUT, -1))));
    }
    if let Some(version) = setting(b"version") {
        let Some(version) = protocol(version) else {
            return Err(refused_version(interp, "PDO_DBLIB: Invalid version specified in connection string."));
        };
        if !login.set_version(version) {
            return Err(refused_version(interp, "PDO_DBLIB: Failed to set version specified in connection string."));
        }
    }
    let names = [
        (db::USER, user.or_else(|| setting(b"user"))),
        (db::PASSWORD, password.or_else(|| setting(b"password"))),
    ];
    let mut set = true;
    for (which, value) in names {
        if let Some(value) = value {
            set = set && login.set_name(which, value);
        }
    }
    if let Some(charset) = setting(b"charset") {
        login.set_name(db::CHARSET, charset);
    }
    login.set_name(db::APPLICATION, setting(b"appname").unwrap_or(b"PHP Generic DB-lib"));
    if let Some(database) = setting(b"dbname") {
        set = set && login.set_name(db::DATABASE, database);
    }
    let link = if set { login.open(setting(b"host").unwrap_or(b"127.0.0.1")) } else { None };
    error.hear();
    let Some(mut link) = link else {
        return Err(refused(interp, &error));
    };
    // The most text and image data to take from the server.
    link.set_option(db::TEXT_SIZE, "2147483647");
    link.set_option(db::QUOTED_IDENTIFIER, "1");
    error.hear();
    let server = Server {
        link: RefCell::new(link),
        error: RefCell::default(),
        failure: RefCell::new(None),
        in_transaction: Cell::new(false),
        national: Cell::new(option(pdo::ATTR_DEFAULT_STR_PARAM, 0) == pdo::PARAM_STR_NATL),
        stringify: Cell::new(false),
        stringify_unique: Cell::new(option(ATTR_STRINGIFY_UNIQUEIDENTIFIER, 0) != 0),
        skip_empty_rowsets: Cell::new(option(ATTR_SKIP_EMPTY_ROWSETS, 0) != 0),
        convert_datetime: Cell::new(option(ATTR_DATETIME_CONVERT, 0) != 0),
    };
    Ok(Box::new(DblibConnection(Rc::new(server))))
}

struct DblibConnection(Rc<Server>);

/// The name of a TDS version (`dblib_get_tds_version`).
fn tds_version(version: i32) -> Value {
    const NAMES: [&str; 12] =
        ["2.0", "3.4", "4.0", "4.2", "4.6", "4.9.5", "5.0", "7.0", "7.1", "7.2", "7.3", "7.4"];
    let name = usize::try_from(version - 1).ok().and_then(|i| NAMES.get(i));
    name.map_or(Value::Bool(false), |name| Value::from(*name))
}

impl Connection for DblibConnection {
    fn prepare(&self, _interp: &Interp, sql: &[u8], _options: Option<&Array>) -> Op<Box<dyn Statement>> {
        Ok(Box::new(statement::DblibStatement::new(self.0.clone(), sql)))
    }

    fn exec(&self, _interp: &Interp, sql: &[u8]) -> Op<i64> {
        let server = &self.0;
        server.start();
        server.send(sql)?;
        let count = {
            let mut link = server.link.borrow_mut();
            if link.results() == db::FAIL || link.next_row() == db::FAIL {
                None
            } else {
                if link.columns() > 0 {
                    // Rows it may have returned are thrown away.
                    link.cancel_query();
                }
                Some(i64::from(link.count()))
            }
        };
        let mut error = server.error.borrow_mut();
        error.hear();
        count.ok_or_else(|| server.failed(&error, b""))
    }

    fn quote(&self, _interp: &Interp, text: &[u8], kind: i64, _error_mode: i64) -> Op<Vec<u8>> {
        Ok(self.0.literal(text, kind))
    }

    fn begin(&self, _interp: &Interp) -> Op<()> {
        self.0.start();
        self.0.send(b"BEGIN TRANSACTION")?;
        self.0.in_transaction.set(true);
        Ok(())
    }

    fn commit(&self, _interp: &Interp) -> Op<()> {
        self.0.start();
        self.0.send(b"COMMIT TRANSACTION")?;
        self.0.in_transaction.set(false);
        Ok(())
    }

    fn roll_back(&self, _interp: &Interp) -> Op<()> {
        self.0.start();
        self.0.send(b"ROLLBACK TRANSACTION")?;
        self.0.in_transaction.set(false);
        Ok(())
    }

    fn in_transaction(&self) -> bool {
        self.0.in_transaction.get()
    }

    fn release(&self) {
        if self.0.in_transaction.get() {
            self.0.start();
            let _ = self.0.send(b"ROLLBACK TRANSACTION");
            self.0.in_transaction.set(false);
        }
    }

    fn set_attribute(&self, interp: &Interp, attribute: i64, value: &Value) -> Op<bool> {
        let server = &self.0;
        match attribute {
            pdo::ATTR_DEFAULT_STR_PARAM => {
                server.national.set(pdo::long_attribute(interp, value)? == pdo::PARAM_STR_NATL);
            }
            pdo::ATTR_TIMEOUT | ATTR_QUERY_TIMEOUT => {
                return Ok(db::set_timeout(seconds(pdo::long_attribute(interp, value)?)));
            }
            pdo::ATTR_STRINGIFY_FETCHES => server.stringify.set(pdo::bool_attribute(interp, value)?),
            ATTR_STRINGIFY_UNIQUEIDENTIFIER => server.stringify_unique.set(pdo::bool_attribute(interp, value)?),
            ATTR_SKIP_EMPTY_ROWSETS => server.skip_empty_rowsets.set(pdo::bool_attribute(interp, value)?),
            ATTR_DATETIME_CONVERT => server.convert_datetime.set(pdo::bool_attribute(interp, value)?),
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn attribute(&self, _interp: &Interp, attribute: i64) -> Op<Option<Value>> {
        let server = &self.0;
        Ok(Some(match attribute {
            pdo::ATTR_DEFAULT_STR_PARAM => {
                Value::Int(if server.national.get() { pdo::PARAM_STR_NATL } else { pdo::PARAM_STR_CHAR })
            }
            // There is no other way here.
            pdo::ATTR_EMULATE_PREPARES => Value::Bool(true),
            ATTR_STRINGIFY_UNIQUEIDENTIFIER => Value::Bool(server.stringify_unique.get()),
            ATTR_VERSION => Value::str(db::version()),
            ATTR_TDS_VERSION => tds_version(server.link.borrow().tds_version()),
            ATTR_SKIP_EMPTY_ROWSETS => Value::Bool(server.skip_empty_rowsets.get()),
            ATTR_DATETIME_CONVERT => Value::Bool(server.convert_datetime.get()),
            _ => return Ok(None),
        }))
    }

    /// `dblib_handle_last_id`: `SCOPE_IDENTITY()` is not known to Sybase.
    fn last_insert_id(&self, _interp: &Interp, _name: Option<&[u8]>) -> Op<Vec<u8>> {
        let server = &self.0;
        server.start();
        server.send(b"SELECT @@IDENTITY")?;
        let id = {
            let mut link = server.link.borrow_mut();
            let results = link.results();
            let row = if results == db::FAIL || results == db::NO_MORE_RESULTS { db::FAIL } else { link.next_row() };
            let id = if row == db::FAIL || row == db::NO_MORE_ROWS {
                None
            } else {
                let kind = link.column_type(0);
                link.data(0).filter(|data| !data.bytes().is_empty()).and_then(|data| data.to_text(kind, 40))
            };
            link.cancel();
            id
        };
        let mut error = server.error.borrow_mut();
        error.hear();
        id.ok_or_else(|| server.failed(&error, b""))
    }

    fn error_info(&self) -> Option<(i64, Vec<u8>)> {
        self.0.failure.borrow().as_ref().map(|details| (details.code, details.text.clone()))
    }

    fn error_extra(&self) -> Vec<Value> {
        self.0.failure.borrow().as_ref().map_or_else(Vec::new, |details| details.extra.clone())
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
