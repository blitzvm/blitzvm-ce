//! The ODBC driver of PDO and the class `Pdo\Odbc`, over unixODBC.
//
// A port of `ext/pdo_odbc/odbc_driver.c` of php-src 8.6, Copyright (c) The PHP Group
// and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: Wez Furlong.

mod statement;

use crate::control::{Result, Unwind};
use crate::ext::optional::Extension;
use crate::ext::pdo::{self, Connection, Fail, Op, Statement};
use crate::interp::Interp;
use blitz_odbc as odbc;
use blitz_runtime::{convert, Array, Key, Value};
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "PDO_ODBC",
    listed: true,
    functions: |_| {},
    methods: |_| {},
    prelude: include_str!("pdo_odbc.php"),
    constants: "PDO_ODBC_TYPE\tstring\tunixODBC",
    ini: &[],
    owns: |_| false,
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

const ATTR_USE_CURSOR_LIBRARY: i64 = 1000;
const ATTR_ASSUME_UTF8: i64 = 1001;

/// An open connection, shared by the driver and its statements.
struct Server {
    odbc: Rc<odbc::Connection>,
    /// The code and message of the last error.
    last_error: RefCell<Option<(i64, Vec<u8>)>>,
    /// Its SQLSTATE, which `errorInfo` repeats at its end.
    last_state: RefCell<String>,
    auto_commit: Cell<bool>,
    in_transaction: Cell<bool>,
    assume_utf8: Cell<bool>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.odbc.end_transaction(false);
    }
}

/// The state of the first record, and its code and message with the call that
/// failed (`pdo_odbc_fetch_error_func`, which also names a place in PHP's own
/// source; there is none to name here).
fn described(record: Option<odbc::Diagnostic>, what: &str) -> (String, i64, Option<Vec<u8>>) {
    let Some(record) = record else {
        return ("HY000".into(), 0, None);
    };
    let message = (!record.message.is_empty()).then(|| {
        let mut text = record.message.clone();
        let place = format!(" ({what}[{}])", record.native);
        text.extend_from_slice(place.as_bytes());
        text
    });
    (record.state, record.native.into(), message)
}

impl Server {
    /// Keeps what went wrong with the connection, or with a statement.
    fn failed(&self, what: &str, statement: Option<&odbc::Statement>) -> Fail {
        let record = match statement {
            Some(statement) => {
                let first = statement.diagnostic(1);
                // SQL Server wants every record read (those of PRINT too).
                let _ = (2..64).take_while(|&number| statement.diagnostic(number).is_some()).count();
                first
            }
            None => self.odbc.diagnostic(),
        };
        let (state, code, message) = described(record, what);
        *self.last_error.borrow_mut() = message.map(|message| (code, message));
        self.last_state.borrow_mut().clone_from(&state);
        Fail::Driver(state)
    }

    fn switch_autocommit(&self, on: bool) -> bool {
        self.odbc.set_attribute(odbc::ATTR_AUTOCOMMIT, usize::from(on)) == odbc::SUCCESS
    }

    /// Ends the transaction and goes back to the autocommit mode.
    fn end(&self, commit: bool) -> Op<()> {
        let code = self.odbc.end_transaction(commit);
        if code != odbc::SUCCESS {
            let what = if commit { "SQLEndTran: Commit" } else { "SQLEndTran: Rollback" };
            let fail = self.failed(what, None);
            if code != odbc::SUCCESS_WITH_INFO {
                return Err(fail);
            }
        }
        self.in_transaction.set(false);
        if self.auto_commit.get() && !self.switch_autocommit(true) {
            return Err(self.failed("SQLSetConnectAttr AUTOCOMMIT = ON", None));
        }
        Ok(())
    }
}

