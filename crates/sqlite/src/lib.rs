//! The SQLite C library behind a safe interface. This is a C binding: the one
//! place with `unsafe` for it.
//!
//! Functions bound (through `libsqlite3-sys`): `sqlite3_open_v2`, `close`,
//! `exec`, `prepare_v2`, `step`, `reset`, `finalize`, the `bind_*`, `column_*`,
//! `value_*`, `result_*` and `blob_*` families, `changes`,
//! `last_insert_rowid`, `get_autocommit`, `busy_timeout`,
//! `extended_result_codes`, `errcode`, `errmsg`, `libversion`,
//! `create_function_v2`, `create_collation_v2`, `set_authorizer`,
//! `aggregate_context`, `user_data`, `stmt_readonly`, `stmt_busy`,
//! `stmt_isexplain`, `stmt_explain`, `db_config`, `load_extension`, `free`,
//! the `backup_*` family, `sql`, `expanded_sql`, `bind_parameter_count`,
//! `clear_bindings` and `extended_errcode`.
//!
//! Why the lifetimes hold:
//!
//! - The database handle lives in an [`Rc`] that every statement and blob
//!   shares, so it is closed only after all of them are finalized. Nothing
//!   here can leave its thread, as `Rc` and raw pointers are not `Send`.
//! - Text and blobs are bound and returned as copies (`SQLITE_TRANSIENT`), and
//!   column and value pointers are copied before the next call into the library.
//! - What a function or collation needs is a box owned by SQLite, freed by the
//!   destructor registered with it. It points to the shared handle without
//!   counting, and is only used while that handle is running a statement.
//! - Callbacks reach the program through the [`Host`] given to the call that
//!   runs SQL. It is stored as a pointer only for the duration of that call and
//!   the previous one is put back afterwards, so it never outlives the borrow.

use libsqlite3_sys as ffi;
use std::any::Any;
use std::cell::Cell;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::{self, NonNull};
use std::rc::Rc;

pub const OK: i32 = ffi::SQLITE_OK;
pub const ERROR: i32 = ffi::SQLITE_ERROR;
pub const INTERRUPT: i32 = ffi::SQLITE_INTERRUPT;
pub const NOTFOUND: i32 = ffi::SQLITE_NOTFOUND;
pub const TOOBIG: i32 = ffi::SQLITE_TOOBIG;
pub const CONSTRAINT: i32 = ffi::SQLITE_CONSTRAINT;
pub const NOLFS: i32 = ffi::SQLITE_NOLFS;
pub const ATTACH: i32 = ffi::SQLITE_ATTACH;
pub const OPEN_READONLY: i64 = ffi::SQLITE_OPEN_READONLY as i64;
pub const OPEN_READWRITE: i64 = ffi::SQLITE_OPEN_READWRITE as i64;
pub const OPEN_CREATE: i64 = ffi::SQLITE_OPEN_CREATE as i64;
pub const OPEN_URI: i64 = ffi::SQLITE_OPEN_URI as i64;
pub const AUTH_OK: i32 = ffi::SQLITE_OK;
pub const AUTH_DENY: i32 = ffi::SQLITE_DENY;
pub const AUTH_IGNORE: i32 = ffi::SQLITE_IGNORE;

pub const BUSY: i32 = ffi::SQLITE_BUSY;
pub const LOCKED: i32 = ffi::SQLITE_LOCKED;

/// A value as SQLite types it.
#[derive(Clone, Debug)]
pub enum Value {
    Null,
    Int(i64),
    Float(f64),
    Text(Vec<u8>),
    Blob(Vec<u8>),
}

#[derive(Clone, Debug)]
pub struct Error {
    pub code: i32,
    pub message: Vec<u8>,
}

/// A callback that could not give a result; the statement fails.
#[derive(Debug)]
pub struct Failed;

