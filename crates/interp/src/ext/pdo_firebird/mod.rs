//! The Firebird driver of PDO, with `Pdo\Firebird`, over the client library
//! loaded at run time. The extension is missing where the library is.
//
// A port of `ext/pdo_firebird/pdo_firebird.c` and `firebird_driver.c` of
// php-src 8.6, Copyright (c) The PHP Group and Contributors, Modified BSD
// License (see THIRD_PARTY_NOTICES.md). Author: Ard Biesheuvel.

mod preprocess;
mod statement;

use crate::builtin::{Args, Builtin};
use crate::control::{Result, Unwind};
use crate::ext::optional::Extension;
use crate::ext::pdo::{self, add_method, Connection, Fail, Op, Statement};
use crate::interp::Interp;
use blitz_firebird as fb;
use blitz_runtime::{convert, Array, Value};
use indexmap::IndexMap;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "pdo_firebird",
    listed: true,
    functions: |_| {},
    methods,
    prelude: include_str!("pdo_firebird.php"),
    constants: "",
    ini: &[],
    owns: |_| false,
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

const ATTR_DATE_FORMAT: i64 = 1000;
const ATTR_TIME_FORMAT: i64 = 1001;
const ATTR_TIMESTAMP_FORMAT: i64 = 1002;
const TRANSACTION_ISOLATION_LEVEL: i64 = 1003;
const READ_COMMITTED: i64 = 1004;
const REPEATABLE_READ: i64 = 1005;
const SERIALIZABLE: i64 = 1006;
const WRITABLE_TRANSACTION: i64 = 1007;

const DIALECT: u16 = 3;

/// The transaction parameter block.
const TPB_VERSION: u8 = 3;
const TPB_CONSISTENCY: u8 = 1;
const TPB_CONCURRENCY: u8 = 2;
const TPB_READ: u8 = 8;
const TPB_WRITE: u8 = 9;
const TPB_READ_COMMITTED: u8 = 15;
const TPB_REC_VERSION: u8 = 17;

/// The database parameter block.
const DPB_VERSION: u8 = 1;
const DPB_USER_NAME: u8 = 28;
const DPB_PASSWORD: u8 = 29;
const DPB_CHARSET: u8 = 48;
const DPB_ROLE: u8 = 60;

/// An open connection, shared by the driver and its statements.
pub struct Server {
    database: fb::Database,
    autocommit: Cell<bool>,
    in_transaction: Cell<bool>,
    writable: Cell<bool>,
    isolation: Cell<i64>,
    date_format: RefCell<Vec<u8>>,
    time_format: RefCell<Vec<u8>>,
    timestamp_format: RefCell<Vec<u8>>,
    dialect: u16,
    fetch_table_names: Cell<bool>,
    /// The code and message of the last error.
    last_error: RefCell<Option<(i64, Vec<u8>)>>,
}

impl Server {
    /// Keeps what went wrong.
    fn failed(&self, error: fb::Error) -> Fail {
        let kept = (!error.message.is_empty()).then(|| (i64::from(error.sqlcode), error.message));
        *self.last_error.borrow_mut() = kept;
        let state = Some(error.sqlstate).filter(|state| state.len() == 5);
        Fail::Driver(state.unwrap_or_else(|| "HY000".into()))
    }

    /// Starts a transaction: the one that stands in for autocommit, or one
    /// the script asked for.
    fn start(&self, autocommit: bool) -> Op<()> {
        let access = if self.writable.get() { TPB_WRITE } else { TPB_READ };
        // Outside a transaction of its own, a script reads what is newest.
        let level = if autocommit { READ_COMMITTED } else { self.isolation.get() };
        let parameters: &[u8] = match level {
            READ_COMMITTED => &[TPB_VERSION, access, TPB_READ_COMMITTED, TPB_REC_VERSION],
            SERIALIZABLE => &[TPB_VERSION, access, TPB_CONSISTENCY],
            _ => &[TPB_VERSION, access, TPB_CONCURRENCY],
        };
        self.database.start(parameters).map_err(|error| self.failed(error))
    }

    fn commit(&self) -> Op<()> {
        self.database.commit().map_err(|error| self.failed(error))
    }

