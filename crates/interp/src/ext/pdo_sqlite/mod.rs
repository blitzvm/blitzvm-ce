//! The SQLite driver of PDO and the methods of `Pdo\Sqlite`.
//
// A close port of `ext/pdo_sqlite/sqlite_driver.c` and `pdo_sqlite.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Wez Furlong, Scott MacVicar, Sara Golemon.

mod host;
mod statement;

use crate::builtin::{Args, Builtin};
use crate::call::callable::Target;
use crate::control::{Result, Unwind};
use crate::ext::pdo::{self, add_method, Connection, Dbh, Fail, Op, Statement, ERRMODE_EXCEPTION, ERRMODE_WARNING};
use crate::ext::standard::file::{basedir, device_stream, Device};
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use blitz_sqlite as sqlite;
use indexmap::IndexMap;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const PRELUDE: &str = include_str!("pdo_sqlite.php");

const ATTR_OPEN_FLAGS: i64 = 1000;
pub const ATTR_READONLY_STATEMENT: i64 = 1001;
const ATTR_EXTENDED_RESULT_CODES: i64 = 1002;
pub const ATTR_BUSY_STATEMENT: i64 = 1003;
pub const ATTR_EXPLAIN_STATEMENT: i64 = 1004;
const ATTR_TRANSACTION_MODE: i64 = 1005;
/// The seconds to wait for a locked database unless told otherwise.
const TIMEOUT: i64 = 60;

/// A PHP function SQL can call.
#[derive(Clone)]
enum Callback {
    Scalar(Target),
    Aggregate { step: Target, finish: Target },
    Collation(Target),
}

/// An open database, shared by the connection and its statements.
pub struct Database {
    sqlite: sqlite::Connection,
    /// By the number SQLite was given for each.
    callbacks: RefCell<Vec<Callback>>,
    /// The names SQLite took, with the number of arguments of a function.
    registered: RefCell<Vec<(Vec<u8>, Option<i64>)>>,
    authorizer: RefCell<Option<Target>>,
    /// The code and message of the last error.
    last_error: RefCell<(i32, Vec<u8>)>,
    transaction_mode: Cell<i64>,
}

fn sqlstate(code: i32) -> &'static str {
    // Extended result codes carry the plain one in the low byte, but PHP
    // compares the whole number.
    match code {
        sqlite::NOTFOUND => "42S02",
        sqlite::INTERRUPT => "01002",
        sqlite::NOLFS => "HYC00",
        sqlite::TOOBIG => "22001",
        sqlite::CONSTRAINT => "23000",
        _ => "HY000",
    }
}

impl Database {
    /// Keeps what SQLite says about the last operation.
    pub fn error(&self) -> Fail {
        let error = self.sqlite.last_error();
        if error.code == sqlite::OK {
            self.last_error.borrow_mut().0 = sqlite::OK;
            return Fail::Driver("00000".into());
        }
        let state = sqlstate(error.code);
        *self.last_error.borrow_mut() = (error.code, error.message);
        Fail::Driver(state.into())
    }
}

