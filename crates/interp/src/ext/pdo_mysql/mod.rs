//! The MySQL driver of PDO and the class `Pdo\Mysql`, over the client of
//! `ext/mysqlnd`.
//
// A close port of `ext/pdo_mysql/mysql_driver.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: George Schlossnagle, Wez Furlong, Johannes
// Schlüter.

mod statement;

use crate::builtin::{Args, Builtin};
use crate::control::Result;
use crate::ext::mysqlnd::tls::Wanted;
use crate::ext::mysqlnd::{self, Client, Error, Infile, Options, Reply};
use crate::ext::standard::file::basedir;
use crate::ext::pdo::{self, add_method, Connection, Fail, Op, Statement};
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Key, Value};
use indexmap::IndexMap;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::net::TcpStream;
use std::rc::Rc;

pub const PRELUDE: &str = include_str!("pdo_mysql.php");

const ATTR_BUFFERED: i64 = 1000;
const ATTR_LOCAL_INFILE: i64 = 1001;
const ATTR_INIT_COMMAND: i64 = 1002;
const ATTR_FOUND_ROWS: i64 = 1004;
const ATTR_IGNORE_SPACE: i64 = 1005;
const ATTR_SSL_KEY: i64 = 1006;
const ATTR_SSL_CERT: i64 = 1007;
const ATTR_SSL_CA: i64 = 1008;
const ATTR_SSL_CAPATH: i64 = 1009;
const ATTR_SSL_CIPHER: i64 = 1010;
const ATTR_SSL_VERIFY_SERVER_CERT: i64 = 1013;
const ATTR_MULTI_STATEMENTS: i64 = 1012;
const ATTR_LOCAL_INFILE_DIRECTORY: i64 = 1014;
/// What `unread` says when the rows nobody will fetch are those of `exec`.
const EXEC_ROWS: u64 = u64::MAX;
const CONNECT_TIMEOUT: i64 = 30;
/// What mysqlnd calls itself.
const CLIENT_VERSION: &str = "mysqlnd 8.6.1";

/// An open connection, shared by the driver and its statements.
pub struct Server {
    client: RefCell<Client>,
    /// The number and message of the last error.
    last_error: RefCell<Option<(u32, Vec<u8>)>>,
    emulate: Cell<bool>,
    buffered: Cell<bool>,
    national: Cell<bool>,
    table_names: Cell<bool>,
    stringify: Cell<bool>,
    autocommit: Cell<bool>,
    host_info: String,
    /// The statement whose unbuffered rows are not all fetched, or 0.
    unread: Cell<u64>,
    statements: Cell<u64>,
    /// The statement the results still waiting on the connection belong to.
    pending: Cell<u64>,
}

impl Server {
    /// Keeps what went wrong.
    fn failed(&self, error: Error) -> Fail {
        let message = if error.code == 2014 {
            let advice: &[u8] = if self.client.borrow().more_results() {
                b"Cannot execute queries while there are pending result sets. Consider unsetting the previous \
                  PDOStatement or calling PDOStatement::closeCursor()"
            } else {
                b"Cannot execute queries while other unbuffered queries are active.  Consider using \
                  PDOStatement::fetchAll().  Alternatively, if your code is only ever going to run against mysql, \
                  you may enable query buffering by setting the Pdo\\Mysql::ATTR_USE_BUFFERED_QUERY attribute."
            };
            advice.to_vec()
        } else {
            error.message
        };
        *self.last_error.borrow_mut() = Some((error.code, message));
        Fail::Driver(error.state)
    }

    /// Refuses a command while another statement's rows are waiting.
    fn available(&self, statement: u64) -> Op<()> {
        match self.unread.get() {
            unread if unread != 0 && unread != statement => Err(self.failed(Error::out_of_sync())),
            _ => Ok(()),
        }
    }

    /// Takes the outcome of an operation on the client.
    fn done<T>(&self, outcome: std::result::Result<T, Error>) -> Op<T> {
        match outcome {
            Ok(value) => {
                *self.last_error.borrow_mut() = None;
                Ok(value)
            }
            Err(error) => Err(self.failed(error)),
        }
    }

    fn run(&self, sql: &[u8]) -> Op<i64> {
        self.available(0)?;
        let outcome = (|| {
            let mut client = self.client.borrow_mut();
            let Reply::Ok { affected } = client.query(sql)? else {
                // Rows that `exec` cannot hand out stay on the connection
                // (`mysql_handle_doer`).
                self.unread.set(EXEC_ROWS);
                return Ok(0);
            };
            client.drain(false)?;
            Ok(affected as i64)
        })();
        self.done(outcome)
    }

