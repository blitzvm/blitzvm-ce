//! The dba extension: key/value database files, through the handlers that
//! need no library.
//!
//! Behaviour follows php-src ext/dba/dba.c (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

mod cdb;
mod flatfile;
mod inifile;

use crate::builtin::{Args, Table, parse_type};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::ext::standard::file::{Backend, basedir, check_path, local, lock_file, open_with_context};
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Object, Value};
use std::cell::{Cell, RefCell};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::unix::ffi::OsStringExt;
use std::path::Path;
use std::rc::{Rc, Weak};

pub const EXTENSION: Extension = Extension {
    name: "dba",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("dba.php"),
    constants: "",
    ini: &[("dba.default_handler", "flatfile")],
    owns: |name| name.starts_with("dba_"),
    start: |_| Ok(()),
    alter,
};

/// An open database of one handler. Writing is refused before it gets here
/// when the database was opened for reading.
trait Store {
    fn fetch(&mut self, key: &[u8], skip: i64) -> Option<Vec<u8>>;
    /// `insert` keeps what is there; otherwise the key is replaced.
    fn update(&mut self, key: &[u8], value: &[u8], insert: bool) -> bool;
    fn exists(&mut self, key: &[u8]) -> bool {
        self.fetch(key, 0).is_some()
    }
    fn delete(&mut self, key: &[u8]) -> bool;
    fn first_key(&mut self) -> Option<Vec<u8>>;
    fn next_key(&mut self) -> Option<Vec<u8>>;
}

struct Handler {
    name: &'static str,
    /// As `dba_handlers(true)` says.
    version: &'static str,
    open: fn(File, Mode) -> std::result::Result<Box<dyn Store>, &'static str>,
}

const HANDLERS: &[Handler] = &[
    Handler { name: "cdb", version: "0.75, $Id: e258e8fe2d5af916f5c0f41eec4b9f81a41152f7 $", open: open_cdb },
    Handler { name: "cdb_make", version: "0.75, $Id: b216b904e9bdc3c07d038e35ad19aab60dd718e3 $", open: open_cdb },
    Handler {
        name: "inifile",
        version: "1.0, $Id: fa2b05a715e258a75bdd19b3f1432af29c2f0746 $",
        open: |file, _| Ok(Box::new(inifile::Inifile::new(file))),
    },
    Handler {
        name: "flatfile",
        version: "1.0, $Id: a5a9bf70c23b0856070b45d66038391789fabb7f $",
        open: |file, _| Ok(Box::new(flatfile::Flatfile::new(file))),
    },
];

/// Both cdb handlers read with "r" and write a new database with "n".
fn open_cdb(file: File, mode: Mode) -> std::result::Result<Box<dyn Store>, &'static str> {
    match mode {
        Mode::Read => Ok(Box::new(cdb::Reader::new(file))),
        Mode::Truncate => Ok(Box::new(cdb::Maker::new(file))),
        Mode::Create | Mode::Write => Err("Update operations are not supported"),
    }
}

fn handler_named(name: &[u8]) -> Option<&'static Handler> {
    HANDLERS.iter().find(|h| h.name.as_bytes().eq_ignore_ascii_case(name))
}

fn alter(interp: &Interp, name: &str, value: &[u8]) -> Result<bool> {
    if name != "dba.default_handler" || value.is_empty() || handler_named(value).is_some() {
        return Ok(true);
    }
    interp.warning(format!("ini_set(): No such handler: {}", String::from_utf8_lossy(value)))?;
    Ok(false)
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Read,
    Write,
    Truncate,
    Create,
}

/// `LOCK_SH`, `LOCK_EX` and `LOCK_NB` of `flock`.
const SHARED: i64 = 1;
const EXCLUSIVE: i64 = 2;
const NO_WAIT: i64 = 4;

/// What a connection has open. The handler's file is closed before the lock.
struct Database {
    handler: &'static Handler,
    path: Vec<u8>,
    mode: Mode,
    lock_mode: i64,
    store: RefCell<Box<dyn Store>>,
    _lock: Option<File>,
}

/// What a `Dba\Connection` object holds.
struct Connection {
    /// The number of the object.
    id: u32,
    /// What a persistent connection is found again by; unique for others.
    key: Vec<u8>,
    persistent: bool,
    database: RefCell<Option<Rc<Database>>>,
}