/// What the program does when SQL calls back into it. `id` is the number the
/// function or collation was created with.
pub trait Host {
    fn scalar(&self, id: usize, args: Vec<Value>) -> Result<Value, Failed>;
    /// One row of an aggregate; `context` is the program's between rows.
    fn step(&self, id: usize, context: &mut Option<Box<dyn Any>>, row: i64, args: Vec<Value>);
    fn finish(&self, id: usize, context: Option<Box<dyn Any>>, rows: i64) -> Result<Value, Failed>;
    fn compare(&self, id: usize, a: &[u8], b: &[u8]) -> i32;
    fn authorize(&self, action: i32, details: [Option<&[u8]>; 4]) -> i32;
}

struct Handle {
    db: *mut ffi::sqlite3,
    host: Cell<Option<NonNull<dyn Host>>>,
}

impl Handle {
    /// Runs `action` with `host` answering the callbacks.
    fn with_host<T>(&self, host: &dyn Host, action: impl FnOnce() -> T) -> T {
        struct Restore<'a>(&'a Cell<Option<NonNull<dyn Host>>>, Option<NonNull<dyn Host>>);
        impl Drop for Restore<'_> {
            fn drop(&mut self) {
                self.0.set(self.1);
            }
        }
        // The lifetime is forgotten only while `host` is borrowed here: the
        // guard takes the pointer out again before this function returns.
        let pointer = unsafe {
            std::mem::transmute::<NonNull<dyn Host + '_>, NonNull<dyn Host + 'static>>(NonNull::from(host))
        };
        let _restore = Restore(&self.host, self.host.replace(Some(pointer)));
        action()
    }

    fn host(&self) -> Option<&dyn Host> {
        self.host.get().map(|host| unsafe { &*host.as_ptr() })
    }

    fn error(&self) -> Error {
        unsafe {
            Error { code: ffi::sqlite3_errcode(self.db), message: text(ffi::sqlite3_errmsg(self.db)).unwrap_or_default() }
        }
    }

    fn check(&self, code: c_int) -> Result<(), Error> {
        if code == ffi::SQLITE_OK { Ok(()) } else { Err(self.error()) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            ffi::sqlite3_close(self.db);
        }
    }
}

/// The bytes of a C string, or None for a null pointer.
unsafe fn text(pointer: *const c_char) -> Option<Vec<u8>> {
    if pointer.is_null() { None } else { Some(unsafe { CStr::from_ptr(pointer) }.to_bytes().to_vec()) }
}

unsafe fn bytes(pointer: *const u8, length: c_int) -> Vec<u8> {
    if pointer.is_null() || length <= 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(pointer, length as usize) }.to_vec()
    }
}

/// The text up to the first NUL byte, as C reads it.
fn c_string(text: &[u8]) -> CString {
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    CString::new(&text[..end]).unwrap_or_default()
}

pub fn version_number() -> i64 {
    unsafe { i64::from(ffi::sqlite3_libversion_number()) }
}

pub fn version() -> &'static str {
    unsafe { CStr::from_ptr(ffi::sqlite3_libversion()) }.to_str().unwrap_or("")
}

/// An open database.
pub struct Connection(Rc<Handle>);

impl Connection {
    pub fn open(path: &[u8], flags: i64) -> Result<Connection, Error> {
        let path = c_string(path);
        let mut db = ptr::null_mut();
        let code = unsafe { ffi::sqlite3_open_v2(path.as_ptr(), &mut db, flags as c_int, ptr::null()) };
        let handle = Rc::new(Handle { db, host: Cell::new(None) });
        handle.check(code)?;
        // The handle does not move out of its box while it is open.
        unsafe {
            ffi::sqlite3_set_authorizer(db, Some(authorizer), Rc::as_ptr(&handle) as *mut c_void);
        }
        Ok(Connection(handle))
    }

    pub fn exec(&self, sql: &[u8], host: &dyn Host) -> Result<(), Error> {
        let sql = c_string(sql);
        let code = self.0.with_host(host, || unsafe {
            ffi::sqlite3_exec(self.0.db, sql.as_ptr(), None, ptr::null_mut(), ptr::null_mut())
        });
        self.0.check(code)
    }

