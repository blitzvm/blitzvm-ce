//! The PostgreSQL driver of PDO and the class `Pdo\Pgsql`, over libpq.
//
// A port of `ext/pdo_pgsql/pgsql_driver.c` of php-src 8.6, Copyright (c) The
// PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Edin Kadribasic, Ilia Alshanetsky.

mod methods;
mod statement;

use methods::read_large_object;

use crate::control::{Result, Unwind};
use crate::ext::optional::Extension;
use crate::ext::pdo::{self, Connection, Fail, Op, Statement};
use crate::ext::standard::file::close_resource;
use crate::interp::Interp;
use blitz_pq as pq;
use blitz_runtime::{convert, Array, Key, Resource, Value};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::LazyLock;

pub const EXTENSION: Extension = Extension {
    name: "pdo_pgsql",
    listed: true,
    functions: |_| {},
    methods: methods::methods,
    prelude: PRELUDE,
    constants: "",
    ini: &[],
    owns: |_| false,
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

const PRELUDE: &str = include_str!("pdo_pgsql.php");

/// The class as this libpq gives it: `ATTR_CHUNK_SIZE` is only there with
/// chunked rows.
pub fn prelude() -> &'static str {
    static WITHOUT: LazyLock<String> =
        LazyLock::new(|| PRELUDE.replace("    public const int ATTR_CHUNK_SIZE = 1002;\n", "\n"));
    if pq::has_chunked_rows() { PRELUDE } else { &WITHOUT }
}

const ATTR_PREFETCH: i64 = 1;
const ATTR_DISABLE_PREPARES: i64 = 1000;
const ATTR_RESULT_MEMORY_SIZE: i64 = 1001;
const ATTR_CHUNK_SIZE: i64 = 1002;
const CONNECT_TIMEOUT: i64 = 30;

/// An open connection, shared by the driver, its statements and its large
/// object streams.
pub struct Server {
    pq: pq::Connection,
    /// The status and message of the last error.
    last_error: RefCell<Option<(i64, Vec<u8>)>>,
    notice_callback: RefCell<Option<Value>>,
    emulate: Cell<bool>,
    disable_prepares: Cell<bool>,
    lazy: Cell<bool>,
    chunk_size: Cell<i64>,
    /// The prepared statements the server still has.
    prepared: RefCell<Vec<Vec<u8>>>,
    /// Numbers for the names of prepared statements and cursors.
    counter: Cell<u32>,
    /// The statement whose rows are still arriving, or 0.
    running: Cell<u64>,
    /// What the statement executed last holds, which one fetching its rows
    /// as they arrive takes away.
    last: RefCell<Option<statement::Held>>,
    /// The streams of large objects, with their OIDs. They end with the
    /// transaction.
    lobs: RefCell<Vec<(Weak<Resource>, u32)>>,
    statements: Cell<u64>,
}

/// A message of the server without its line end.
fn trimmed(message: &[u8]) -> Vec<u8> {
    let mut end = message.len();
    if end > 2 && matches!(message[end - 2], b'\r' | b'\n') && message[end - 1] == b'.' {
        end -= 1;
    }
    while end > 0 && matches!(message[end - 1], b'\r' | b'\n') {
        end -= 1;
    }
    message[..end].to_vec()
}

fn sqlstate(result: Option<&pq::QueryResult>) -> Option<String> {
    let field = result?.error_field(b'C')?;
    Some(String::from_utf8_lossy(&field).into_owned())
}

impl Server {
    /// Keeps what went wrong.
    fn failed(&self, status: i32, state: Option<String>) -> Fail {
        let message = self.pq.error_message();
        *self.last_error.borrow_mut() = Some((i64::from(status), trimmed(&message)));
        Fail::Driver(state.filter(|s| s.len() == 5).unwrap_or_else(|| "HY000".into()))
    }

    fn failed_result(&self, result: Option<&pq::QueryResult>) -> Fail {
        let status = result.map_or(pq::FATAL_ERROR, pq::QueryResult::status);
        self.failed(status, sqlstate(result))
    }

    /// Hands the messages the server has sent to the script's callback.
    fn notices(&self, interp: &Interp) -> Result<()> {
        for message in self.pq.take_notices() {
            let callback = self.notice_callback.borrow().clone();
            if let Some(callback) = callback {
                interp.call_value(&callback, vec![Value::str(message)])?;
            }
        }
        Ok(())
    }