#[derive(Default)]
struct State {
    opened: Cell<u64>,
    /// The connections whose objects are alive, as `dba_list` shows them.
    connections: RefCell<Vec<Weak<Connection>>>,
    persistent: RefCell<Vec<(Vec<u8>, Rc<Database>)>>,
}

impl State {
    fn alive(&self) -> Vec<Rc<Connection>> {
        let mut connections = self.connections.borrow_mut();
        connections.retain(|c| c.strong_count() > 0);
        connections.iter().filter_map(Weak::upgrade).collect()
    }

    /// Whether an open database at this path forbids the lock wanted.
    fn locked(&self, path: &[u8], wanted: i64) -> bool {
        let used = self.alive().into_iter().filter_map(|c| c.database.borrow().clone());
        let kept = self.persistent.borrow();
        let kept = kept.iter().map(|(_, db)| db).filter(|db| Rc::strong_count(db) > 1).cloned();
        let found = used.chain(kept).find(|db| db.path == path);
        found.is_some_and(|other| {
            (wanted & EXCLUSIVE != 0 && other.lock_mode & (EXCLUSIVE | SHARED) != 0)
                || (other.lock_mode & EXCLUSIVE != 0 && wanted & (EXCLUSIVE | SHARED) != 0)
        })
    }
}

/// A line with its newline, at most `limit` bytes; `None` at the end.
fn read_line(file: &mut (impl Read + Seek), limit: usize) -> io::Result<Option<Vec<u8>>> {
    let mut line = Vec::new();
    while line.len() < limit {
        let mut buffer = [0; 128];
        let wanted = buffer.len().min(limit - line.len());
        let count = file.read(&mut buffer[..wanted])?;
        if count == 0 {
            break;
        }
        match buffer[..count].iter().position(|&b| b == b'\n') {
            Some(newline) => {
                line.extend_from_slice(&buffer[..=newline]);
                file.seek(SeekFrom::Current(newline as i64 + 1 - count as i64))?;
                break;
            }
            None => line.extend_from_slice(&buffer[..count]),
        }
    }
    Ok((!line.is_empty()).then_some(line))
}

/// C's `atoi`.
fn atoi(text: &[u8]) -> i32 {
    let text = text.trim_ascii_start();
    let negative = text.first() == Some(&b'-');
    let digits = text.strip_prefix(b"-").or_else(|| text.strip_prefix(b"+")).unwrap_or(text);
    let value = digits
        .iter()
        .take_while(|b| b.is_ascii_digit())
        .fold(0i64, |n, &b| n.saturating_mul(10).saturating_add(i64::from(b - b'0')));
    (if negative { -value } else { value }) as i32
}

fn register(table: &mut Table) {
    table.add("dba_open", |interp, args| open(interp, args, false));
    table.add("dba_popen", |interp, args| open(interp, args, true));
    table.add("dba_close", close);
    table.add("dba_exists", exists);
    table.add("dba_fetch", fetch);
    table.add("dba_key_split", key_split);
    table.add("dba_firstkey", first_key);
    table.add("dba_nextkey", next_key);
    table.add("dba_delete", delete);
    table.add("dba_insert", |interp, args| update(interp, args, true));
    table.add("dba_replace", |interp, args| update(interp, args, false));
    table.add("dba_optimize", optimize);
    table.add("dba_sync", sync);
    table.add("dba_handlers", handlers);
    table.add("dba_list", list);
}

/// The file of a path or URL; `None` after a warning. A stream that is not a
/// file comes back as `Some(None)`.
fn open_file(interp: &Interp, function: &str, path: &[u8], mode: &str) -> Result<Option<Option<File>>> {
    let stream = open_with_context(interp, function, path, mode.as_bytes(), false, &Value::Null)?;
    Ok(stream.map(|stream| match stream.backend {
        Backend::File(file) => Some(file),
        _ => None,
    }))
}

/// How a mode string asks to open and lock.
struct Opening {
    mode: Mode,
    /// 0 for no locking.
    lock_mode: i64,
    /// The database file itself is locked, not a `.lck` file beside it.
    lock_database: bool,
}