    /// Compiles the first statement of `sql`; text without one gives a
    /// statement that fails when it is run.
    pub fn prepare(&self, sql: &[u8], host: &dyn Host) -> Result<Statement, Error> {
        let mut statement = ptr::null_mut();
        let code = self.0.with_host(host, || unsafe {
            ffi::sqlite3_prepare_v2(
                self.0.db,
                sql.as_ptr().cast(),
                c_int::try_from(sql.len()).unwrap_or(c_int::MAX),
                &mut statement,
                ptr::null_mut(),
            )
        });
        self.0.check(code)?;
        Ok(Statement { handle: self.0.clone(), statement })
    }

    pub fn last_error(&self) -> Error {
        self.0.error()
    }

    pub fn extended_error_code(&self) -> i64 {
        unsafe { i64::from(ffi::sqlite3_extended_errcode(self.0.db)) }
    }

    /// Whether a statement or blob of this database is still alive, which
    /// keeps it open.
    pub fn is_shared(&self) -> bool {
        Rc::strong_count(&self.0) > 1
    }

    /// Forbids statements that can damage the database file.
    pub fn defensive(&self) {
        unsafe {
            ffi::sqlite3_db_config(self.0.db, ffi::SQLITE_DBCONFIG_DEFENSIVE, 1, ptr::null_mut::<c_int>());
        }
    }

    /// Copies the database `source_name` of this connection over
    /// `name` of `destination`. The error is the destination's.
    pub fn backup(
        &self,
        destination: &Connection,
        source_name: &[u8],
        name: &[u8],
        host: &dyn Host,
    ) -> Result<(), Error> {
        let (source_name, name) = (c_string(source_name), c_string(name));
        let code = self.0.with_host(host, || unsafe {
            let backup =
                ffi::sqlite3_backup_init(destination.0.db, name.as_ptr(), self.0.db, source_name.as_ptr());
            if backup.is_null() {
                return ffi::sqlite3_errcode(destination.0.db);
            }
            while ffi::sqlite3_backup_step(backup, -1) == ffi::SQLITE_OK {}
            ffi::sqlite3_backup_finish(backup)
        });
        if code == ffi::SQLITE_OK {
            Ok(())
        } else {
            Err(Error { code, message: destination.0.error().message })
        }
    }

    pub fn changes(&self) -> i64 {
        unsafe { i64::from(ffi::sqlite3_changes(self.0.db)) }
    }

    pub fn last_insert_rowid(&self) -> i64 {
        unsafe { ffi::sqlite3_last_insert_rowid(self.0.db) }
    }

    pub fn in_transaction(&self) -> bool {
        unsafe { ffi::sqlite3_get_autocommit(self.0.db) == 0 }
    }

    pub fn busy_timeout(&self, milliseconds: i64) {
        let milliseconds = milliseconds.clamp(i64::from(c_int::MIN), i64::from(c_int::MAX)) as c_int;
        unsafe {
            ffi::sqlite3_busy_timeout(self.0.db, milliseconds);
        }
    }

    pub fn extended_result_codes(&self, on: bool) {
        unsafe {
            ffi::sqlite3_extended_result_codes(self.0.db, c_int::from(on));
        }
    }

    fn callback(&self, id: usize) -> *mut c_void {
        Box::into_raw(Box::new(Callback { handle: Rc::as_ptr(&self.0), id })).cast()
    }

    /// A scalar function, `arguments` of them (-1 for any number).
    pub fn create_function(&self, name: &[u8], arguments: i64, flags: i64, id: usize) -> bool {
        let name = c_string(name);
        unsafe {
            ffi::sqlite3_create_function_v2(
                self.0.db,
                name.as_ptr(),
                arguments as c_int,
                flags as c_int | ffi::SQLITE_UTF8,
                self.callback(id),
                Some(scalar),
                None,
                None,
                Some(destroy),
            ) == ffi::SQLITE_OK
        }
    }

    pub fn create_aggregate(&self, name: &[u8], arguments: i64, id: usize) -> bool {
        let name = c_string(name);
        unsafe {
            ffi::sqlite3_create_function_v2(
                self.0.db,
                name.as_ptr(),
                arguments as c_int,
                ffi::SQLITE_UTF8,
                self.callback(id),
                None,
                Some(step),
                Some(finish),
                Some(destroy),
            ) == ffi::SQLITE_OK
        }
    }

