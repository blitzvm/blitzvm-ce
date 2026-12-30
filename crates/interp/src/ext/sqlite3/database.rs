//! The `SQLite3` class.
//!
//! Follows `ext/sqlite3/sqlite3.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::host;
use super::statement::{self, Stmt};
use crate::builtin::{Args, Handler};
use crate::call::callable::Target;
use crate::control::{Result, Unwind};
use crate::ext::pdo_sqlite::BlobStream;
use crate::ext::standard::file::{basedir, device_stream};
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Object, Value};
use blitz_sqlite as sqlite;
use std::cell::{Cell, RefCell};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::rc::{Rc, Weak};

pub(super) const METHODS: &[(&str, Handler)] = &[
    ("__construct", open),
    ("open", open),
    ("close", close),
    ("version", version),
    ("lastInsertRowID", last_insert_row_id),
    ("lastErrorCode", last_error_code),
    ("lastExtendedErrorCode", last_extended_error_code),
    ("lastErrorMsg", last_error_message),
    ("changes", changes),
    ("busyTimeout", busy_timeout),
    ("loadExtension", load_extension),
    ("backup", backup),
    ("escapeString", escape_string),
    ("prepare", statement::prepare),
    ("exec", exec),
    ("query", statement::query),
    ("querySingle", statement::query_single),
    ("createFunction", create_function),
    ("createAggregate", create_aggregate),
    ("createCollation", create_collation),
    ("openBlob", open_blob),
    ("enableExceptions", enable_exceptions),
    ("enableExtendedResultCodes", enable_extended_result_codes),
    ("setAuthorizer", set_authorizer),
];

/// What a `SQLite3` object holds.
#[derive(Default)]
pub(super) struct Database {
    state: RefCell<State>,
    /// Errors are thrown rather than warned about.
    exceptions: Cell<bool>,
}

#[derive(Default)]
enum State {
    #[default]
    Unopened,
    Open(Rc<Open>),
    Closed,
}

/// A PHP function SQL can call.
#[derive(Clone)]
pub(super) enum Callback {
    Scalar(Target),
    Aggregate { step: Target, finish: Target },
    Collation(Target),
}

/// An open database.
pub(super) struct Open {
    pub sqlite: sqlite::Connection,
    /// By the number SQLite was given for each.
    pub callbacks: RefCell<Vec<Callback>>,
    pub authorizer: RefCell<Option<Target>>,
    /// How many callbacks are running.
    pub running: Cell<u32>,
    /// The statements, which closing the database finalizes.
    statements: RefCell<Vec<Weak<Stmt>>>,
}

impl Open {
    pub fn track(&self, statement: &Rc<Stmt>) {
        let mut statements = self.statements.borrow_mut();
        statements.retain(|s| s.strong_count() > 0);
        statements.push(Rc::downgrade(statement));
    }
}

impl Database {
    pub fn of(object: &Object) -> Rc<Database> {
        if let Some(database) = object.internal::<Database>() {
            return database;
        }
        let database = Rc::new(Database::default());
        object.set_internal(database.clone());
        database
    }

    /// The open database, or PHP's error for there being none.
    pub fn open(&self, interp: &Interp) -> Result<Rc<Open>> {
        match &*self.state.borrow() {
            State::Open(open) => Ok(open.clone()),
            _ => Err(uninitialised(interp, "SQLite3")),
        }
    }

    pub fn throws(&self) -> bool {
        self.exceptions.get()
    }

    /// Reports a failure the way the object was told to, under the name of
    /// the function running.
    pub fn report(&self, interp: &Interp, function: &str, code: i32, message: &[u8]) -> Result<()> {
        if self.exceptions.get() {
            return Err(exception(interp, code, message));
        }
        let mut text = format!("{function}(): ").into_bytes();
        text.extend_from_slice(message);
        interp.warning(text)
    }
}