/// `[rwnc][dl-]?t?`
fn parse_mode(interp: &Interp, args: &Args, text: &[u8]) -> Result<std::result::Result<Opening, ()>> {
    let wrong = |what: &str| interp.argument_value_error(args, 1, what);
    let mut test = false;
    if text.len() > 3 {
        return Err(wrong("must be at most 3 characters"));
    }
    if text.len() == 3 {
        if text[2] != b't' {
            return Err(wrong("third character must be \"t\""));
        }
        test = true;
    }
    // Whether to lock, and whether the database file rather than a `.lck`.
    let (mut lock, mut lock_database, mut ignored) = (false, false, false);
    match text.get(1) {
        None => (lock, lock_database) = (true, true),
        Some(b't') => test = true,
        Some(b'-') => ignored = true,
        Some(b'd') => (lock, lock_database) = (true, true),
        Some(b'l') => lock = true,
        Some(_) => return Err(wrong("second character must be one of \"d\", \"l\", \"-\", or \"t\"")),
    }
    let (mode, wanted) = match text[0] {
        b'r' => (Mode::Read, SHARED),
        b'w' => (Mode::Write, EXCLUSIVE),
        b'c' => (Mode::Create, EXCLUSIVE),
        b'n' => (Mode::Truncate, EXCLUSIVE),
        _ => return Err(wrong("first character must be one of \"r\", \"w\", \"c\", or \"n\"")),
    };
    let mut lock_mode = if lock { wanted } else { 0 };
    if test {
        if ignored {
            return Err(wrong("cannot combine mode \"-\" (no lock) and \"t\" (test lock)"));
        }
        if lock_mode == 0 {
            return Ok(Err(()));
        }
        lock_mode |= NO_WAIT;
    }
    Ok(Ok(Opening { mode, lock_mode, lock_database }))
}

/// Opens and locks the files: the database's, and the lock file when it is
/// apart. `path` becomes the real path when the database itself is locked.
/// `Err` says why the driver is not started, `Ok(None)` that a warning has
/// said why already.
fn open_files(
    interp: &Interp,
    function: &str,
    path: &mut Vec<u8>,
    opening: &Opening,
) -> Result<std::result::Result<Option<(File, Option<File>)>, &'static str>> {
    let Opening { mode, lock_mode, lock_database } = *opening;
    // PHP opens for appending to create without truncating, and then takes
    // the appending away: "c+b" is that.
    let file_mode = match mode {
        Mode::Read => "r",
        Mode::Write => "r+b",
        Mode::Create => "c+b",
        Mode::Truncate => "w+b",
    };
    let mut lock = None;
    if lock_mode != 0 {
        let opened = if lock_database {
            open_file(interp, function, path, file_mode)?
        } else {
            let name = [path.as_slice(), b".lck"].concat();
            // A reader takes the lock file that is there without writing it.
            // Under `open_basedir` only the name it judged is looked at.
            let existing = mode == Mode::Read
                && basedir::permitted(interp, local(&name))
                    .is_some_and(|name| Path::new(&std::ffi::OsString::from_vec(name)).exists());
            let lock_file_mode = if existing { "rb" } else { "a+b" };
            open_file(interp, function, &name, lock_file_mode)?
        };
        let Some(file) = opened else {
            return Ok(Ok(None));
        };
        let Some(file) = file else {
            let why = if lock_database { "Unable to determine path for locking" } else { "Stream does not support locking" };
            return Ok(Err(why));
        };
        if lock_database {
            // The full name of the file just opened, judged like any other.
            let Some(real) = basedir::expanded(interp, function, local(path))? else {
                return Ok(Ok(None));
            };
            *path = real;
        }
        if lock_file(&file, lock_mode).is_err() {
            return Ok(Err("Unable to establish lock"));
        }
        lock = Some(file);
    }
    if lock_database && let Some(file) = lock {
        return Ok(Ok(Some((file, None))));
    }
    match open_file(interp, function, path, file_mode)? {
        Some(Some(file)) => Ok(Ok(Some((file, lock)))),
        Some(None) => {
            interp.warning(format!("{function}(): Could not cast stream"))?;
            Ok(Ok(None))
        }
        None => Ok(Ok(None)),
    }
}