    pub fn create_collation(&self, name: &[u8], id: usize) -> bool {
        let name = c_string(name);
        let data = self.callback(id);
        unsafe {
            let code = ffi::sqlite3_create_collation_v2(
                self.0.db,
                name.as_ptr(),
                ffi::SQLITE_UTF8,
                data,
                Some(compare),
                Some(destroy),
            );
            // Unlike functions, a refused collation keeps its data with us.
            if code != ffi::SQLITE_OK {
                destroy(data);
            }
            code == ffi::SQLITE_OK
        }
    }

    /// Takes away a function of `arguments` arguments (-1 for any number).
    pub fn delete_function(&self, name: &[u8], arguments: i64) {
        let name = c_string(name);
        // SAFETY: the database is open and the name terminated; no function
        // pointers are what removes it.
        unsafe {
            ffi::sqlite3_create_function_v2(
                self.0.db,
                name.as_ptr(),
                arguments as c_int,
                ffi::SQLITE_UTF8,
                ptr::null_mut(),
                None,
                None,
                None,
                None,
            );
        }
    }

    pub fn delete_collation(&self, name: &[u8]) {
        let name = c_string(name);
        // SAFETY: as in `delete_function`.
        unsafe {
            ffi::sqlite3_create_collation_v2(self.0.db, name.as_ptr(), ffi::SQLITE_UTF8, ptr::null_mut(), None, None);
        }
    }

    /// Ends the open transaction, with nothing to answer the callbacks.
    pub fn roll_back_unhosted(&self) {
        // SAFETY: the database is open; without a host the authorizer allows.
        unsafe {
            ffi::sqlite3_exec(self.0.db, c"ROLLBACK".as_ptr(), None, ptr::null_mut(), ptr::null_mut());
        }
    }

    pub fn load_extension(&self, path: &[u8]) -> Result<(), Vec<u8>> {
        let path = c_string(path);
        let mut message: *mut c_char = ptr::null_mut();
        let enable = |on: c_int| unsafe {
            ffi::sqlite3_db_config(
                self.0.db,
                ffi::SQLITE_DBCONFIG_ENABLE_LOAD_EXTENSION,
                on,
                ptr::null_mut::<c_int>(),
            );
        };
        enable(1);
        let code = unsafe { ffi::sqlite3_load_extension(self.0.db, path.as_ptr(), ptr::null(), &mut message) };
        enable(0);
        let result = if code == ffi::SQLITE_OK { Ok(()) } else { Err(unsafe { text(message) }.unwrap_or_default()) };
        unsafe { ffi::sqlite3_free(message.cast()) };
        result
    }

    pub fn open_blob(&self, database: &[u8], table: &[u8], column: &[u8], row: i64, write: bool) -> Result<Blob, Error> {
        let (database, table, column) = (c_string(database), c_string(table), c_string(column));
        let mut blob = ptr::null_mut();
        let code = unsafe {
            ffi::sqlite3_blob_open(
                self.0.db,
                database.as_ptr(),
                table.as_ptr(),
                column.as_ptr(),
                row,
                c_int::from(write),
                &mut blob,
            )
        };
        self.0.check(code)?;
        Ok(Blob { handle: self.0.clone(), blob })
    }
}

/// What one step of a statement gave.
pub enum Step {
    Row,
    Done,
    Error,
}

pub struct Statement {
    handle: Rc<Handle>,
    statement: *mut ffi::sqlite3_stmt,
}

impl Statement {
    pub fn step(&self, host: &dyn Host) -> Step {
        match self.handle.with_host(host, || unsafe { ffi::sqlite3_step(self.statement) }) {
            ffi::SQLITE_ROW => Step::Row,
            ffi::SQLITE_DONE => Step::Done,
            _ => Step::Error,
        }
    }

    /// False if the last step had failed.
    pub fn reset(&self, host: &dyn Host) -> bool {
        self.handle.with_host(host, || unsafe { ffi::sqlite3_reset(self.statement) == ffi::SQLITE_OK })
    }