    /// The text as an SQL string literal, with the prefix its kind asks for.
    fn literal(&self, text: &[u8], kind: i64) -> Vec<u8> {
        let binary = kind & pdo::PARAM_LOB == pdo::PARAM_LOB;
        let national = !binary
            && kind & pdo::PARAM_STR_CHAR != pdo::PARAM_STR_CHAR
            && (self.national.get() || kind & pdo::PARAM_STR_NATL == pdo::PARAM_STR_NATL);
        let mut out = Vec::with_capacity(text.len() + 10);
        if binary {
            out.extend_from_slice(b"_binary");
        } else if national {
            out.push(b'N');
        }
        out.push(b'\'');
        let client = self.client.borrow();
        mysqlnd::charset::escape_into(&mut out, text, client.charset, client.no_backslash_escapes());
        out.push(b'\'');
        out
    }
}

/// The value of `name=value;` in a data source, where `;;` in a value stands
/// for one semicolon (`php_pdo_parse_data_source`).
fn settings(source: &[u8]) -> IndexMap<Vec<u8>, Vec<u8>> {
    let mut found = IndexMap::new();
    let end = source.iter().position(|&b| b == 0).unwrap_or(source.len());
    let mut rest = &source[..end];
    while let Some(equals) = rest.iter().position(|&b| b == b'=') {
        let name = rest[..equals].to_vec();
        rest = &rest[equals + 1..];
        let mut value = Vec::new();
        while let Some((&byte, after)) = rest.split_first() {
            rest = after;
            if byte == b';' {
                match after.split_first() {
                    Some((&b';', after)) => rest = after,
                    _ => break,
                }
            }
            value.push(byte);
        }
        found.insert(name, value);
        rest = rest.trim_ascii_start();
    }
    found
}