fn open(interp: &Interp, args: &mut Args, persistent: bool) -> Result<Value> {
    let function = args.function.name.clone();
    let mut path = args.str(0).to_vec();
    check_path(interp, &function, 1, "path", &path)?;
    let mode_text = args.str(1);
    let handler_name = args.non_null(2).is_some().then(|| args.str(2));
    if path.is_empty() {
        return Err(interp.argument_value_error(args, 0, "must not be empty"));
    }
    if mode_text.is_empty() {
        return Err(interp.argument_value_error(args, 1, "must not be empty"));
    }
    if handler_name.as_ref().is_some_and(|name| name.is_empty()) {
        return Err(interp.argument_value_error(args, 2, "must not be empty"));
    }
    if args.int_or(4, 0) < 0 {
        return Err(interp.argument_value_error(args, 4, "must be greater than or equal to 0"));
    }
    if args.int_or(5, 0) < 0 {
        return Err(interp.argument_value_error(args, 5, "must be greater than or equal to 0"));
    }

    let state = interp.state::<State>();
    let number = if persistent { 0 } else { state.opened.replace(state.opened.get() + 1) };
    let number = format!("{}_{number}", u8::from(persistent));
    let name = handler_name.as_ref().map_or(&[][..], |name| name.as_slice());
    let key = [number.as_bytes(), &path, &mode_text, name].join(&0);
    if persistent {
        let found = state.persistent.borrow().iter().find(|(k, _)| *k == key).map(|(_, db)| db.clone());
        if let Some(database) = found {
            // Only the newest object of a persistent connection is listed.
            state.connections.borrow_mut().retain(|c| c.upgrade().is_some_and(|c| c.key != key));
            return connect(interp, key, persistent, database);
        }
    }

    let handler = match &handler_name {
        Some(name) => match handler_named(name) {
            Some(handler) => handler,
            None => {
                let name = String::from_utf8_lossy(name);
                interp.warning(format!("{function}(): Handler \"{name}\" is not available"))?;
                return Ok(Value::Bool(false));
            }
        },
        None => match handler_named(&interp.ini.get("dba.default_handler").unwrap_or_default()) {
            Some(handler) => handler,
            None => {
                interp.warning(format!("{function}(): No default handler selected"))?;
                return Ok(Value::Bool(false));
            }
        },
    };
    let Ok(opening) = parse_mode(interp, args, &mode_text)? else {
        interp.warning(format!(
            "{function}(): Handler {} doesn't uses locking for this mode which makes modifier t (test lock) obsolete",
            handler.name
        ))?;
        return Ok(Value::Bool(false));
    };

    let started = if state.locked(&path, opening.lock_mode) {
        Err("Unable to establish lock (database file already open)")
    } else {
        match open_files(interp, &function, &mut path, &opening)? {
            Ok(Some((file, lock))) => (handler.open)(file, opening.mode).map(|store| (store, lock)),
            Ok(None) => return Ok(Value::Bool(false)),
            Err(why) => Err(why),
        }
    };
    let (store, lock) = match started {
        Ok(started) => started,
        Err(why) => {
            interp.warning(format!("{function}(): Driver initialization failed for handler: {}: {why}", handler.name))?;
            return Ok(Value::Bool(false));
        }
    };
    let database = Rc::new(Database {
        handler,
        path,
        mode: opening.mode,
        lock_mode: opening.lock_mode,
        store: RefCell::new(store),
        _lock: lock,
    });
    if persistent {
        state.persistent.borrow_mut().push((key.clone(), database.clone()));
    }
    connect(interp, key, persistent, database)
}

/// A new object for an open database.
fn connect(interp: &Interp, key: Vec<u8>, persistent: bool, database: Rc<Database>) -> Result<Value> {
    let object = interp.new_internal_object(b"Dba\\Connection")?;
    let connection = Rc::new(Connection { id: object.id(), key, persistent, database: RefCell::new(Some(database)) });
    interp.state::<State>().connections.borrow_mut().push(Rc::downgrade(&connection));
    object.set_internal(connection);
    Ok(Value::Object(object))
}

fn connection(args: &Args, index: usize) -> Option<Rc<Connection>> {
    args.object(index).as_ref().and_then(Object::internal::<Connection>)
}