    /// Whether the text had no statement in it.
    pub fn is_empty(&self) -> bool {
        self.statement.is_null()
    }

    /// What the database says about the last failure.
    pub fn error(&self) -> Error {
        if self.statement.is_null() {
            // As the library answers for no database.
            return Error { code: ffi::SQLITE_NOMEM, message: b"out of memory".to_vec() };
        }
        self.handle.error()
    }

    pub fn parameter_count(&self) -> i64 {
        unsafe { i64::from(ffi::sqlite3_bind_parameter_count(self.statement)) }
    }

    pub fn clear_bindings(&self) -> bool {
        unsafe { ffi::sqlite3_clear_bindings(self.statement) == ffi::SQLITE_OK }
    }

    /// The text the statement was compiled from.
    pub fn sql(&self) -> Vec<u8> {
        unsafe { text(ffi::sqlite3_sql(self.statement)) }.unwrap_or_default()
    }

    /// The text with the bound values written into it.
    pub fn expanded_sql(&self) -> Option<Vec<u8>> {
        unsafe {
            let expanded = ffi::sqlite3_expanded_sql(self.statement);
            let copy = text(expanded);
            ffi::sqlite3_free(expanded.cast());
            copy
        }
    }

    /// The type of a column of the current row: `SQLITE_INTEGER` and so on.
    pub fn column_type(&self, index: usize) -> i64 {
        unsafe { i64::from(ffi::sqlite3_column_type(self.statement, index as c_int)) }
    }

    /// The position, from 1, of a named parameter; 0 for none.
    pub fn parameter_index(&self, name: &[u8]) -> i64 {
        let name = c_string(name);
        unsafe { i64::from(ffi::sqlite3_bind_parameter_index(self.statement, name.as_ptr())) }
    }

    /// Sets the parameter at `position`, from 1. False if there is none.
    pub fn bind(&self, position: i64, value: &Value) -> bool {
        let Ok(position) = c_int::try_from(position) else {
            return false;
        };
        let code = unsafe {
            match value {
                Value::Null => ffi::sqlite3_bind_null(self.statement, position),
                Value::Int(i) => ffi::sqlite3_bind_int64(self.statement, position, *i),
                Value::Float(f) => ffi::sqlite3_bind_double(self.statement, position, *f),
                Value::Text(t) => ffi::sqlite3_bind_text64(
                    self.statement,
                    position,
                    t.as_ptr().cast(),
                    t.len() as u64,
                    ffi::SQLITE_TRANSIENT(),
                    ffi::SQLITE_UTF8 as u8,
                ),
                Value::Blob(b) => ffi::sqlite3_bind_blob64(
                    self.statement,
                    position,
                    b.as_ptr().cast(),
                    b.len() as u64,
                    ffi::SQLITE_TRANSIENT(),
                ),
            }
        };
        code == ffi::SQLITE_OK
    }

    /// The columns of the result.
    pub fn column_count(&self) -> usize {
        unsafe { ffi::sqlite3_column_count(self.statement) as usize }
    }

    /// The columns of the current row, 0 without one.
    pub fn data_count(&self) -> usize {
        unsafe { ffi::sqlite3_data_count(self.statement) as usize }
    }

    /// The value of a column of the current row.
    pub fn column(&self, index: usize) -> Value {
        let index = index as c_int;
        let statement = self.statement;
        unsafe {
            match ffi::sqlite3_column_type(statement, index) {
                ffi::SQLITE_NULL => Value::Null,
                ffi::SQLITE_INTEGER => Value::Int(ffi::sqlite3_column_int64(statement, index)),
                ffi::SQLITE_FLOAT => Value::Float(ffi::sqlite3_column_double(statement, index)),
                ffi::SQLITE_BLOB => {
                    let data = ffi::sqlite3_column_blob(statement, index).cast();
                    Value::Blob(bytes(data, ffi::sqlite3_column_bytes(statement, index)))
                }
                _ => {
                    let data = ffi::sqlite3_column_text(statement, index);
                    Value::Text(bytes(data, ffi::sqlite3_column_bytes(statement, index)))
                }
            }
        }
    }