pub fn connect(interp: &Interp, path: &[u8], options: Option<&Array>) -> Result<Box<dyn Connection>> {
    let option = |attribute: i64| options.and_then(|o| o.get(&Key::Int(attribute)));
    // `make_filename_safe`: under `open_basedir` a URI may name anything.
    let uri = path.to_ascii_lowercase().starts_with(b"file:");
    let written = path;
    let path = if path.is_empty() || path == b":memory:" || uri {
        path.to_vec()
    } else {
        absolute(path)
    };
    // SQLite is given the name that was judged.
    let judged = match () {
        () if path.is_empty() || path == b":memory:" => Ok(path),
        () if uri => (!basedir::restricted(interp)).then_some(path).ok_or(None),
        () => basedir::judged(interp, &host::active_function(interp), &path).map_err(Some),
    };
    let path = match judged {
        Ok(path) => path,
        Err(warning) => {
            let message = format!("open_basedir prohibits opening {}", String::from_utf8_lossy(written));
            let refusal = interp.throw_new("PDOException", message);
            // The constructor turns warnings into exceptions (`EH_THROW`),
            // so `php_check_open_basedir`'s is the first of the chain.
            if let (Some(warning), Unwind::Throw(refusal)) = (warning, &refusal)
                && let Unwind::Throw(cause) = interp.throw_new("PDOException", warning)
            {
                interp.chain_previous(refusal, cause);
            }
            return Err(refusal);
        }
    };
    let flags = option(ATTR_OPEN_FLAGS)
        .map_or(sqlite::OPEN_READWRITE | sqlite::OPEN_CREATE, |v| blitz_runtime::convert::to_int(&v));
    let database = match sqlite::Connection::open(&path, flags | sqlite::OPEN_URI) {
        Ok(database) => database,
        Err(error) => {
            let state = sqlstate(error.code);
            return Err(pdo::connect_error(interp, state, i64::from(error.code), &error.message));
        }
    };
    let timeout = option(pdo::ATTR_TIMEOUT).map_or(TIMEOUT, |v| blitz_runtime::convert::to_int(&v));
    database.busy_timeout(timeout.saturating_mul(1000));
    Ok(Box::new(SqliteConnection(Rc::new(Database {
        sqlite: database,
        callbacks: RefCell::default(),
        registered: RefCell::default(),
        authorizer: RefCell::new(None),
        last_error: RefCell::new((sqlite::OK, Vec::new())),
        transaction_mode: Cell::new(0),
    }))))
}

/// A path from the working directory, as PHP expands it.
fn absolute(path: &[u8]) -> Vec<u8> {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};
    let path = std::path::Path::new(std::ffi::OsStr::from_bytes(path));
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).into_os_string().into_vec()
}

struct SqliteConnection(Rc<Database>);

impl SqliteConnection {
    fn run_sql(&self, interp: &Interp, sql: &[u8]) -> Op<()> {
        match host::run(interp, &self.0, |host| self.0.sqlite.exec(sql, host))? {
            Ok(()) => Ok(()),
            Err(_) => Err(self.0.error()),
        }
    }
}

impl Connection for SqliteConnection {
    fn prepare(&self, interp: &Interp, sql: &[u8], options: Option<&Array>) -> Op<Box<dyn Statement>> {
        // Only forward cursors exist; PHP refuses others without a message.
        if options.and_then(|o| o.get(&Key::Int(pdo::ATTR_CURSOR))).is_some_and(|v| blitz_runtime::convert::to_int(&v) != 0)
        {
            return Err(Fail::Quiet);
        }
        match host::run(interp, &self.0, |host| self.0.sqlite.prepare(sql, host))? {
            Ok(prepared) => Ok(Box::new(statement::SqliteStatement::new(self.0.clone(), prepared))),
            Err(_) => Err(self.0.error()),
        }
    }

    fn exec(&self, interp: &Interp, sql: &[u8]) -> Op<i64> {
        self.run_sql(interp, sql)?;
        Ok(self.0.sqlite.changes())
    }

    fn quote(&self, interp: &Interp, text: &[u8], _kind: i64, error_mode: i64) -> Op<Vec<u8>> {
        if text.contains(&0) {
            let message = "SQLite PDO::quote does not support null bytes";
            if error_mode == ERRMODE_EXCEPTION {
                return Err(Fail::Raised(pdo::throw(interp, message)));
            }
            if error_mode == ERRMODE_WARNING {
                interp.warning(format!("PDO::quote(): {message}"))?;
            }
            return Err(Fail::Quiet);
        }
        let mut quoted = vec![b'\''];
        for &byte in text {
            if byte == b'\'' {
                quoted.push(byte);
            }
            quoted.push(byte);
        }
        quoted.push(b'\'');
        Ok(quoted)
    }

    fn begin(&self, interp: &Interp) -> Op<()> {
        let sql: &[u8] = match self.0.transaction_mode.get() {
            0 => b"BEGIN DEFERRED TRANSACTION",
            1 => b"BEGIN IMMEDIATE TRANSACTION",
            _ => b"BEGIN EXCLUSIVE TRANSACTION",
        };
        self.run_sql(interp, sql)
    }

    fn commit(&self, interp: &Interp) -> Op<()> {
        self.run_sql(interp, b"COMMIT")
    }

    fn roll_back(&self, interp: &Interp) -> Op<()> {
        self.run_sql(interp, b"ROLLBACK")
    }

    fn in_transaction(&self) -> bool {
        self.0.sqlite.in_transaction()
    }