/// The exception of a connection that could not be made.
fn refused(interp: &Interp, record: Option<odbc::Diagnostic>, what: &str) -> Unwind {
    let (state, code, message) = match record {
        Some(record) => (record.state, record.native, record.message),
        None => ("HY000".into(), 0, Vec::new()),
    };
    let mut text = format!("SQLSTATE[{state}] {what}: {code} ").into_bytes();
    text.extend_from_slice(&message);
    let thrown = pdo::throw(interp, text);
    if let Unwind::Throw(object) = &thrown {
        interp.set_throwable_property(object, "code", Value::Int(code.into()));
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
    let option = |attribute: i64| options.and_then(|o| o.get(&Key::Int(attribute)));
    let auto_commit = option(pdo::ATTR_AUTOCOMMIT).is_none_or(|v| convert::to_int(&v) != 0);
    let Some(connection) = odbc::Connection::new(3) else {
        return Err(refused(interp, None, "SQLAllocHandle: ENV"));
    };
    if connection.set_attribute(odbc::ATTR_AUTOCOMMIT, usize::from(auto_commit)) != odbc::SUCCESS {
        return Err(refused(interp, connection.diagnostic(), "SQLSetConnectAttr AUTOCOMMIT"));
    }
    let cursors = option(ATTR_USE_CURSOR_LIBRARY).map_or(odbc::CUR_USE_IF_NEEDED, |v| convert::to_int(&v));
    if connection.set_attribute(odbc::ATTR_ODBC_CURSORS, cursors as usize) != odbc::SUCCESS
        && cursors != odbc::CUR_USE_IF_NEEDED
    {
        return Err(refused(interp, connection.diagnostic(), "SQLSetConnectAttr SQL_ODBC_CURSORS"));
    }
    // A connection string may have "=" but no ";", as in "DSN=PHP".
    let (code, what) = if source.contains(&b'=') {
        let string = odbc::connstr::with_credentials(source, user, password);
        (connection.driver_connect(&string), "SQLDriverConnect")
    } else {
        // unixODBC's pooling compares the credentials and needs both.
        let code = connection.connect(source, Some(user.unwrap_or_default()), Some(password.unwrap_or_default()));
        (code, "SQLConnect")
    };
    if !odbc::succeeded(code) {
        return Err(refused(interp, connection.diagnostic(), what));
    }
    Ok(Box::new(OdbcConnection(Rc::new(Server {
        odbc: Rc::new(connection),
        last_error: RefCell::new(None),
        last_state: RefCell::default(),
        auto_commit: Cell::new(auto_commit),
        in_transaction: Cell::new(false),
        assume_utf8: Cell::new(false),
    }))))
}

struct OdbcConnection(Rc<Server>);

impl Connection for OdbcConnection {
    fn prepare(&self, _interp: &Interp, sql: &[u8], options: Option<&Array>) -> Op<Box<dyn Statement>> {
        Ok(Box::new(statement::OdbcStatement::prepare(self.0.clone(), sql, options)?))
    }

    fn exec(&self, _interp: &Interp, sql: &[u8]) -> Op<i64> {
        let server = &self.0;
        let Ok(mut statement) = server.odbc.statement() else {
            return Err(server.failed("SQLAllocHandle: STMT", None));
        };
        let code = statement.execute_direct(sql);
        // A searched update or delete that changes nothing.
        if code == odbc::NO_DATA {
            return Ok(0);
        }
        if !odbc::succeeded(code) {
            return Err(server.failed("SQLExecDirect", Some(&statement)));
        }
        Ok(statement.row_count().max(0))
    }

    fn quote(&self, _interp: &Interp, _text: &[u8], _kind: i64, _error_mode: i64) -> Op<Vec<u8>> {
        Err(Fail::Pdo("IM001", "driver does not support quoting".into()))
    }

    fn begin(&self, _interp: &Interp) -> Op<()> {
        // Autocommit has to be off for a transaction.
        if self.0.auto_commit.get() && !self.0.switch_autocommit(false) {
            return Err(self.0.failed("SQLSetConnectAttr AUTOCOMMIT = OFF", None));
        }
        self.0.in_transaction.set(true);
        Ok(())
    }

    fn commit(&self, _interp: &Interp) -> Op<()> {
        self.0.end(true)
    }

    fn roll_back(&self, _interp: &Interp) -> Op<()> {
        self.0.end(false)
    }

    fn in_transaction(&self) -> bool {
        self.0.in_transaction.get()
    }

    fn release(&self) {
        if self.0.in_transaction.get() {
            let _ = self.0.end(false);
        }
    }

    fn set_attribute(&self, interp: &Interp, attribute: i64, value: &Value) -> Op<bool> {
        let server = &self.0;
        match attribute {
            ATTR_ASSUME_UTF8 => server.assume_utf8.set(pdo::bool_attribute(interp, value)?),
            pdo::ATTR_AUTOCOMMIT => {
                let on = pdo::bool_attribute(interp, value)?;
                if server.in_transaction.get() {
                    let detail = "Cannot change autocommit mode while a transaction is already open";
                    return Err(Fail::Pdo("HY000", detail.into()));
                }
                if server.auto_commit.get() != on {
                    server.auto_commit.set(on);
                    if !server.switch_autocommit(on) {
                        let what = if on {
                            "SQLSetConnectAttr AUTOCOMMIT = ON"
                        } else {
                            "SQLSetConnectAttr AUTOCOMMIT = OFF"
                        };
                        return Err(server.failed(what, None));
                    }
                }
            }
            // Not taken; PHP sets no error state, so nothing is raised.
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn attribute(&self, _interp: &Interp, attribute: i64) -> Op<Option<Value>> {
        let server = &self.0;
        let info = |kind: u16| match server.odbc.info_text(kind) {
            Some(text) => Ok(Some(Value::str(text))),
            // False, with no error raised.
            None => Err(Fail::Quiet),
        };
        Ok(match attribute {
            pdo::ATTR_CLIENT_VERSION => Some(Value::from("ODBC-unixODBC")),
            pdo::ATTR_SERVER_VERSION => info(odbc::DBMS_VER)?,
            pdo::ATTR_SERVER_INFO => info(odbc::DBMS_NAME)?,
            ATTR_ASSUME_UTF8 => Some(Value::Bool(server.assume_utf8.get())),
            pdo::ATTR_AUTOCOMMIT => Some(Value::Bool(server.auto_commit.get())),
            _ => None,
        })
    }

    fn last_insert_id(&self, _interp: &Interp, _name: Option<&[u8]>) -> Op<Vec<u8>> {
        Err(Fail::Pdo("IM001", "driver does not support lastInsertId()".into()))
    }

    fn error_info(&self) -> Option<(i64, Vec<u8>)> {
        self.0.last_error.borrow().clone()
    }

    fn error_extra(&self) -> Vec<Value> {
        vec![Value::str(self.0.last_state.borrow().clone().into_bytes())]
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