/// The open database of the connection passed as this argument.
fn database(interp: &Interp, args: &Args, index: usize) -> Result<Rc<Database>> {
    let database = connection(args, index).and_then(|c| c.database.borrow().clone());
    database.ok_or_else(|| interp.error("DBA connection has already been closed"))
}

/// A key: a string, or the group and name of an inifile key.
fn key_of(interp: &Interp, args: &Args) -> Result<Vec<u8>> {
    let Value::Array(parts) = args.get(0) else {
        return Ok(args.str(0).to_vec());
    };
    let parts: Vec<Value> = parts.iter().map(|(_, slot)| slot.get()).collect();
    let [group, name] = &parts[..] else {
        let function = &args.function.name;
        return Err(interp.error(format!(
            "{function}(): Argument #1 ($key) must have exactly two elements: \"key\" and \"name\""
        )));
    };
    let group = interp.to_string(group)?;
    let name = interp.to_string(name)?;
    if group.is_empty() {
        return Ok(name.to_vec());
    }
    Ok([b"[", group.as_slice(), b"]", name.as_slice()].concat())
}

/// Warns for a modification of a database opened for reading.
fn writable(interp: &Interp, args: &Args, database: &Database) -> Result<bool> {
    if database.mode != Mode::Read {
        return Ok(true);
    }
    interp.warning(format!("{}(): Cannot perform a modification on a readonly database", args.function.name))?;
    Ok(false)
}

fn close(interp: &Interp, args: &mut Args) -> Result<Value> {
    let database = database(interp, args, 0)?;
    let connection = connection(args, 0).expect("it has a database");
    connection.database.borrow_mut().take();
    let state = interp.state::<State>();
    state.connections.borrow_mut().retain(|c| !std::ptr::eq(c.as_ptr(), Rc::as_ptr(&connection)));
    // A persistent database goes when no other object uses it: these two
    // handles are the list's and this function's.
    if connection.persistent && Rc::strong_count(&database) == 2 {
        state.persistent.borrow_mut().retain(|(_, kept)| !Rc::ptr_eq(kept, &database));
    }
    Ok(Value::Null)
}

fn exists(interp: &Interp, args: &mut Args) -> Result<Value> {
    let database = database(interp, args, 1)?;
    let key = key_of(interp, args)?;
    let found = database.store.borrow_mut().exists(&key);
    Ok(Value::Bool(found))
}

/// The argument as an int parameter takes it.
fn int_argument(interp: &Interp, value: Value) -> Result<std::result::Result<i64, Value>> {
    let int = parse_type("int").expect("a type");
    Ok(interp.coerce_to_type(value, &int, None, None, false)?.map(|v| blitz_runtime::convert::to_int(&v)))
}

/// `dba_fetch($key, $dba, $skip = 0)`, or the deprecated
/// `dba_fetch($key, $skip, $dba)`.
fn fetch(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut legacy = None;
    if args.len() == 3
        && connection(args, 2).is_some()
        && !args.get(1).is_null()
        && let Ok(skip) = int_argument(interp, args.get(1))?
    {
        interp.deprecated("Calling dba_fetch() with $dba at the 3rd parameter is deprecated")?;
        legacy = Some(skip);
    }
    let (at, mut skip) = match legacy {
        Some(skip) => (2, skip),
        None => {
            if connection(args, 1).is_none() {
                let given = args.get(1).type_name();
                return Err(interp.type_error(format!(
                    "dba_fetch(): Argument #2 ($dba) must be of type Dba\\Connection, {given} given"
                )));
            }
            let skip = match args.len() {
                3 if args.get(2).is_null() => {
                    interp.deprecated("dba_fetch(): Passing null to parameter #3 ($skip) of type int is deprecated")?;
                    0
                }
                3 => match int_argument(interp, args.get(2))? {
                    Ok(skip) => skip,
                    Err(value) => {
                        let given = value.type_name();
                        return Err(interp.type_error(format!(
                            "dba_fetch(): Argument #3 ($skip) must be of type int, {given} given"
                        )));
                    }
                },
                _ => 0,
            };
            (1, skip)
        }
    };
    if i32::try_from(skip).is_err() {
        return Err(interp.argument_value_error(args, 2, &format!("must be between {} and {}", i32::MIN, i32::MAX)));
    }
    let database = database(interp, args, at)?;
    let key = key_of(interp, args)?;
    let name = database.handler.name;
    if skip != 0 {
        let least = match name {
            "cdb" => Some((0, "greater than or equal to zero")),
            "inifile" => Some((-1, "-1 and greater")),
            _ => None,
        };
        match least {
            Some((least, _)) if skip >= least => {}
            Some((_, accepted)) => {
                let accepted = match name {
                    "cdb" => format!("skip values {accepted}"),
                    _ => format!("skip value {accepted}"),
                };
                interp.notice(format!("dba_fetch(): Handler {name} accepts only {accepted}, using skip=0"))?;
                skip = 0;
            }
            None => {
                interp.notice(format!(
                    "dba_fetch(): Handler {name} does not support optional skip parameter, the value will be ignored"
                ))?;
                skip = 0;
            }
        }
    }
    let value = database.store.borrow_mut().fetch(&key, skip);
    Ok(value.map_or(Value::Bool(false), Value::str))
}