    /// Commits what a statement did outside a transaction of the script's.
    fn autocommit(&self) -> Op<()> {
        if self.autocommit.get() && !self.in_transaction.get() {
            self.database.commit_retaining().map_err(|error| self.failed(error))?;
        }
        Ok(())
    }

    /// Ends a transaction of the script's, and starts the autocommit one anew:
    /// the isolation level may have changed.
    fn ended(&self) -> Op<()> {
        if self.autocommit.get() {
            self.start(true)?;
        }
        self.in_transaction.set(false);
        Ok(())
    }

    /// A statement prepared, with the description of its first column and the
    /// positions of its named parameters.
    fn prepare(&self, sql: &[u8]) -> Op<(fb::Statement, fb::Sqlda, Vec<(Vec<u8>, usize)>)> {
        let mut statement = self.database.statement().map_err(|error| self.failed(error))?;
        let Some(read) = preprocess::preprocess(sql) else {
            *self.last_error.borrow_mut() = None;
            return Err(Fail::Driver("HY000".into()));
        };
        let output = statement
            .prepare(&self.database, &read.sql, self.dialect)
            .map_err(|error| self.failed(error))?;
        Ok((statement, output, read.names))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.database.has_transaction() {
            let _ = if self.autocommit.get() { self.database.commit() } else { self.database.roll_back() };
        }
    }
}

/// The values of `name=value;...` for the names asked for
/// (`php_pdo_parse_data_source`): `;;` stands for `;` in a value.
fn data_source<const N: usize>(source: &[u8], names: [&str; N]) -> [Option<Vec<u8>>; N] {
    let source = source.split(|&b| b == 0).next().unwrap_or_default();
    let mut values: [Option<Vec<u8>>; N] = std::array::from_fn(|_| None);
    let (mut start, mut at) = (0, 0);
    while at < source.len() {
        if source[at] != b'=' {
            at += 1;
            continue;
        }
        let name = &source[start..at];
        at += 1;
        let mut value = Vec::new();
        while at < source.len() {
            if source[at] == b';' {
                if source.get(at + 1) != Some(&b';') {
                    at += 1;
                    break;
                }
                at += 1;
            }
            value.push(source[at]);
            at += 1;
        }
        if let Some(index) = names.iter().position(|n| n.as_bytes() == name) {
            values[index] = Some(value);
        }
        while source.get(at).is_some_and(|b| b.is_ascii_whitespace() || *b == 0x0b) {
            at += 1;
        }
        start = at;
    }
    values
}

fn isolation_error(interp: &Interp) -> Unwind {
    interp.value_error(
        "Pdo\\Firebird::TRANSACTION_ISOLATION_LEVEL must be a valid transaction isolation level \
         (Pdo\\Firebird::READ_COMMITTED, Pdo\\Firebird::REPEATABLE_READ, or Pdo\\Firebird::SERIALIZABLE)",
    )
}

fn connection_failed(interp: &Interp, code: i64, message: &[u8]) -> Unwind {
    let mut text = format!("SQLSTATE[HY000] [{code}] ").into_bytes();
    text.extend_from_slice(message);
    let thrown = pdo::throw(interp, text);
    if let Unwind::Throw(object) = &thrown {
        interp.set_throwable_property(object, "code", Value::Int(code));
    }
    thrown
}