fn exception(interp: &Interp, code: i32, message: &[u8]) -> Unwind {
    let unwind = interp.throw_new("SQLite3Exception", message);
    if let Unwind::Throw(exception) = &unwind {
        interp.set_throwable_property(exception, "code", Value::Int(i64::from(code)));
    }
    unwind
}

pub(super) fn uninitialised(interp: &Interp, class: &str) -> Unwind {
    interp.error(format!("The {class} object has not been correctly initialised or is already closed"))
}

pub(super) fn this(interp: &Interp, args: &Args) -> Result<(Object, Rc<Database>)> {
    let Some(object) = args.this.clone() else {
        return Err(uninitialised(interp, "SQLite3"));
    };
    let database = Database::of(&object);
    Ok((object, database))
}

/// The `SQLite3` object a method was called on, opened.
fn opened(interp: &Interp, args: &Args) -> Result<(Rc<Database>, Rc<Open>)> {
    let (_, database) = this(interp, args)?;
    let open = database.open(interp)?;
    Ok((database, open))
}

/// A path argument, which cannot hold a NUL byte.
fn path_argument(interp: &Interp, args: &Args, index: usize) -> Result<Vec<u8>> {
    let path = args.str(index);
    if path.contains(&0) {
        let name = args.function.params.get(index).map_or("", |p| p.name.as_str());
        return Err(interp.value_error(format!(
            "{}(): Argument #{} (${name}) must not contain any null bytes",
            args.function.name,
            index + 1
        )));
    }
    Ok(path.to_vec())
}

fn absolute(path: &[u8]) -> Vec<u8> {
    let path = std::path::Path::new(std::ffi::OsStr::from_bytes(path));
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).into_os_string().into_vec()
}

fn open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, database) = this(interp, args)?;
    let name = path_argument(interp, args, 0)?;
    if matches!(*database.state.borrow(), State::Open(_)) {
        return Err(interp.throw_new("Exception", "Already initialised DB Object"));
    }
    let path = if name.is_empty() || name == b":memory:" {
        name
    } else {
        let path = absolute(&name);
        // SQLite is given the name that was judged.
        let Some(full) = basedir::checked(interp, &args.function.name, &path)? else {
            let message = format!("open_basedir prohibits opening {}", String::from_utf8_lossy(&path));
            return Err(interp.throw_new("Exception", message));
        };
        full
    };
    let flags = args.int_or(1, sqlite::OPEN_READWRITE | sqlite::OPEN_CREATE);
    let connection = match sqlite::Connection::open(&path, flags) {
        Ok(connection) => connection,
        Err(error) => {
            let message = [b"Unable to open database: ", error.message.as_slice()].concat();
            return Err(interp.throw_new("Exception", message));
        }
    };
    if interp.ini.get_int("sqlite3.defensive") != 0 {
        connection.defensive();
    }
    let old = database.state.replace(State::Open(Rc::new(Open {
        sqlite: connection,
        callbacks: RefCell::default(),
        authorizer: RefCell::new(None),
        running: Cell::new(0),
        statements: RefCell::default(),
    })));
    drop(old);
    Ok(Value::Null)
}

fn close(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, database) = this(interp, args)?;
    let open = match &*database.state.borrow() {
        State::Open(open) => open.clone(),
        _ => return Ok(Value::Bool(true)),
    };
    if open.running.get() > 0 {
        return Err(interp.error("Cannot close SQLite3 database while inside a callback"));
    }
    for statement in open.statements.take() {
        if let Some(statement) = statement.upgrade() {
            statement.finalize();
        }
    }
    if open.sqlite.is_shared() {
        let message = b"Unable to close database: unable to close due to unfinalized statements or unfinished backups";
        database.report(interp, &args.function.name, sqlite::BUSY, message)?;
        return Ok(Value::Bool(false));
    }
    let old = database.state.replace(State::Closed);
    drop(old);
    Ok(Value::Bool(true))
}