    pub fn column_name(&self, index: usize) -> Vec<u8> {
        unsafe { text(ffi::sqlite3_column_name(self.statement, index as c_int)) }.unwrap_or_default()
    }

    /// The type the column was declared with.
    pub fn column_declared_type(&self, index: usize) -> Option<Vec<u8>> {
        unsafe { text(ffi::sqlite3_column_decltype(self.statement, index as c_int)) }
    }

    pub fn column_table(&self, index: usize) -> Option<Vec<u8>> {
        unsafe { text(ffi::sqlite3_column_table_name(self.statement, index as c_int)) }
    }

    pub fn is_readonly(&self) -> bool {
        unsafe { ffi::sqlite3_stmt_readonly(self.statement) != 0 }
    }

    pub fn is_busy(&self) -> bool {
        unsafe { ffi::sqlite3_stmt_busy(self.statement) != 0 }
    }

    pub fn explain_mode(&self) -> i64 {
        unsafe { i64::from(ffi::sqlite3_stmt_isexplain(self.statement)) }
    }

    pub fn set_explain_mode(&self, mode: i64, host: &dyn Host) -> bool {
        self.handle.with_host(host, || unsafe {
            ffi::sqlite3_stmt_explain(self.statement, mode as c_int) == ffi::SQLITE_OK
        })
    }
}

impl Drop for Statement {
    fn drop(&mut self) {
        // No host: an aggregate left half done is not finished.
        unsafe {
            ffi::sqlite3_finalize(self.statement);
        }
    }
}

/// One blob value, read and written in place. Its size cannot change.
pub struct Blob {
    handle: Rc<Handle>,
    blob: *mut ffi::sqlite3_blob,
}