pub fn connect(
    interp: &Interp,
    source: &[u8],
    user: Option<&[u8]>,
    password: Option<&[u8]>,
    options: Option<&Array>,
) -> Result<Box<dyn Connection>> {
    let [name, charset, role, dialect, dsn_user, dsn_password] =
        data_source(source, ["dbname", "charset", "role", "dialect", "user", "password"]);
    let writable = pdo::option_long(options, WRITABLE_TRANSACTION, 1) != 0;
    let isolation = pdo::option_long(options, TRANSACTION_ISOLATION_LEVEL, REPEATABLE_READ);
    if !(READ_COMMITTED..=SERIALIZABLE).contains(&isolation) {
        return Err(isolation_error(interp));
    }
    let autocommit = pdo::option_long(options, pdo::ATTR_AUTOCOMMIT, 1) != 0;

    let user = user.or(dsn_user.as_deref());
    let password = password.or(dsn_password.as_deref());
    let mut parameters = vec![DPB_VERSION];
    let fields = [
        (DPB_USER_NAME, "user", user),
        (DPB_PASSWORD, "password", password),
        (DPB_CHARSET, "charset", charset.as_deref()),
        (DPB_ROLE, "role", role.as_deref()),
    ];
    for (code, field, value) in fields {
        let Some(value) = value else { continue };
        let value = value.split(|&b| b == 0).next().unwrap_or_default();
        // PHP builds the block in 256 bytes.
        if value.len() + 2 >= 256 - parameters.len() {
            return Err(pdo::throw(interp, format!("Firebird database parameter \"{field}\" is too long")));
        }
        parameters.extend_from_slice(&[code, value.len() as u8]);
        parameters.extend_from_slice(value);
    }
    let dialect = dialect.map_or(DIALECT, |d| (convert::to_int(&Value::str(d)) & 3) as u16);

    let database = fb::Database::attach(&name.unwrap_or_default(), &parameters)
        .map_err(|error| connection_failed(interp, error.code, &error.first))?;
    let server = Server {
        database,
        autocommit: Cell::new(autocommit),
        in_transaction: Cell::new(false),
        writable: Cell::new(writable),
        isolation: Cell::new(isolation),
        date_format: RefCell::new(b"%Y-%m-%d".to_vec()),
        time_format: RefCell::new(b"%H:%M:%S".to_vec()),
        timestamp_format: RefCell::new(b"%Y-%m-%d %H:%M:%S".to_vec()),
        dialect,
        fetch_table_names: Cell::new(false),
        last_error: RefCell::new(None),
    };
    if autocommit && server.start(true).is_err() {
        let (code, message) = server.last_error.borrow().clone().unwrap_or_default();
        return Err(connection_failed(interp, code, &message));
    }
    Ok(Box::new(FirebirdConnection(Rc::new(server))))
}

struct FirebirdConnection(Rc<Server>);

impl Connection for FirebirdConnection {
    fn prepare(&self, _interp: &Interp, sql: &[u8], _options: Option<&Array>) -> Op<Box<dyn Statement>> {
        Ok(Box::new(statement::FirebirdStatement::prepare(self.0.clone(), sql)?))
    }

    fn exec(&self, _interp: &Interp, sql: &[u8]) -> Op<i64> {
        let server = &self.0;
        let (mut statement, mut output, _) = server.prepare(sql)?;
        output.allocate_output();
        statement
            .execute_returning(&server.database, None, &mut output)
            .map_err(|error| server.failed(error))?;
        let rows = statement.affected_rows().map_err(|error| server.failed(error))?;
        let Some(rows) = rows else {
            return Err(Fail::Quiet);
        };
        server.autocommit()?;
        Ok(rows)
    }

    fn quote(&self, _interp: &Interp, text: &[u8], _kind: i64, _error_mode: i64) -> Op<Vec<u8>> {
        let mut quoted = vec![b'\''];
        for &b in text {
            quoted.push(b);
            if b == b'\'' {
                quoted.push(b);
            }
        }
        quoted.push(b'\'');
        Ok(quoted)
    }

    fn begin(&self, _interp: &Interp) -> Op<()> {
        let server = &self.0;
        if server.autocommit.get() && server.database.has_transaction() {
            server.commit()?;
        }
        server.start(false)?;
        server.in_transaction.set(true);
        Ok(())
    }

    fn commit(&self, _interp: &Interp) -> Op<()> {
        self.0.commit()?;
        self.0.ended()
    }

    fn roll_back(&self, _interp: &Interp) -> Op<()> {
        self.0.database.roll_back().map_err(|error| self.0.failed(error))?;
        self.0.ended()
    }

    fn in_transaction(&self) -> bool {
        self.0.in_transaction.get()
    }

    fn release(&self) {
        if self.0.in_transaction.get() && self.0.database.roll_back().is_ok() {
            let _ = self.0.ended();
        }
    }