    fn exec(&self, interp: &Interp, sql: &[u8]) -> Op<pq::QueryResult> {
        let in_transaction = self.in_transaction();
        let result = self.pq.exec(sql);
        self.notices(interp)?;
        match result {
            Some(result) if matches!(result.status(), pq::COMMAND_OK | pq::TUPLES_OK) => {
                self.transaction_over(interp, in_transaction)?;
                Ok(result)
            }
            result => Err(self.failed_result(result.as_ref())),
        }
    }

    /// Refuses in words of the driver's own.
    fn refuse(&self, message: &str) -> Fail {
        *self.last_error.borrow_mut() = Some((i64::from(pq::FATAL_ERROR), message.into()));
        Fail::Driver("HY000".into())
    }

    /// Closes the large object streams if a transaction has just ended.
    fn transaction_over(&self, interp: &Interp, was_in_one: bool) -> Result<()> {
        if was_in_one && !self.in_transaction() {
            let streams = std::mem::take(&mut *self.lobs.borrow_mut());
            for (stream, _) in streams.iter().rev() {
                if let Some(stream) = stream.upgrade() {
                    close_resource(interp, &stream)?;
                }
            }
        }
        Ok(())
    }

    /// Reads away what is still to come, ending a `COPY` left open.
    fn drain(&self) {
        while let Some(result) = self.pq.get_result() {
            let status = result.status();
            if matches!(status, pq::COPY_IN | pq::COPY_BOTH) {
                let error: Option<&[u8]> = (status == pq::COPY_IN).then_some(b"COPY terminated by PDO");
                if self.pq.put_copy_end(error) < 0 {
                    break;
                }
            }
            if matches!(status, pq::COPY_OUT | pq::COPY_BOTH) {
                let end = loop {
                    if let Err(end) = self.pq.get_copy_data(false) {
                        break end;
                    }
                };
                if end < -1 {
                    break;
                }
            }
        }
        self.running.set(0);
    }

    /// The text as a literal; None if the library cannot escape it.
    fn literal(&self, text: &[u8], kind: i64) -> Option<Vec<u8>> {
        let escaped = if kind & 0xFFFF == pdo::PARAM_LOB {
            self.pq.escape_bytea(text)?
        } else {
            self.pq.escape_string(text)?
        };
        Some([b"'", &escaped[..], b"'"].concat())
    }

    fn in_transaction(&self) -> bool {
        self.pq.transaction_status() > pq::TRANSACTION_IDLE
    }

    /// Takes a prepared statement off the server: by the protocol, or with a
    /// libpq before 17 by `DEALLOCATE`.
    fn close_statement(&self, name: &[u8]) {
        let result = if pq::has_close_prepared() {
            self.pq.close_prepared(name)
        } else {
            self.pq.exec(&[&b"DEALLOCATE "[..], name].concat())
        };
        // In a failed transaction it stays, until the connection is released.
        if result.is_some_and(|r| r.status() == pq::COMMAND_OK) {
            self.prepared.borrow_mut().retain(|kept| kept != name);
        }
    }

    /// Closes a cursor; true if it is gone.
    fn close_cursor_named(&self, name: &str) -> bool {
        if pq::has_close_portal() {
            return self.pq.close_portal(name.as_bytes()).is_some_and(|r| r.status() == pq::COMMAND_OK);
        }
        // `CLOSE` of a cursor that is no longer there fails, which must not
        // abort a transaction of the script (`pdo_pgsql_try_cmd`).
        let close = format!("CLOSE {name}");
        let result = match self.pq.transaction_status() {
            pq::TRANSACTION_ACTIVE | pq::TRANSACTION_INERROR => None,
            pq::TRANSACTION_INTRANS => {
                let guarded =
                    format!("SAVEPOINT pdo_pgsql_savepoint; {close}; RELEASE SAVEPOINT pdo_pgsql_savepoint;");
                let result = self.pq.exec(guarded.as_bytes());
                if !result.as_ref().is_some_and(|r| r.status() == pq::COMMAND_OK) {
                    let _ = self.pq.exec(
                        b"ROLLBACK TO SAVEPOINT pdo_pgsql_savepoint; RELEASE SAVEPOINT pdo_pgsql_savepoint",
                    );
                }
                result
            }
            _ => self.pq.exec(close.as_bytes()),
        };
        // 34000: invalid_cursor_name.
        result.is_some_and(|r| r.status() == pq::COMMAND_OK || sqlstate(Some(&r)).is_some_and(|s| s == "34000"))
    }
}

