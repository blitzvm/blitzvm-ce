//! The odbc extension, over unixODBC.
//
// A port of `ext/odbc/php_odbc.c` of php-src 8.6, Copyright (c) The PHP Group
// and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: Stig Sæther Bakken, Andreas Karajannis, Frank M. Kromann, Daniel
// R. Kalowsky and others.

mod catalog;
mod fetch;
mod result;

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_odbc as odbc;
use blitz_runtime::object::{Scalar, WeakObject};
use blitz_runtime::{Array, Object, Value};
use result::ResultSlot;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::{Rc, Weak};

pub const EXTENSION: Extension = Extension {
    name: "odbc",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("odbc.php"),
    constants: include_str!("constants.tsv"),
    ini: &[
        ("odbc.allow_persistent", "1"),
        ("odbc.max_persistent", "-1"),
        ("odbc.max_links", "-1"),
        ("odbc.defaultlrl", "4096"),
        ("odbc.defaultbinmode", "1"),
        ("odbc.check_persistent", "1"),
        ("odbc.default_cursortype", "3"),
    ],
    owns: |name| name.starts_with("odbc_"),
    start: |_| Ok(()),
    alter: |_, name, _| {
        let system = ["odbc.allow_persistent", "odbc.max_persistent", "odbc.max_links", "odbc.check_persistent"];
        Ok(!system.contains(&name))
    },
};

fn register(table: &mut Table) {
    table.add("odbc_connect", |interp, args| connect(interp, args, false));
    table.add("odbc_pconnect", |interp, args| connect(interp, args, true));
    table.add("odbc_close", close);
    table.add("odbc_close_all", close_all);
    table.add("odbc_autocommit", autocommit);
    table.add("odbc_commit", |interp, args| transact(interp, args, true));
    table.add("odbc_rollback", |interp, args| transact(interp, args, false));
    table.add("odbc_error", |interp, args| last_error(interp, args, |error| error.0));
    table.add("odbc_errormsg", |interp, args| last_error(interp, args, |error| error.1));
    table.add("odbc_data_source", data_source);
    table.add("odbc_connection_string_is_quoted", |_, args| {
        Ok(Value::Bool(odbc::connstr::is_quoted(&args.str(0))))
    });
    table.add("odbc_connection_string_should_quote", |_, args| {
        Ok(Value::Bool(odbc::connstr::should_quote(&args.str(0))))
    });
    table.add("odbc_connection_string_quote", |_, args| Ok(Value::str(odbc::connstr::quote(&args.str(0)))));
    result::register(table);
    fetch::register(table);
    catalog::register(table);
}

/// An SQLSTATE and its message.
type LastError = (Vec<u8>, Vec<u8>);

/// What the extension keeps for the script.
#[derive(Default)]
struct State {
    /// The object of each connection string, for a second connect with it.
    links: RefCell<HashMap<Vec<u8>, WeakObject>>,
    /// Every connection object made, for `odbc_close_all`.
    objects: RefCell<Vec<WeakObject>>,
    persistent: RefCell<HashMap<Vec<u8>, Rc<Conn>>>,
    open: Rc<Cell<i64>>,
    last_error: RefCell<LastError>,
}

/// A connection to a data source.
struct Conn {
    odbc: Rc<odbc::Connection>,
    persistent: bool,
    last_error: RefCell<LastError>,
    /// The results, which closing the connection ends.
    results: RefCell<Vec<Weak<ResultSlot>>>,
    open: Rc<Cell<i64>>,
}

impl Conn {
    fn close_results(&self) {
        let results = std::mem::take(&mut *self.results.borrow_mut());
        for slot in results.iter().filter_map(Weak::upgrade) {
            let old = slot.borrow_mut().take();
            drop(old);
        }
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.open.set(self.open.get() - 1);
    }
}

/// What an `Odbc\Connection` holds: nothing once closed.
struct Link(RefCell<Option<Rc<Conn>>>);