impl Blob {
    pub fn len(&self) -> usize {
        unsafe { ffi::sqlite3_blob_bytes(self.blob) as usize }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn read(&self, offset: usize, buffer: &mut [u8]) -> Result<(), Error> {
        if offset + buffer.len() > self.len() {
            return Err(Error { code: ERROR, message: Vec::new() });
        }
        let code = unsafe {
            ffi::sqlite3_blob_read(self.blob, buffer.as_mut_ptr().cast(), buffer.len() as c_int, offset as c_int)
        };
        self.handle.check(code)
    }

    pub fn write(&self, offset: usize, data: &[u8]) -> Result<(), Error> {
        if offset + data.len() > self.len() {
            return Err(Error { code: ERROR, message: Vec::new() });
        }
        let code =
            unsafe { ffi::sqlite3_blob_write(self.blob, data.as_ptr().cast(), data.len() as c_int, offset as c_int) };
        self.handle.check(code)
    }
}

impl Drop for Blob {
    fn drop(&mut self) {
        unsafe {
            ffi::sqlite3_blob_close(self.blob);
        }
    }
}

/// What SQLite keeps for a function or collation.
struct Callback {
    handle: *const Handle,
    id: usize,
}

impl Callback {
    unsafe fn host<'a>(&self) -> Option<&'a dyn Host> {
        unsafe { (*self.handle).host() }
    }
}

unsafe extern "C" fn destroy(data: *mut c_void) {
    unsafe { drop(Box::from_raw(data.cast::<Callback>())) };
}

unsafe fn arguments(count: c_int, values: *mut *mut ffi::sqlite3_value) -> Vec<Value> {
    (0..count as usize)
        .map(|i| unsafe {
            let value = *values.add(i);
            match ffi::sqlite3_value_type(value) {
                ffi::SQLITE_NULL => Value::Null,
                ffi::SQLITE_INTEGER => Value::Int(ffi::sqlite3_value_int64(value)),
                ffi::SQLITE_FLOAT => Value::Float(ffi::sqlite3_value_double(value)),
                _ => {
                    let data = ffi::sqlite3_value_text(value);
                    Value::Text(bytes(data, ffi::sqlite3_value_bytes(value)))
                }
            }
        })
        .collect()
}

unsafe fn give(context: *mut ffi::sqlite3_context, result: Result<Value, Failed>) {
    unsafe {
        match result {
            Ok(Value::Null) => ffi::sqlite3_result_null(context),
            Ok(Value::Int(i)) => ffi::sqlite3_result_int64(context, i),
            Ok(Value::Float(f)) => ffi::sqlite3_result_double(context, f),
            Ok(Value::Text(t)) => ffi::sqlite3_result_text64(
                context,
                t.as_ptr().cast(),
                t.len() as u64,
                ffi::SQLITE_TRANSIENT(),
                ffi::SQLITE_UTF8 as u8,
            ),
            Ok(Value::Blob(b)) => {
                ffi::sqlite3_result_blob64(context, b.as_ptr().cast(), b.len() as u64, ffi::SQLITE_TRANSIENT())
            }
            Err(Failed) => ffi::sqlite3_result_error(context, c"failed to invoke callback".as_ptr(), 0),
        }
    }
}

unsafe extern "C" fn scalar(context: *mut ffi::sqlite3_context, count: c_int, values: *mut *mut ffi::sqlite3_value) {
    unsafe {
        let callback = &*ffi::sqlite3_user_data(context).cast::<Callback>();
        let result = match callback.host() {
            Some(host) => host.scalar(callback.id, arguments(count, values)),
            None => Err(Failed),
        };
        give(context, result);
    }
}

/// The state of one group of rows.
struct Group {
    context: Option<Box<dyn Any>>,
    rows: i64,
}

/// The group's state, kept in a pointer SQLite zeroes before the first row.
unsafe fn group(context: *mut ffi::sqlite3_context) -> Option<*mut *mut Group> {
    let slot = unsafe { ffi::sqlite3_aggregate_context(context, size_of::<*mut Group>() as c_int) };
    NonNull::new(slot.cast::<*mut Group>()).map(NonNull::as_ptr)
}

unsafe extern "C" fn step(context: *mut ffi::sqlite3_context, count: c_int, values: *mut *mut ffi::sqlite3_value) {
    unsafe {
        let callback = &*ffi::sqlite3_user_data(context).cast::<Callback>();
        let (Some(slot), Some(host)) = (group(context), callback.host()) else {
            return;
        };
        if (*slot).is_null() {
            *slot = Box::into_raw(Box::new(Group { context: None, rows: 0 }));
        }
        let state = &mut **slot;
        state.rows += 1;
        host.step(callback.id, &mut state.context, state.rows, arguments(count, values));
    }
}

unsafe extern "C" fn finish(context: *mut ffi::sqlite3_context) {
    unsafe {
        let callback = &*ffi::sqlite3_user_data(context).cast::<Callback>();
        let Some(slot) = group(context) else {
            return;
        };
        let state = if (*slot).is_null() {
            Group { context: None, rows: 0 }
        } else {
            *Box::from_raw(std::mem::replace(&mut *slot, ptr::null_mut()))
        };
        let result = match callback.host() {
            Some(host) => host.finish(callback.id, state.context, state.rows),
            None => Err(Failed),
        };
        give(context, result);
    }
}

unsafe extern "C" fn compare(
    data: *mut c_void,
    a_length: c_int,
    a: *const c_void,
    b_length: c_int,
    b: *const c_void,
) -> c_int {
    unsafe {
        let callback = &*data.cast::<Callback>();
        let (a, b) = (bytes(a.cast(), a_length), bytes(b.cast(), b_length));
        callback.host().map_or(0, |host| host.compare(callback.id, &a, &b))
    }
}

unsafe extern "C" fn authorizer(
    data: *mut c_void,
    action: c_int,
    a: *const c_char,
    b: *const c_char,
    c: *const c_char,
    d: *const c_char,
) -> c_int {
    unsafe {
        let Some(host) = (*data.cast::<Handle>()).host() else {
            return ffi::SQLITE_OK;
        };
        let details = [text(a), text(b), text(c), text(d)];
        host.authorize(action, [0, 1, 2, 3].map(|i| details[i].as_deref()))
    }
}