fn version(_: &Interp, _: &mut Args) -> Result<Value> {
    let mut array = Array::new();
    array.set(Key::from("versionString"), Value::from(sqlite::version()));
    array.set(Key::from("versionNumber"), Value::Int(sqlite::version_number()));
    Ok(Value::Array(Rc::new(array)))
}

fn exec(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (database, open) = opened(interp, args)?;
    let sql = args.str(0);
    let function = &args.function.name;
    let (result, thrown) = host::run(interp, &database, &open, function, |host| open.sqlite.exec(&sql, host));
    let failed = result.is_err();
    host::complete(interp, &database, function, result, thrown)?;
    Ok(Value::Bool(!failed))
}

fn last_insert_row_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(opened(interp, args)?.1.sqlite.last_insert_rowid()))
}

fn changes(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(opened(interp, args)?.1.sqlite.changes()))
}

/// `None` after `close`; an object never opened is an error.
fn still_open(interp: &Interp, args: &Args) -> Result<Option<Rc<Open>>> {
    let (_, database) = this(interp, args)?;
    match &*database.state.borrow() {
        State::Open(open) => Ok(Some(open.clone())),
        State::Closed => Ok(None),
        State::Unopened => Err(uninitialised(interp, "SQLite3")),
    }
}

fn last_error_code(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(still_open(interp, args)?.map_or(0, |open| i64::from(open.sqlite.last_error().code))))
}

fn last_extended_error_code(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(still_open(interp, args)?.map_or(0, |open| open.sqlite.extended_error_code())))
}

fn last_error_message(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(still_open(interp, args)?.map_or_else(Vec::new, |open| open.sqlite.last_error().message)))
}

fn enable_extended_result_codes(interp: &Interp, args: &mut Args) -> Result<Value> {
    let enable = args.non_null(0).is_none() || args.bool(0);
    let open = still_open(interp, args)?;
    Ok(Value::Bool(open.map(|open| open.sqlite.extended_result_codes(enable)).is_some()))
}

fn busy_timeout(interp: &Interp, args: &mut Args) -> Result<Value> {
    opened(interp, args)?.1.sqlite.busy_timeout(args.int(0));
    Ok(Value::Bool(true))
}

fn load_extension(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (database, open) = opened(interp, args)?;
    let name = args.str(0);
    let fail = |message: Vec<u8>| -> Result<Value> {
        database.report(interp, &args.function.name, 0, &message)?;
        Ok(Value::Bool(false))
    };
    let mut directory = interp.ini.get("sqlite3.extension_dir").unwrap_or_default().to_vec();
    if directory.is_empty() {
        return fail(b"SQLite Extensions are disabled".to_vec());
    }
    if name.is_empty() {
        return Err(interp.value_error("SQLite3::loadExtension(): Argument #1 ($name) must not be empty"));
    }
    if !directory.ends_with(b"/") {
        directory.push(b'/');
    }
    let path = [directory.as_slice(), &name].concat();
    let Some(full) = crate::include::real_path(&path) else {
        return fail([b"Unable to load extension at '", path.as_slice(), b"'"].concat());
    };
    if !full.starts_with(&directory) {
        return fail(b"Unable to open extensions outside the defined directory".to_vec());
    }
    match open.sqlite.load_extension(&full) {
        Ok(()) => Ok(Value::Bool(true)),
        Err(message) => fail(message),
    }
}

fn backup(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (database, source) = opened(interp, args)?;
    let Some(destination) = args.object(0) else {
        return Err(uninitialised(interp, "SQLite3"));
    };
    let destination = Database::of(&destination).open(interp)?;
    let name = |index: usize| match args.non_null(index) {
        Some(_) => path_argument(interp, args, index),
        None => Ok(b"main".to_vec()),
    };
    let (from, to) = (name(1)?, name(2)?);
    let function = &args.function.name;
    let (result, thrown) = host::run(interp, &database, &source, function, |host| {
        source.sqlite.backup(&destination.sqlite, &from, &to, host)
    });
    if let Some(unwind) = thrown {
        return Err(unwind);
    }
    let Err(error) = result else {
        return Ok(Value::Bool(true));
    };
    let message = match error.code {
        sqlite::BUSY => b"Backup failed: source database is busy".to_vec(),
        sqlite::LOCKED => b"Backup failed: source database is locked".to_vec(),
        _ => [b"Backup failed: ", error.message.as_slice()].concat(),
    };
    database.report(interp, function, error.code, &message)?;
    Ok(Value::Bool(false))
}