impl Link {
    fn close(&self) -> Option<Rc<Conn>> {
        let conn = self.0.borrow_mut().take();
        if let Some(conn) = &conn {
            conn.close_results();
        }
        conn
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.close();
    }
}

/// Gives an object of the extension PHP's handlers for its two classes: an
/// int cast is its number (`odbc_connection_cast_object`), and it equals only
/// itself (`zend_objects_not_comparable`).
fn set_handlers(object: &Object) {
    object.set_scalar(|object, wanted| matches!(wanted, Scalar::Int).then(|| Value::Int(object.id().into())));
    object.set_order(|a, b| Some(a.ptr_eq(b).then_some(Ordering::Equal)));
}

/// The warning about what went wrong, which is also kept for `odbc_error`.
fn sql_error(
    interp: &Interp,
    function: &str,
    conn: Option<&Conn>,
    record: Option<odbc::Diagnostic>,
    during: &str,
) -> Result<()> {
    let (state, message) = match record {
        Some(record) => (record.state.into_bytes(), record.message),
        None => (b"HY000".to_vec(), b"Failed to fetch error message".to_vec()),
    };
    *interp.state::<State>().last_error.borrow_mut() = (state.clone(), message.clone());
    if let Some(conn) = conn {
        *conn.last_error.borrow_mut() = (state.clone(), message.clone());
    }
    let mut text = format!("{function}(): SQL error: ").into_bytes();
    text.extend_from_slice(&message);
    text.extend_from_slice(b", SQL state ");
    text.extend_from_slice(&state);
    if !during.is_empty() {
        text.extend_from_slice(format!(" in {during}").as_bytes());
    }
    interp.warning(text)
}

fn closed_connection(interp: &Interp) -> Unwind {
    interp.error("ODBC connection has already been closed")
}

/// The open connection of the argument, which the signature has checked to be
/// an `Odbc\Connection`.
fn connection(interp: &Interp, args: &Args, index: usize) -> Result<Rc<Conn>> {
    let conn = args.object(index).and_then(|object| object.internal::<Link>()).and_then(|link| link.0.borrow().clone());
    conn.ok_or_else(|| closed_connection(interp))
}

/// A string that may be null, and holds no NUL byte.
fn optional_path(interp: &Interp, args: &Args, index: usize) -> Result<Option<Vec<u8>>> {
    if args.non_null(index).is_none() {
        return Ok(None);
    }
    let text = args.str(index);
    if text.contains(&0) {
        return Err(interp.argument_value_error(args, index, "must not contain any null bytes"));
    }
    Ok(Some(text.to_vec()))
}

/// Opens the handles and connects them; None after the warning.
fn open(
    interp: &Interp,
    function: &str,
    source: &[u8],
    user: Option<&[u8]>,
    password: Option<&[u8]>,
    cursor: i64,
) -> Result<Option<Rc<odbc::Connection>>> {
    // As SQLAllocEnv does, ODBC 2 behaviour is asked for.
    let Some(connection) = odbc::Connection::new(2) else {
        sql_error(interp, function, None, None, "SQLAllocEnv")?;
        return Ok(None);
    };
    if cursor != odbc::CUR_USE_DRIVER
        && connection.set_attribute(odbc::ATTR_ODBC_CURSORS, cursor as usize) != odbc::SUCCESS
    {
        sql_error(interp, function, None, connection.diagnostic(), "SQLSetConnectOption")?;
        return Ok(None);
    }
    // A connection string may have "=" but no ";", as in "DSN=PHP".
    let code = if source.contains(&b'=') {
        connection.driver_connect(&odbc::connstr::with_credentials(source, user, password))
    } else {
        connection.connect(source, user, password)
    };
    if !odbc::succeeded(code) {
        sql_error(interp, function, None, connection.diagnostic(), "SQLConnect")?;
        return Ok(None);
    }
    Ok(Some(Rc::new(connection)))
}