pub fn connect(
    interp: &Interp,
    source: &[u8],
    user: Option<&[u8]>,
    password: Option<&[u8]>,
    options: Option<&Array>,
) -> Result<Box<dyn Connection>> {
    let settings = settings(source);
    let setting = |name: &str| settings.get(name.as_bytes()).map(Vec::as_slice);
    let option = |attribute: i64| options.and_then(|o| o.get(&Key::Int(attribute)));
    let number = |attribute: i64, default: i64| option(attribute).map_or(default, |v| convert::to_int(&v));

    let host = setting("host").unwrap_or(b"localhost");
    let port = setting("port").map_or(3306, |p| String::from_utf8_lossy(p).trim().parse().unwrap_or(0));
    let default_socket = interp.ini.get("pdo_mysql.default_socket").filter(|s| !s.is_empty());
    let default_socket = default_socket.map_or_else(|| b"/var/run/mysqld/mysqld.sock".to_vec(), |s| s.to_vec());
    let socket = (host == b"localhost").then(|| setting("unix_socket").unwrap_or(&default_socket));
    let mut flags = 0;
    if number(ATTR_FOUND_ROWS, 0) != 0 {
        flags |= mysqlnd::FOUND_ROWS;
    }
    if number(ATTR_IGNORE_SPACE, 0) != 0 {
        flags |= mysqlnd::IGNORE_SPACE;
    }
    if number(ATTR_MULTI_STATEMENTS, 1) != 0 {
        flags |= mysqlnd::MULTI_STATEMENTS;
    }
    let timeout = number(pdo::ATTR_TIMEOUT, CONNECT_TIMEOUT);
    // An attribute that is there asks for TLS, also when it is empty or null
    // (`pdo_attr_strval` in pdo_mysql_handle_factory).
    let text = |attribute: i64| -> Result<Option<Vec<u8>>> {
        option(attribute).map(|v| Ok(interp.to_string(&v)?.to_vec())).transpose()
    };
    let verify = number(ATTR_SSL_VERIFY_SERVER_CERT, -1);
    let wanted = Wanted {
        key: text(ATTR_SSL_KEY)?,
        certificate: text(ATTR_SSL_CERT)?,
        ca: text(ATTR_SSL_CA)?,
        ca_path: text(ATTR_SSL_CAPATH)?,
        ciphers: text(ATTR_SSL_CIPHER)?,
        flag: false,
        verify: (verify != -1).then_some(verify != 0),
    };
    let warn = |notices: Vec<String>| {
        for notice in notices {
            // As the warnings of a failed connection are: a handler that
            // throws is met at the next statement.
            let _ = interp.warning(format!("PDO::__construct(): {}", notice.trim_start_matches(mysqlnd::BARE)));
        }
    };
    let thrown = RefCell::new(Ok(()));
    let secure = |socket: TcpStream| match wanted.handshake(interp, "PDO::__construct", host, socket) {
        Ok(Ok(stream)) => Some(stream),
        Ok(Err(warnings)) => {
            warn(warnings);
            None
        }
        Err(unwind) => {
            let _ = thrown.replace(Err(unwind));
            None
        }
    };
    let connected = Client::connect(&Options {
        host,
        port,
        socket,
        user: user.or_else(|| setting("user")).unwrap_or_default(),
        password: password.or_else(|| setting("password")).unwrap_or_default(),
        database: setting("dbname").unwrap_or_default(),
        flags,
        timeout: u64::try_from(timeout).ok().filter(|&t| t > 0).map(std::time::Duration::from_secs),
        read_timeout: mysqlnd::read_timeout(interp),
        warn: &warn,
        tls: wanted.asked().then_some(&secure),
    });
    thrown.replace(Ok(()))?;
    let failed = |interp: &Interp, error: Error| {
        pdo::connect_error(interp, &error.state, i64::from(error.code), &error.message)
    };
    let mut client = match connected {
        Ok(client) => client,
        Err(error) => return Err(failed(interp, error)),
    };
    let local_infile = number(ATTR_LOCAL_INFILE, 0) != 0;
    let mut directory = None;
    if let Some(value) = option(ATTR_LOCAL_INFILE_DIRECTORY).filter(|v| !v.is_null()) {
        let value = interp.to_string(&value)?.to_vec();
        if basedir::allowed(interp, "PDO::__construct", &value)? {
            directory = Some(value);
        }
    }
    client.infile = Infile { enabled: local_infile, directory, basedir: Some(basedir::Later::new(interp)) };
    // The character set, then what the script wants run first.
    let mut first = Vec::new();
    if let Some(name) = setting("charset") {
        client.charset = mysqlnd::charset::Cset::from_name(&String::from_utf8_lossy(name));
        let mut sql = b"SET NAMES '".to_vec();
        mysqlnd::charset::escape_into(&mut sql, name, mysqlnd::charset::Cset::Single, false);
        sql.push(b'\'');
        first.push(sql);
    }
    if let Some(command) = option(ATTR_INIT_COMMAND) {
        first.push(interp.to_string(&command)?.to_vec());
    }
    for sql in first {
        if let Err(error) = client.query(&sql).and_then(|_| client.drain(false)) {
            return Err(failed(interp, error));
        }
    }
    let host_info = match socket {
        Some(_) => "Localhost via UNIX socket".to_string(),
        None => format!("{} via TCP/IP", String::from_utf8_lossy(host)),
    };
    let server = Server {
        client: RefCell::new(client),
        last_error: RefCell::new(None),
        emulate: Cell::new(number(pdo::ATTR_EMULATE_PREPARES, 1) != 0),
        buffered: Cell::new(number(ATTR_BUFFERED, 1) != 0),
        national: Cell::new(number(pdo::ATTR_DEFAULT_STR_PARAM, 0) == pdo::PARAM_STR_NATL),
        table_names: Cell::new(false),
        stringify: Cell::new(number(pdo::ATTR_STRINGIFY_FETCHES, 0) != 0),
        autocommit: Cell::new(true),
        host_info,
        unread: Cell::new(0),
        pending: Cell::new(0),
        statements: Cell::new(0),
    };
    Ok(Box::new(MysqlConnection(Rc::new(server))))
}

struct MysqlConnection(Rc<Server>);

impl Connection for MysqlConnection {
    fn prepare(&self, interp: &Interp, sql: &[u8], _options: Option<&Array>) -> Op<Box<dyn Statement>> {
        let statement = statement::MysqlStatement::prepare(interp, self.0.clone(), sql)?;
        Ok(Box::new(statement))
    }

    fn exec(&self, _interp: &Interp, sql: &[u8]) -> Op<i64> {
        self.0.run(sql)
    }

    fn quote(&self, _interp: &Interp, text: &[u8], kind: i64, _error_mode: i64) -> Op<Vec<u8>> {
        Ok(self.0.literal(text, kind))
    }