/// The text with the characters that end a quoted setting escaped.
fn escape_setting(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    for &b in text {
        if matches!(b, b'\\' | b'\'') {
            out.push(b'\\');
        }
        out.push(b);
    }
    out
}

pub fn connect(
    interp: &Interp,
    source: &[u8],
    user: Option<&[u8]>,
    password: Option<&[u8]>,
    options: Option<&Array>,
) -> Result<Box<dyn Connection>> {
    let mut conninfo: Vec<u8> = source.iter().map(|&b| if b == b';' { b' ' } else { b }).collect();
    let option = |attribute: i64| options.and_then(|o| o.get(&Key::Int(attribute)));
    let timeout = option(pdo::ATTR_TIMEOUT).map_or(CONNECT_TIMEOUT, |v| convert::to_int(&v));
    let given = |name: &[u8]| source.windows(name.len()).any(|w| w == name);
    let (has_user, has_password) = (given(b"user="), given(b"password="));
    conninfo.extend_from_slice(format!(" connect_timeout={timeout}").as_bytes());
    for (name, value, present) in [("user", user, has_user), ("password", password, has_password)] {
        if let Some(value) = value.filter(|_| !present) {
            conninfo.extend_from_slice(format!(" {name}='").as_bytes());
            conninfo.extend_from_slice(&escape_setting(value));
            conninfo.push(b'\'');
        }
    }
    let connection = pq::Connection::open(&conninfo);
    let connection = match connection {
        Some(connection) if connection.status() == pq::CONNECTION_OK => connection,
        failed => {
            let message = failed.map_or_else(Vec::new, |c| trimmed(&c.error_message()));
            return Err(pdo::connect_error(interp, "08006", i64::from(pq::FATAL_ERROR), &message));
        }
    };
    let server = Server {
        pq: connection,
        last_error: RefCell::new(None),
        notice_callback: RefCell::new(None),
        emulate: Cell::new(false),
        disable_prepares: Cell::new(false),
        lazy: Cell::new(false),
        chunk_size: Cell::new(0),
        prepared: RefCell::default(),
        counter: Cell::new(0),
        running: Cell::new(0),
        last: RefCell::default(),
        lobs: RefCell::default(),
        statements: Cell::new(0),
    };
    Ok(Box::new(PgsqlConnection(Rc::new(server))))
}

struct PgsqlConnection(Rc<Server>);

fn chunk_size(interp: &Interp, size: i64) -> std::result::Result<i64, Unwind> {
    if size < 0 || i32::try_from(size).is_err() {
        let message = format!("Pdo\\Pgsql::ATTR_CHUNK_SIZE must be between 0 and {}", i32::MAX);
        return Err(interp.value_error(message));
    }
    Ok(size)
}

impl Connection for PgsqlConnection {
    fn prepare(&self, interp: &Interp, sql: &[u8], options: Option<&Array>) -> Op<Box<dyn Statement>> {
        let statement = statement::PgsqlStatement::prepare(interp, self.0.clone(), sql, options)?;
        Ok(Box::new(statement))
    }

    fn exec(&self, interp: &Interp, sql: &[u8]) -> Op<i64> {
        let result = self.0.exec(interp, sql)?;
        Ok(if result.status() == pq::COMMAND_OK { result.command_tuples() } else { 0 })
    }

    fn quote(&self, _interp: &Interp, text: &[u8], kind: i64, _error_mode: i64) -> Op<Vec<u8>> {
        self.0.literal(text, kind).ok_or(Fail::Quiet)
    }

    fn begin(&self, interp: &Interp) -> Op<()> {
        self.0.exec(interp, b"BEGIN").map(drop)
    }

    fn commit(&self, interp: &Interp) -> Op<()> {
        self.0.exec(interp, b"COMMIT").map(drop)
    }

