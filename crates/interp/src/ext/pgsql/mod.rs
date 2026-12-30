//! The pgsql extension: the PostgreSQL functions, over libpq.
//
// A port of parts of `ext/pgsql/pgsql.c` of php-src 8.6, Copyright (c) The PHP
// Group and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: Zeev Suraski, Jouni Ahto, Yasuo Ohgaki, Chris Kings-Lynne.

mod large;
mod query;
mod result;
mod table;
mod text;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_pq as pq;
use blitz_runtime::object::WeakObject;
use blitz_runtime::{Array, Object, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "pgsql",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("pgsql.php"),
    constants: include_str!("constants.tsv"),
    ini: &[
        ("pgsql.allow_persistent", "1"),
        ("pgsql.max_persistent", "-1"),
        ("pgsql.max_links", "-1"),
        ("pgsql.auto_reset_persistent", "0"),
        ("pgsql.ignore_notice", "0"),
        ("pgsql.log_notice", "0"),
    ],
    owns: |name| name.starts_with("pg_"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

const CONNECT_FORCE_NEW: i64 = 2;
const CONNECT_ASYNC: i64 = 4;
const NOTICE_LAST: i64 = 1;
const NOTICE_ALL: i64 = 2;
const NOTICE_CLEAR: i64 = 3;

fn register(table: &mut Table) {
    table.add("pg_connect", |interp, args| connect(interp, args, false));
    table.add("pg_pconnect", |interp, args| connect(interp, args, true));
    table.add("pg_connect_poll", |interp, args| Ok(Value::Int(link(interp, args, 0)?.pq.connect_poll().into())));
    table.add("pg_close", close);
    table.add("pg_dbname", |interp, args| setting(interp, args, pq::Connection::database));
    table.add("pg_options", |interp, args| setting(interp, args, pq::Connection::options));
    table.add("pg_port", |interp, args| setting(interp, args, pq::Connection::port));
    table.add("pg_tty", |interp, args| setting(interp, args, pq::Connection::tty));
    table.add("pg_host", |interp, args| setting(interp, args, pq::Connection::host));
    table.add("pg_last_error", last_error);
    table.add("pg_errormessage", last_error);
    table.add("pg_version", version);
    table.add("pg_jit", jit);
    table.add("pg_parameter_status", parameter_status);
    table.add("pg_ping", ping);
    table.add("pg_last_notice", last_notice);
    table.add("pg_connection_status", |interp, args| Ok(Value::Int(link(interp, args, 0)?.pq.status().into())));
    table.add("pg_transaction_status", |interp, args| {
        Ok(Value::Int(link(interp, args, 0)?.pq.transaction_status().into()))
    });
    table.add("pg_connection_reset", |interp, args| {
        let conn = link(interp, args, 0)?;
        conn.pq.reset();
        Ok(Value::Bool(conn.pq.status() != pq::CONNECTION_BAD))
    });
    table.add("pg_get_pid", |interp, args| Ok(Value::Int(link(interp, args, 0)?.pq.backend_pid().into())));
    query::register(table);
    result::register(table);
    large::register(table);
    text::register(table);
    table::register(table);
}

/// What the extension keeps for the script.
#[derive(Default)]
struct State {
    /// The link used by the calls that name none.
    default: RefCell<Option<Object>>,
    /// The object of each connection string still connected.
    links: RefCell<HashMap<Vec<u8>, WeakObject>>,
    persistent: RefCell<HashMap<Vec<u8>, Rc<Conn>>>,
    open: Rc<Cell<i64>>,
}

/// A connection to a server.
pub struct Conn {
    pq: pq::Connection,
    /// What the server has said besides its answers.
    notices: RefCell<Vec<Vec<u8>>>,
    persistent: bool,
    /// The names of types and of tables, by their OIDs.
    types: RefCell<HashMap<u32, Vec<u8>>>,
    tables: RefCell<HashMap<u32, Vec<u8>>>,
    open: Rc<Cell<i64>>,
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.open.set(self.open.get() - 1);
    }
}

impl Conn {
    /// Keeps the notices that have come.
    fn collect(&self, interp: &Interp, function: &str) -> Result<()> {
        for message in self.pq.take_notices() {
            if interp.ini.get_bool("pgsql.ignore_notice") {
                continue;
            }
            let message = trimmed(&message);
            self.notices.borrow_mut().push(message.clone());
            if interp.ini.get_bool("pgsql.log_notice") {
                interp.notice([format!("{function}(): ").as_bytes(), &message].concat())?;
            }
        }
        Ok(())
    }

    /// The warning with the server's last error.
    fn warn(&self, interp: &Interp, function: &str, what: &str) -> Result<()> {
        let message = trimmed(&self.pq.error_message());
        interp.warning([format!("{function}(): {what}: ").as_bytes(), &message].concat())
    }

    /// Reads away the results not yet fetched and says how many there were.
    fn discard(&self) -> usize {
        std::iter::from_fn(|| self.pq.get_result()).count()
    }
}

/// A message of the server without its line end.
fn trimmed(message: &[u8]) -> Vec<u8> {
    let mut end = message.len();
    if end > 2 && matches!(message[end - 2], b'\r' | b'\n') && message[end - 1] == b'.' {
        end -= 1;
    }
    while end > 1 && matches!(message[end - 1], b'\r' | b'\n') {
        end -= 1;
    }
    message[..end].to_vec()
}

/// What a `PgSql\Connection` holds: nothing once closed.
struct Link(RefCell<Option<Rc<Conn>>>);

impl Link {
    fn close(&self) {
        let old = self.0.borrow_mut().take();
        // The notices are the link's, though a persistent connection outlives
        // it (`pgsql_link_free`).
        if let Some(conn) = old.as_ref().filter(|conn| conn.persistent) {
            conn.pq.take_notices();
            conn.notices.borrow_mut().clear();
        }
        drop(old);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.close();
    }
}

fn connection_of(object: &Object) -> Option<Rc<Conn>> {
    object.internal::<Link>().and_then(|link| link.0.borrow().clone())
}

/// The connection of a value that must be an open `PgSql\Connection`.
fn link_from(interp: &Interp, function: &str, number: usize, value: &Value) -> Result<Rc<Conn>> {
    let Value::Object(object) = value else {
        return Err(wrong_link(interp, function, number, value));
    };
    let Some(link) = object.internal::<Link>() else {
        return Err(wrong_link(interp, function, number, value));
    };
    let conn = link.0.borrow().clone();
    conn.ok_or_else(|| interp.error("PostgreSQL connection has already been closed"))
}

fn wrong_link(interp: &Interp, function: &str, number: usize, value: &Value) -> crate::control::Unwind {
    interp.type_error(format!(
        "{function}(): Argument #{number} ($connection) must be of type PgSql\\Connection, {} given",
        value.type_name()
    ))
}

fn link(interp: &Interp, args: &Args, index: usize) -> Result<Rc<Conn>> {
    link_from(interp, &args.function.name, index + 1, &args.get(index))
}

/// The link of a call that names none.
fn default_link(interp: &Interp, function: &str) -> Result<Rc<Conn>> {
    let object = interp.state::<State>().default.borrow().clone();
    interp.deprecated(format!("{function}(): Automatic fetching of PostgreSQL connection is deprecated"))?;
    let Some(object) = object else {
        return Err(interp.error("No PostgreSQL connection opened yet"));
    };
    connection_of(&object).ok_or_else(|| interp.error("PostgreSQL connection has already been closed"))
}

/// The link of an optional first argument.
fn link_or_default(interp: &Interp, args: &Args) -> Result<Rc<Conn>> {
    match args.non_null(0) {
        Some(_) => link(interp, args, 0),
        None => default_link(interp, &args.function.name),
    }
}

/// The link of a call whose first argument may be left out, and where the
/// arguments after it then begin.
fn leading_link(interp: &Interp, args: &Args, least: usize) -> Result<(Rc<Conn>, usize)> {
    match args.len() {
        n if n == least => Ok((default_link(interp, &args.function.name)?, 0)),
        n if n == least + 1 => Ok((link(interp, args, 0)?, 1)),
        n => {
            let (bound, limit) = if n < least { ("at least", least) } else { ("at most", least + 1) };
            let plural = if limit == 1 { "" } else { "s" };
            Err(interp.argument_count_error(format!(
                "{}() expects {bound} {limit} argument{plural}, {n} given",
                args.function.name
            )))
        }
    }
}

fn set_default(interp: &Interp, object: &Object) {
    let old = interp.state::<State>().default.replace(Some(object.clone()));
    drop(old);
}

fn connect(interp: &Interp, args: &mut Args, persistent: bool) -> Result<Value> {
    let function = args.function.name.clone();
    let source = args.str(0);
    if source.contains(&0) {
        return Err(interp.argument_value_error(args, 0, "must not contain any null bytes"));
    }
    let flags = args.int(1);
    let mut key = b"pgsql".to_vec();
    key.extend_from_slice(&source);
    key.extend_from_slice(format!("_{}", flags & !CONNECT_FORCE_NEW).as_bytes());
    let state = interp.state::<State>();
    let persistent = persistent && interp.ini.get_bool("pgsql.allow_persistent");
    if !persistent && flags & CONNECT_FORCE_NEW == 0 {
        let known = state.links.borrow().get(&key).and_then(WeakObject::upgrade);
        if let Some(object) = known.filter(|object| connection_of(object).is_some()) {
            set_default(interp, &object);
            return Ok(Value::Object(object));
        }
    }
    let held = persistent.then(|| state.persistent.borrow().get(&key).cloned()).flatten();
    let conn = match held {
        Some(conn) => {
            if flags & CONNECT_FORCE_NEW != 0 {
                conn.discard();
                conn.pq.reset();
            }
            // Something has to be sent for a lost connection to show.
            if interp.ini.get_int("pgsql.auto_reset_persistent") & 1 != 0 {
                conn.pq.exec(b"select 1");
            }
            if conn.pq.status() == pq::CONNECTION_BAD {
                conn.pq.reset();
                if conn.pq.status() == pq::CONNECTION_BAD {
                    interp.warning(format!("{function}(): PostgreSQL connection lost, unable to reconnect"))?;
                    let gone = state.persistent.borrow_mut().remove(&key);
                    drop(gone);
                    return Ok(Value::Bool(false));
                }
            }
            conn.pq.exec(b"RESET ALL;");
            conn
        }
        None => {
            let open = state.open.get();
            let limit = |name: &str| interp.ini.get_int(name);
            let mut full = None;
            if limit("pgsql.max_links") != -1 && open >= limit("pgsql.max_links") {
                full = Some("");
            } else if persistent && limit("pgsql.max_persistent") != -1 {
                let kept = state.persistent.borrow().len() as i64;
                full = (kept >= limit("pgsql.max_persistent")).then_some("persistent ");
            }
            if let Some(kind) = full {
                interp.warning(format!("{function}(): Cannot create new link. Too many open {kind}links ({open})"))?;
                return Ok(Value::Bool(false));
            }
            let connection = if !persistent && flags & CONNECT_ASYNC != 0 {
                pq::Connection::start(&source)
            } else {
                pq::Connection::open(&source)
            };
            let connection = match connection {
                Some(connection) if connection.status() != pq::CONNECTION_BAD => connection,
                failed => {
                    let message = failed.map_or_else(Vec::new, |c| trimmed(&c.error_message()));
                    let text = format!("{function}(): Unable to connect to PostgreSQL server: ");
                    interp.warning([text.as_bytes(), &message].concat())?;
                    return Ok(Value::Bool(false));
                }
            };
            state.open.set(open + 1);
            let conn = Rc::new(Conn {
                pq: connection,
                notices: RefCell::default(),
                persistent,
                types: RefCell::default(),
                tables: RefCell::default(),
                open: state.open.clone(),
            });
            if persistent {
                let old = state.persistent.borrow_mut().insert(key.clone(), conn.clone());
                drop(old);
            }
            conn
        }
    };
    let object = interp.new_internal_object(b"PgSql\\Connection")?;
    object.set_internal(Rc::new(Link(RefCell::new(Some(conn)))));
    if !persistent {
        state.links.borrow_mut().insert(key, object.downgrade());
    }
    set_default(interp, &object);
    Ok(Value::Object(object))
}

fn close(interp: &Interp, args: &mut Args) -> Result<Value> {
    let state = interp.state::<State>();
    if args.non_null(0).is_none() {
        default_link(interp, &args.function.name)?;
        let old = state.default.borrow_mut().take();
        drop(old);
        return Ok(Value::Bool(true));
    }
    let conn = link(interp, args, 0)?;
    let object = args.object(0).expect("checked to be a link");
    let is_default = state.default.borrow().as_ref().is_some_and(|d| d.ptr_eq(&object));
    if is_default {
        let old = state.default.borrow_mut().take();
        drop(old);
    }
    conn.discard();
    if !conn.persistent {
        conn.pq.untrace();
    }
    if let Some(link) = object.internal::<Link>() {
        link.close();
    }
    Ok(Value::Bool(true))
}

fn setting(interp: &Interp, args: &mut Args, read: fn(&pq::Connection) -> Option<Vec<u8>>) -> Result<Value> {
    let conn = link_or_default(interp, args)?;
    Ok(Value::str(read(&conn.pq).unwrap_or_default()))
}

fn last_error(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = link_or_default(interp, args)?;
    Ok(Value::str(trimmed(&conn.pq.error_message())))
}

fn client_version() -> String {
    let version = pq::library_version();
    format!("{}.{}", version / 10000, version % 10000)
}

/// The constants of `constants.tsv` that this libpq does not give.
pub fn absent_constants() -> &'static [&'static str] {
    if pq::has_chunked_rows() { &[] } else { &["PGSQL_TUPLES_CHUNK"] }
}