fn escape_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = path_argument(interp, args, 0)?;
    let mut escaped = Vec::with_capacity(text.len());
    for byte in text {
        if byte == b'\'' {
            escaped.push(byte);
        }
        escaped.push(byte);
    }
    Ok(Value::str(escaped))
}

/// Gives SQLite the number of a new callback and keeps it if accepted.
fn add_callback(open: &Open, callback: Callback, register: impl FnOnce(usize) -> bool) -> Value {
    let id = open.callbacks.borrow().len();
    open.callbacks.borrow_mut().push(callback);
    Value::Bool(register(id))
}

fn create_function(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = interp.require_callable(&args.get(1))?;
    let open = opened(interp, args)?.1;
    let (name, arguments, flags) = (args.str(0), args.int_or(2, -1), args.int(3));
    if name.is_empty() {
        return Ok(Value::Bool(false));
    }
    Ok(add_callback(&open, Callback::Scalar(target), |id| open.sqlite.create_function(&name, arguments, flags, id)))
}

fn create_aggregate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let step = interp.require_callable(&args.get(1))?;
    let finish = interp.require_callable(&args.get(2))?;
    let open = opened(interp, args)?.1;
    let (name, arguments) = (args.str(0), args.int_or(3, -1));
    if name.is_empty() {
        return Ok(Value::Bool(false));
    }
    Ok(add_callback(&open, Callback::Aggregate { step, finish }, |id| {
        open.sqlite.create_aggregate(&name, arguments, id)
    }))
}

fn create_collation(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = interp.require_callable(&args.get(1))?;
    let open = opened(interp, args)?.1;
    let name = args.str(0);
    if name.is_empty() {
        return Ok(Value::Bool(false));
    }
    Ok(add_callback(&open, Callback::Collation(target), |id| open.sqlite.create_collation(&name, id)))
}

fn set_authorizer(interp: &Interp, args: &mut Args) -> Result<Value> {
    let target = match args.non_null(0) {
        Some(callable) => Some(interp.require_callable(&callable)?),
        None => None,
    };
    let open = opened(interp, args)?.1;
    let old = open.authorizer.replace(target);
    drop(old);
    Ok(Value::Bool(true))
}

fn open_blob(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (database, open) = opened(interp, args)?;
    let schema = match args.non_null(3) {
        Some(_) => path_argument(interp, args, 3)?,
        None => b"main".to_vec(),
    };
    let flags = args.int_or(4, sqlite::OPEN_READONLY);
    let write = flags & sqlite::OPEN_READWRITE != 0;
    match open.sqlite.open_blob(&schema, &args.str(0), &args.str(1), args.int(2), write) {
        Ok(blob) => {
            let stream = BlobStream { blob, writable: flags & sqlite::OPEN_READONLY == 0 };
            Ok(device_stream(interp, Box::new(stream), if write { "r+b" } else { "rb" }))
        }
        Err(error) => {
            let message = [b"Unable to open blob: ", error.message.as_slice()].concat();
            database.report(interp, &args.function.name, error.code, &message)?;
            Ok(Value::Bool(false))
        }
    }
}

fn enable_exceptions(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, database) = this(interp, args)?;
    let enable = args.bool(0);
    let before = database.exceptions.get();
    if !enable {
        interp.deprecated("SQLite3::enableExceptions(): Use of warnings for SQLite3 is deprecated")?;
    }
    database.exceptions.set(enable);
    Ok(Value::Bool(before))
}