    fn roll_back(&self, interp: &Interp) -> Op<()> {
        self.0.exec(interp, b"ROLLBACK").map(drop)
    }

    fn in_transaction(&self) -> bool {
        self.0.in_transaction()
    }

    // `pgsql_handle_rollback` and `pdo_pgsql_request_shutdown`.
    fn release(&self) {
        let server = &self.0;
        if server.in_transaction() {
            let _ = server.pq.exec(b"ROLLBACK");
            server.lobs.borrow_mut().clear();
        }
        for name in server.prepared.take() {
            server.close_statement(&name);
        }
        let result = server.pq.exec(
            b"CLOSE ALL; SET SESSION AUTHORIZATION DEFAULT; RESET ALL; UNLISTEN *; \
              SELECT pg_advisory_unlock_all(); DISCARD TEMP; DISCARD SEQUENCES",
        );
        if !result.is_some_and(|r| r.status() == pq::COMMAND_OK) && server.pq.status() == pq::CONNECTION_OK {
            server.pq.reset();
        }
        server.pq.take_notices();
        let callback = server.notice_callback.take();
        drop(callback);
    }

    fn set_attribute(&self, interp: &Interp, attribute: i64, value: &Value) -> Op<bool> {
        match attribute {
            pdo::ATTR_EMULATE_PREPARES => self.0.emulate.set(pdo::bool_attribute(interp, value)?),
            ATTR_DISABLE_PREPARES => self.0.disable_prepares.set(pdo::bool_attribute(interp, value)?),
            ATTR_PREFETCH => {
                self.0.lazy.set(!pdo::bool_attribute(interp, value)?);
                self.0.chunk_size.set(0);
            }
            ATTR_CHUNK_SIZE if pq::has_chunked_rows() => {
                let size = pdo::long_attribute(interp, value)?;
                self.0.chunk_size.set(chunk_size(interp, size)?);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn attribute(&self, _interp: &Interp, attribute: i64) -> Op<Option<Value>> {
        let server = &self.0;
        let status = |name: &str| server.pq.parameter_status(name).unwrap_or_default();
        Ok(Some(match attribute {
            pdo::ATTR_EMULATE_PREPARES => Value::Bool(server.emulate.get()),
            ATTR_DISABLE_PREPARES => Value::Bool(server.disable_prepares.get()),
            ATTR_CHUNK_SIZE if pq::has_chunked_rows() => Value::Int(server.chunk_size.get()),
            pdo::ATTR_CLIENT_VERSION => Value::from(library_version().as_str()),
            pdo::ATTR_SERVER_VERSION => Value::str(status("server_version")),
            pdo::ATTR_CONNECTION_STATUS => Value::from(if server.pq.status() == pq::CONNECTION_OK {
                "Connection OK; waiting to send."
            } else {
                "Bad connection."
            }),
            pdo::ATTR_SERVER_INFO => {
                let mut text = format!("PID: {}", server.pq.backend_pid()).into_bytes();
                for (label, name) in [
                    ("Client Encoding", "client_encoding"),
                    ("Is Superuser", "is_superuser"),
                    ("Session Authorization", "session_authorization"),
                    ("Date Style", "DateStyle"),
                ] {
                    text.extend_from_slice(format!("; {label}: ").as_bytes());
                    text.extend_from_slice(&status(name));
                }
                Value::str(text)
            }
            _ => return Ok(None),
        }))
    }

    fn last_insert_id(&self, interp: &Interp, name: Option<&[u8]>) -> Op<Vec<u8>> {
        let result = match name {
            None => self.0.pq.exec(b"SELECT LASTVAL()"),
            Some(name) => self.0.pq.exec_params(b"SELECT CURRVAL($1)", &[pq::Parameter::Text(name.to_vec())]),
        };
        self.0.notices(interp)?;
        match result {
            Some(result) if result.status() == pq::TUPLES_OK => Ok(result.value(0, 0).to_vec()),
            result => Err(self.0.failed_result(result.as_ref())),
        }
    }

    fn error_info(&self) -> Option<(i64, Vec<u8>)> {
        self.0.last_error.borrow().clone()
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The library's version as `major.minor`.
pub fn library_version() -> String {
    let version = pq::library_version();
    format!("{}.{}", version / 10000, version % 10000)
}