/// The constants that tell which libpq this is.
pub fn constants() -> [(&'static str, Value); 2] {
    let version = client_version();
    [
        ("PGSQL_LIBPQ_VERSION", Value::str(version.clone().into_bytes())),
        ("PGSQL_LIBPQ_VERSION_STR", Value::str(version.into_bytes())),
    ]
}

fn version(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = link_or_default(interp, args)?;
    let mut array = Array::new();
    array.set_str("client", Value::str(client_version().into_bytes()));
    array.set_str("protocol", Value::Int(conn.pq.protocol_version().into()));
    let parameter = |name: &str| conn.pq.parameter_status(name).map_or(Value::Null, Value::str);
    array.set_str("server", parameter("server_version"));
    for name in [
        "server_encoding",
        "client_encoding",
        "is_superuser",
        "session_authorization",
        "DateStyle",
        "IntervalStyle",
        "TimeZone",
        "integer_datetimes",
        "standard_conforming_strings",
        "application_name",
    ] {
        array.set_str(name, parameter(name));
    }
    Ok(Value::array(array))
}

fn jit(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = link_or_default(interp, args)?;
    let mut array = Array::new();
    for (key, sql) in [("jit_provider", "SHOW jit_provider"), ("jit", "SHOW jit")] {
        let value = conn
            .pq
            .exec(sql.as_bytes())
            .filter(|r| r.status() == pq::TUPLES_OK && r.rows() > 0)
            .map_or(Value::Null, |r| Value::str(r.value(0, 0).to_vec()));
        array.set_str(key, value);
    }
    Ok(Value::array(array))
}

fn parameter_status(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (conn, first) = leading_link(interp, args, 1)?;
    let name = interp.to_string(&args.get(first))?;
    Ok(conn.pq.parameter_status(&String::from_utf8_lossy(&name)).map_or(Value::Bool(false), Value::str))
}

fn ping(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = link_or_default(interp, args)?;
    let answered = || conn.pq.exec(b"SELECT 1;").is_some_and(|r| r.status() == pq::TUPLES_OK);
    conn.discard();
    let mut up = answered() && conn.pq.status() == pq::CONNECTION_OK;
    if !up {
        conn.pq.reset();
        up = conn.pq.status() == pq::CONNECTION_OK;
    }
    conn.collect(interp, &args.function.name)?;
    Ok(Value::Bool(up))
}

fn last_notice(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = link(interp, args, 0)?;
    conn.collect(interp, &args.function.name)?;
    let mode = args.int_or(1, NOTICE_LAST);
    Ok(match mode {
        NOTICE_LAST => Value::str(conn.notices.borrow().last().cloned().unwrap_or_default()),
        NOTICE_ALL => {
            let mut all = Array::new();
            for notice in conn.notices.borrow().iter() {
                all.push(Value::str(notice.clone()));
            }
            Value::array(all)
        }
        NOTICE_CLEAR => {
            conn.notices.borrow_mut().clear();
            Value::Bool(true)
        }
        _ => {
            let why = "must be one of PGSQL_NOTICE_LAST, PGSQL_NOTICE_ALL, or PGSQL_NOTICE_CLEAR";
            return Err(interp.argument_value_error(args, 1, why));
        }
    })
}