/// Whether a persistent connection kept from before still answers.
fn alive(connection: &odbc::Connection) -> bool {
    let (code, dead) = connection.attribute(odbc::ATTR_CONNECTION_DEAD);
    if code == odbc::SUCCESS && dead == 1 {
        return false;
    }
    connection.info_text(odbc::DATA_SOURCE_READ_ONLY).is_some_and(|answer| !answer.is_empty())
}

fn new_link(interp: &Interp, conn: Rc<Conn>) -> Result<Object> {
    let object = interp.new_internal_object(b"Odbc\\Connection")?;
    object.set_internal(Rc::new(Link(RefCell::new(Some(conn)))));
    set_handlers(&object);
    interp.state::<State>().objects.borrow_mut().push(object.downgrade());
    Ok(object)
}

fn is_open(object: &Object) -> bool {
    object.internal::<Link>().is_some_and(|link| link.0.borrow().is_some())
}

fn connect(interp: &Interp, args: &mut Args, persistent: bool) -> Result<Value> {
    let function = args.function.name.clone();
    let source = args.str(0);
    if source.contains(&0) {
        return Err(interp.argument_value_error(args, 0, "must not contain any null bytes"));
    }
    let user = optional_path(interp, args, 1)?;
    let password = optional_path(interp, args, 2)?;
    let cursor = args.int_or(3, odbc::CUR_USE_DRIVER);
    if ![odbc::CUR_USE_DRIVER, odbc::CUR_USE_IF_NEEDED, odbc::CUR_USE_ODBC].contains(&cursor) {
        let why = "must be one of SQL_CUR_USE_IF_NEEDED, SQL_CUR_USE_ODBC, or SQL_CUR_USE_DRIVER";
        return Err(interp.argument_value_error(args, 3, why));
    }
    let persistent = persistent && interp.ini.get_bool("odbc.allow_persistent");
    let key = [
        if persistent { &b"1"[..] } else { &b"0"[..] },
        &source,
        user.as_deref().unwrap_or_default(),
        password.as_deref().unwrap_or_default(),
        cursor.to_string().as_bytes(),
    ]
    .join(&b'_');
    let state = interp.state::<State>();
    let known = state.links.borrow().get(&key).and_then(WeakObject::upgrade).filter(is_open);

    if persistent {
        let held = state.persistent.borrow().get(&key).cloned();
        if let Some(conn) = held {
            if !interp.ini.get_bool("odbc.check_persistent") || alive(&conn.odbc) {
                if let Some(object) = known {
                    return Ok(Value::Object(object));
                }
                let object = new_link(interp, conn)?;
                state.links.borrow_mut().insert(key, object.downgrade());
                return Ok(Value::Object(object));
            }
            let gone = state.persistent.borrow_mut().remove(&key);
            drop(gone);
        }
    } else if let Some(object) = known {
        return Ok(Value::Object(object));
    }

    let open_links = state.open.get();
    let limit = |name: &str| interp.ini.get_int(name);
    if limit("odbc.max_links") != -1 && open_links >= limit("odbc.max_links") {
        let what = if persistent { "links" } else { "connections" };
        interp.warning(format!("{function}(): Too many open {what} ({open_links})"))?;
        return Ok(Value::Bool(false));
    }
    let kept = state.persistent.borrow().len() as i64;
    if persistent && limit("odbc.max_persistent") != -1 && kept >= limit("odbc.max_persistent") {
        interp.warning(format!("{function}(): Too many open persistent links ({kept})"))?;
        return Ok(Value::Bool(false));
    }
    let Some(odbc) = open(interp, &function, &source, user.as_deref(), password.as_deref(), cursor)? else {
        return Ok(Value::Bool(false));
    };
    state.open.set(state.open.get() + 1);
    let conn = Rc::new(Conn {
        odbc,
        persistent,
        last_error: RefCell::default(),
        results: RefCell::default(),
        open: state.open.clone(),
    });
    if persistent {
        let old = state.persistent.borrow_mut().insert(key.clone(), conn.clone());
        drop(old);
    }
    let object = new_link(interp, conn)?;
    state.links.borrow_mut().insert(key, object.downgrade());
    Ok(Value::Object(object))
}