fn key_split(interp: &Interp, args: &mut Args) -> Result<Value> {
    if matches!(args.get(0), Value::Null | Value::Bool(false)) {
        interp.deprecated("dba_key_split(): Passing false or null is deprecated since 8.4")?;
        return Ok(Value::Bool(false));
    }
    let key = args.str(0);
    // PHP looks for the "]" in a C string.
    let text = key.split(|&b| b == 0).next().unwrap_or_default();
    let close = text.iter().position(|&b| b == b']').filter(|_| text.first() == Some(&b'['));
    let (group, name) = match close {
        Some(at) => (&key[1..at], &key[at + 1..]),
        None => (&[][..], key.as_slice()),
    };
    let mut parts = Array::new();
    parts.set(Key::Int(0), Value::str(group));
    parts.set(Key::Int(1), Value::str(name));
    Ok(Value::array(parts))
}

fn first_key(interp: &Interp, args: &mut Args) -> Result<Value> {
    let database = database(interp, args, 0)?;
    let key = database.store.borrow_mut().first_key();
    Ok(key.map_or(Value::Bool(false), Value::str))
}

fn next_key(interp: &Interp, args: &mut Args) -> Result<Value> {
    let database = database(interp, args, 0)?;
    let key = database.store.borrow_mut().next_key();
    Ok(key.map_or(Value::Bool(false), Value::str))
}

fn delete(interp: &Interp, args: &mut Args) -> Result<Value> {
    let database = database(interp, args, 1)?;
    if !writable(interp, args, &database)? {
        return Ok(Value::Bool(false));
    }
    let key = key_of(interp, args)?;
    let deleted = database.store.borrow_mut().delete(&key);
    Ok(Value::Bool(deleted))
}

fn update(interp: &Interp, args: &mut Args, insert: bool) -> Result<Value> {
    let database = database(interp, args, 2)?;
    if !writable(interp, args, &database)? {
        return Ok(Value::Bool(false));
    }
    let key = key_of(interp, args)?;
    let value = args.str(1);
    let stored = database.store.borrow_mut().update(&key, &value, insert);
    Ok(Value::Bool(stored))
}

/// No handler here has anything to reorganise.
fn optimize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let database = database(interp, args, 0)?;
    Ok(Value::Bool(writable(interp, args, &database)?))
}

/// Every write has gone to the file already.
fn sync(interp: &Interp, args: &mut Args) -> Result<Value> {
    database(interp, args, 0)?;
    Ok(Value::Bool(true))
}

fn handlers(_: &Interp, args: &mut Args) -> Result<Value> {
    let full = args.bool(0);
    let mut list = Array::new();
    for (index, handler) in HANDLERS.iter().enumerate() {
        if full {
            list.set_str(handler.name, Value::str(handler.version));
        } else {
            list.set(Key::Int(index as i64), Value::str(handler.name));
        }
    }
    Ok(Value::array(list))
}

fn list(interp: &Interp, _: &mut Args) -> Result<Value> {
    let mut list = Array::new();
    for connection in interp.state::<State>().alive() {
        if let Some(database) = connection.database.borrow().as_ref() {
            list.set(Key::Int(i64::from(connection.id)), Value::str(database.path.as_slice()));
        }
    }
    Ok(Value::array(list))
}