    // `pdo_sqlite_request_shutdown`: the functions, collations and authorizer
    // of the script do not stay on the connection.
    fn release(&self) {
        let database = &self.0;
        if database.sqlite.in_transaction() {
            database.sqlite.roll_back_unhosted();
        }
        for (name, arguments) in database.registered.take() {
            match arguments {
                Some(arguments) => database.sqlite.delete_function(&name, arguments),
                None => database.sqlite.delete_collation(&name),
            }
        }
        let authorizer = database.authorizer.take();
        let callbacks = database.callbacks.take();
        drop((authorizer, callbacks));
    }

    fn set_attribute(&self, interp: &Interp, attribute: i64, value: &Value) -> Op<bool> {
        match attribute {
            pdo::ATTR_TIMEOUT => {
                let seconds = pdo::long_attribute(interp, value)?;
                self.0.sqlite.busy_timeout(seconds.saturating_mul(1000));
            }
            ATTR_EXTENDED_RESULT_CODES => {
                let on = pdo::long_attribute(interp, value)?;
                self.0.sqlite.extended_result_codes(on != 0);
            }
            ATTR_TRANSACTION_MODE => {
                let mode = pdo::long_attribute(interp, value)?;
                if !(0..=2).contains(&mode) {
                    return Ok(false);
                }
                self.0.transaction_mode.set(mode);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn attribute(&self, _interp: &Interp, attribute: i64) -> Op<Option<Value>> {
        Ok(match attribute {
            pdo::ATTR_CLIENT_VERSION | pdo::ATTR_SERVER_VERSION => Some(Value::from(sqlite::version())),
            ATTR_TRANSACTION_MODE => Some(Value::Int(self.0.transaction_mode.get())),
            _ => None,
        })
    }

    fn last_insert_id(&self, _interp: &Interp, _name: Option<&[u8]>) -> Op<Vec<u8>> {
        Ok(self.0.sqlite.last_insert_rowid().to_string().into_bytes())
    }

    fn error_info(&self) -> Option<(i64, Vec<u8>)> {
        let (code, message) = &*self.0.last_error.borrow();
        (*code != sqlite::OK).then(|| (i64::from(*code), message.clone()))
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    const SCALAR: &str = "function_name:string:;callback:callable:;num_args:int:o;flags:int:o";
    const AGGREGATE: &str = "name:string:;step:callable:;finalize:callable:;numArgs:int:o";
    const COLLATION: &str = "name:string:;callback:callable:";
    add_method(table, "Pdo\\Sqlite::createFunction", SCALAR, 2, create_function);
    add_method(table, "Pdo\\Sqlite::createAggregate", AGGREGATE, 3, create_aggregate);
    add_method(table, "Pdo\\Sqlite::createCollation", COLLATION, 2, create_collation);
    add_method(table, "PDO::sqliteCreateFunction", SCALAR, 2, create_function);
    add_method(table, "PDO::sqliteCreateAggregate", AGGREGATE, 3, create_aggregate);
    add_method(table, "PDO::sqliteCreateCollation", COLLATION, 2, create_collation);
    add_method(table, "Pdo\\Sqlite::loadExtension", "name:string:", 1, load_extension);
    let blob = "table:string:;column:string:;rowid:int:;dbname:?string:o;flags:int:o";
    add_method(table, "Pdo\\Sqlite::openBlob", blob, 3, open_blob);
    add_method(table, "Pdo\\Sqlite::setAuthorizer", "callback:?callable:", 1, set_authorizer);
}

fn database(interp: &Interp, args: &Args) -> Result<Rc<Database>> {
    let (_, dbh) = pdo::dbh_of(interp, args)?;
    database_of(interp, &dbh)
}

fn database_of(interp: &Interp, dbh: &Dbh) -> Result<Rc<Database>> {
    match dbh.connection.as_any().downcast_ref::<SqliteConnection>() {
        Some(connection) => Ok(connection.0.clone()),
        None => Err(interp.error("PDO object is not an SQLite connection")),
    }
}

/// Gives SQLite the number of a new callback and keeps it if accepted.
fn add_callback(
    database: &Database,
    callback: Callback,
    name: &[u8],
    arguments: Option<i64>,
    register: impl FnOnce(usize) -> bool,
) -> Value {
    let id = database.callbacks.borrow().len();
    database.callbacks.borrow_mut().push(callback);
    let registered = register(id);
    if registered {
        database.registered.borrow_mut().push((name.to_vec(), arguments));
    }
    Value::Bool(registered)
}

pub fn create_function(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = interp.require_callable(&args.get(1))?;
    let database = database(interp, args)?;
    let (name, arguments, flags) = (args.str(0), args.int_or(2, -1), args.int(3));
    Ok(add_callback(&database, Callback::Scalar(target), &name, Some(arguments), |id| {
        database.sqlite.create_function(&name, arguments, flags, id)
    }))
}

pub fn create_aggregate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let step = interp.require_callable(&args.get(1))?;
    let finish = interp.require_callable(&args.get(2))?;
    let database = database(interp, args)?;
    let (name, arguments) = (args.str(0), args.int_or(3, -1));
    Ok(add_callback(&database, Callback::Aggregate { step, finish }, &name, Some(arguments), |id| {
        database.sqlite.create_aggregate(&name, arguments, id)
    }))
}

pub fn create_collation(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = interp.require_callable(&args.get(1))?;
    let database = database(interp, args)?;
    let name = args.str(0);
    Ok(add_callback(&database, Callback::Collation(target), &name, None, |id| database.sqlite.create_collation(&name, id)))
}

fn set_authorizer(interp: &Interp, args: &mut Args) -> Result<Value> {
    let database = database(interp, args)?;
    let target = match args.non_null(0) {
        Some(callable) => Some(interp.require_callable(&callable)?),
        None => None,
    };
    let old = database.authorizer.replace(target);
    drop(old);
    Ok(Value::Null)
}

fn load_extension(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    if name.is_empty() {
        let message = "Pdo\\Sqlite::loadExtension(): Argument #1 ($name) must not be empty";
        return Err(interp.value_error(message));
    }
    let database = database(interp, args)?;
    let shown = String::from_utf8_lossy(&name).into_owned();
    let Some(path) = crate::include::real_path(&name) else {
        return Err(pdo::throw(interp, format!("Unable to load extension \"{shown}\"")));
    };
    match database.sqlite.load_extension(&path) {
        Ok(()) => Ok(Value::Null),
        Err(message) => {
            let message = String::from_utf8_lossy(&message);
            Err(pdo::throw(interp, format!("Unable to load extension \"{message}\"")))
        }
    }
}

/// A blob as a stream: it can be read and written but not grow.
pub struct BlobStream {
    pub blob: sqlite::Blob,
    pub writable: bool,
}

impl Device for BlobStream {
    fn read(&mut self, position: u64, buffer: &mut [u8]) -> std::result::Result<usize, String> {
        let start = (position as usize).min(self.blob.len());
        let count = buffer.len().min(self.blob.len() - start);
        self.blob.read(start, &mut buffer[..count]).map_err(|_| String::new())?;
        Ok(count)
    }

    fn write(&mut self, position: u64, data: &[u8]) -> std::result::Result<usize, String> {
        if !self.writable {
            return Err("Can't write to blob stream: is open as read only".into());
        }
        if position as usize + data.len() > self.blob.len() {
            return Err("It is not possible to increase the size of a BLOB".into());
        }
        self.blob.write(position as usize, data).map_err(|_| String::new())?;
        Ok(data.len())
    }

    fn size(&self) -> u64 {
        self.blob.len() as u64
    }
}

fn open_blob(interp: &Interp, args: &mut Args) -> Result<Value> {
    let database = database(interp, args)?;
    let dbname = args.non_null(3).map_or_else(|| Rc::new(b"main".to_vec()), |_| args.str(3));
    let writable = args.int_or(4, sqlite::OPEN_READONLY) & sqlite::OPEN_READWRITE != 0;
    match database.sqlite.open_blob(&dbname, &args.str(0), &args.str(1), args.int(2), writable) {
        Ok(blob) => {
            let mode = if writable { "r+b" } else { "rb" };
            Ok(device_stream(interp, Box::new(BlobStream { blob, writable }), mode))
        }
        Err(error) => {
            let mut message = b"Unable to open blob: ".to_vec();
            message.extend_from_slice(&error.message);
            interp.warning(message)?;
            Ok(Value::Bool(false))
        }
    }
}