    fn begin(&self, _interp: &Interp) -> Op<()> {
        self.0.run(b"START TRANSACTION").map(|_| ())
    }

    fn commit(&self, _interp: &Interp) -> Op<()> {
        self.0.run(b"COMMIT").map(|_| ())
    }

    fn roll_back(&self, _interp: &Interp) -> Op<()> {
        self.0.run(b"ROLLBACK").map(|_| ())
    }

    fn in_transaction(&self) -> bool {
        self.0.client.borrow().in_transaction()
    }

    // `pdo_mysql_request_shutdown` only frees what the client holds: the
    // session is left as it is.
    fn release(&self) {
        if self.in_transaction() {
            let _ = self.0.run(b"ROLLBACK");
        }
    }

    fn set_attribute(&self, interp: &Interp, attribute: i64, value: &Value) -> Op<bool> {
        let flag = || pdo::bool_attribute(interp, value);
        match attribute {
            pdo::ATTR_AUTOCOMMIT => {
                let on = flag()?;
                if on != self.0.autocommit.get() {
                    self.0.run(if on { b"SET AUTOCOMMIT=1" } else { b"SET AUTOCOMMIT=0" })?;
                    self.0.autocommit.set(on);
                }
            }
            pdo::ATTR_DEFAULT_STR_PARAM => {
                let kind = pdo::long_attribute(interp, value)?;
                self.0.national.set(kind == pdo::PARAM_STR_NATL);
            }
            ATTR_BUFFERED => self.0.buffered.set(flag()?),
            pdo::ATTR_EMULATE_PREPARES => self.0.emulate.set(flag()?),
            pdo::ATTR_FETCH_TABLE_NAMES => self.0.table_names.set(flag()?),
            pdo::ATTR_STRINGIFY_FETCHES => self.0.stringify.set(flag()?),
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn attribute(&self, _interp: &Interp, attribute: i64) -> Op<Option<Value>> {
        let server = &self.0;
        Ok(Some(match attribute {
            pdo::ATTR_CLIENT_VERSION => Value::from(CLIENT_VERSION),
            pdo::ATTR_SERVER_VERSION => Value::str(server.client.borrow().server_version.clone()),
            pdo::ATTR_CONNECTION_STATUS => Value::from(server.host_info.as_str()),
            pdo::ATTR_SERVER_INFO => {
                let statistics = server.client.borrow_mut().statistics();
                Value::str(server.done(statistics)?)
            }
            pdo::ATTR_AUTOCOMMIT => Value::Bool(server.autocommit.get()),
            pdo::ATTR_DEFAULT_STR_PARAM => {
                Value::Int(if server.national.get() { pdo::PARAM_STR_NATL } else { pdo::PARAM_STR_CHAR })
            }
            ATTR_BUFFERED => Value::Bool(server.buffered.get()),
            ATTR_LOCAL_INFILE => Value::Bool(server.client.borrow().infile.enabled),
            ATTR_LOCAL_INFILE_DIRECTORY => {
                server.client.borrow().infile.directory.clone().map_or(Value::Null, Value::str)
            }
            pdo::ATTR_EMULATE_PREPARES => Value::Bool(server.emulate.get()),
            pdo::ATTR_FETCH_TABLE_NAMES => Value::Bool(server.table_names.get()),
            _ => return Ok(None),
        }))
    }

    fn last_insert_id(&self, _interp: &Interp, _name: Option<&[u8]>) -> Op<Vec<u8>> {
        Ok(self.0.client.borrow().insert_id.to_string().into_bytes())
    }

    fn error_info(&self) -> Option<(i64, Vec<u8>)> {
        self.0.last_error.borrow().as_ref().map(|(code, message)| (i64::from(*code), message.clone()))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn is_alive(&self) -> bool {
        // A connection with rows waiting cannot be asked.
        self.0.unread.get() != 0 || self.0.client.borrow_mut().ping().is_ok()
    }
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_method(table, "Pdo\\Mysql::getWarningCount", "", 0, warning_count);
}

fn warning_count(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, dbh) = pdo::dbh_of(interp, args)?;
    match dbh.connection.as_any().downcast_ref::<MysqlConnection>() {
        Some(connection) => Ok(Value::Int(i64::from(connection.0.client.borrow().warnings))),
        None => Err(interp.error("PDO object is not a MySQL connection")),
    }
}