/// Closes a link, and ends its connection if it is persistent.
fn close_link(interp: &Interp, link: &Link) -> bool {
    let Some(conn) = link.close() else {
        return false;
    };
    if conn.persistent {
        let state = interp.state::<State>();
        state.persistent.borrow_mut().retain(|_, kept| !Rc::ptr_eq(kept, &conn));
    }
    true
}

fn close(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = args.object(0).and_then(|object| object.internal::<Link>());
    match link {
        Some(link) if close_link(interp, &link) => Ok(Value::Null),
        _ => Err(closed_connection(interp)),
    }
}

fn close_all(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let state = interp.state::<State>();
    let objects = std::mem::take(&mut *state.objects.borrow_mut());
    for object in objects.iter().filter_map(WeakObject::upgrade) {
        if let Some(link) = object.internal::<Link>() {
            link.close();
        }
    }
    state.links.borrow_mut().clear();
    let persistent = std::mem::take(&mut *state.persistent.borrow_mut());
    for conn in persistent.values() {
        conn.close_results();
    }
    drop(persistent);
    Ok(Value::Null)
}

fn autocommit(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = connection(interp, args, 0)?;
    let function = &args.function.name;
    if args.non_null(1).is_some() {
        if !odbc::succeeded(conn.odbc.set_attribute(odbc::ATTR_AUTOCOMMIT, usize::from(args.bool(1)))) {
            sql_error(interp, function, Some(&conn), conn.odbc.diagnostic(), "Set autocommit")?;
            return Ok(Value::Bool(false));
        }
        return Ok(Value::Bool(true));
    }
    let (code, status) = conn.odbc.attribute(odbc::ATTR_AUTOCOMMIT);
    if !odbc::succeeded(code) {
        sql_error(interp, function, Some(&conn), conn.odbc.diagnostic(), "Get commit status")?;
        return Ok(Value::Bool(false));
    }
    Ok(Value::Int(status.into()))
}

fn transact(interp: &Interp, args: &mut Args, commit: bool) -> Result<Value> {
    let conn = connection(interp, args, 0)?;
    if !odbc::succeeded(conn.odbc.end_transaction(commit)) {
        sql_error(interp, &args.function.name, Some(&conn), conn.odbc.diagnostic(), "SQLTransact")?;
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(true))
}

fn last_error(interp: &Interp, args: &mut Args, part: fn(LastError) -> Vec<u8>) -> Result<Value> {
    let error = match args.non_null(0) {
        Some(_) => connection(interp, args, 0)?.last_error.borrow().clone(),
        None => interp.state::<State>().last_error.borrow().clone(),
    };
    Ok(Value::str(part(error)))
}

fn data_source(interp: &Interp, args: &mut Args) -> Result<Value> {
    // SQL_FETCH_FIRST is 2 and SQL_FETCH_NEXT is 1.
    let direction = args.int(1);
    if !matches!(direction, 1 | 2) {
        return Err(interp.argument_value_error(args, 1, "must be either SQL_FETCH_FIRST or SQL_FETCH_NEXT"));
    }
    let conn = connection(interp, args, 0)?;
    let (code, server, description) = conn.odbc.data_source(direction as u16);
    if code == odbc::NO_DATA {
        return Ok(Value::Null);
    }
    if code != odbc::SUCCESS {
        sql_error(interp, &args.function.name, Some(&conn), conn.odbc.diagnostic(), "SQLDataSources")?;
        return Ok(Value::Bool(false));
    }
    if server.is_empty() || description.is_empty() {
        return Ok(Value::Bool(false));
    }
    let mut array = Array::new();
    array.set_str("server", Value::str(server));
    array.set_str("description", Value::str(description));
    Ok(Value::array(array))
}