    fn set_attribute(&self, interp: &Interp, attribute: i64, value: &Value) -> Op<bool> {
        let server = &self.0;
        let refuse_open = |what: &str| {
            Fail::Pdo("HY000", format!("Cannot change {what} while a transaction is already open"))
        };
        match attribute {
            pdo::ATTR_AUTOCOMMIT => {
                let on = pdo::bool_attribute(interp, value)?;
                if server.in_transaction.get() {
                    return Err(refuse_open("autocommit mode"));
                }
                if server.autocommit.get() != on {
                    if on && !server.database.has_transaction() {
                        server.start(true)?;
                    } else if !on && server.database.has_transaction() {
                        server.commit()?;
                    }
                    server.autocommit.set(on);
                }
            }
            pdo::ATTR_FETCH_TABLE_NAMES => server.fetch_table_names.set(pdo::bool_attribute(interp, value)?),
            ATTR_DATE_FORMAT | ATTR_TIME_FORMAT | ATTR_TIMESTAMP_FORMAT => {
                let format = interp.to_string(value)?.to_vec();
                let slot = match attribute {
                    ATTR_DATE_FORMAT => &server.date_format,
                    ATTR_TIME_FORMAT => &server.time_format,
                    _ => &server.timestamp_format,
                };
                *slot.borrow_mut() = format;
            }
            TRANSACTION_ISOLATION_LEVEL => {
                let level = pdo::long_attribute(interp, value)?;
                if server.in_transaction.get() {
                    return Err(refuse_open("transaction isolation level"));
                }
                if !(READ_COMMITTED..=SERIALIZABLE).contains(&level) {
                    return Err(Fail::Raised(isolation_error(interp)));
                }
                // The next transaction of the script's takes it.
                server.isolation.set(level);
            }
            WRITABLE_TRANSACTION => {
                let writable = pdo::bool_attribute(interp, value)?;
                if server.in_transaction.get() {
                    return Err(refuse_open("access mode"));
                }
                if server.writable.get() != writable {
                    server.writable.set(writable);
                    if server.autocommit.get() {
                        let mut done = Ok(());
                        if server.database.has_transaction() {
                            done = server.commit();
                        }
                        let done = done.and_then(|()| server.start(true));
                        if done.is_err() {
                            server.writable.set(!writable);
                        }
                        done?;
                    }
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn attribute(&self, _interp: &Interp, attribute: i64) -> Op<Option<Value>> {
        let server = &self.0;
        let format = |slot: &RefCell<Vec<u8>>| Value::str(slot.borrow().clone());
        Ok(Some(match attribute {
            pdo::ATTR_AUTOCOMMIT => Value::Bool(server.autocommit.get()),
            pdo::ATTR_CONNECTION_STATUS => Value::Bool(server.database.server_version().is_some()),
            pdo::ATTR_CLIENT_VERSION => Value::str(fb::client_version()),
            pdo::ATTR_SERVER_VERSION | pdo::ATTR_SERVER_INFO => {
                let Some(lines) = server.database.server_version() else {
                    return Err(Fail::Driver("HY000".into()));
                };
                let mut text = lines.join(&b' ');
                // PHP collects the lines in 512 bytes.
                text.truncate(511);
                Value::str(text)
            }
            pdo::ATTR_FETCH_TABLE_NAMES => Value::Bool(server.fetch_table_names.get()),
            ATTR_DATE_FORMAT => format(&server.date_format),
            ATTR_TIME_FORMAT => format(&server.time_format),
            ATTR_TIMESTAMP_FORMAT => format(&server.timestamp_format),
            TRANSACTION_ISOLATION_LEVEL => Value::Int(server.isolation.get()),
            WRITABLE_TRANSACTION => Value::Bool(server.writable.get()),
            _ => return Ok(None),
        }))
    }

    fn last_insert_id(&self, _interp: &Interp, _name: Option<&[u8]>) -> Op<Vec<u8>> {
        Err(Fail::Pdo("IM001", "driver does not support lastInsertId()".into()))
    }

    fn error_info(&self) -> Option<(i64, Vec<u8>)> {
        self.0.last_error.borrow().clone()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The version of the programming interface, 40 for Firebird 4.0, as the
/// client library's version says.
fn api_version(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    let version = fb::client_version();
    let text = String::from_utf8_lossy(&version);
    let number = text.split_once("Firebird ").and_then(|(_, rest)| {
        let mut parts = rest.split(|c: char| !c.is_ascii_digit());
        let major: i64 = parts.next()?.parse().ok()?;
        let minor: i64 = parts.next()?.parse().ok()?;
        Some(major * 10 + minor)
    });
    Ok(Value::Int(number.unwrap_or(30)))
}

fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_method(table, "Pdo\\Firebird::getApiVersion", "", 0, api_version);
}
