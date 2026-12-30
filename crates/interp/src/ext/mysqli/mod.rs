//! The mysqli extension over the client of `ext/mysqlnd`. Each operation is a
//! method and also a `mysqli_` function that takes the object first. Results
//! are read whole.
//
// A close port of `ext/mysqli` of php-src 8.6, Copyright (c) The PHP Group and
// Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md). Authors:
// Zak Greant, Georg Richter, Andrey Hristov, Ulf Wendel.

pub mod access;
mod admin;
mod collation;
pub(crate) mod result;
mod stmt;

use crate::builtin::{declared, Args, Builtin, Handler, Table};
use crate::control::Result;
use crate::ext::mysqlnd::tls::Wanted;
use crate::ext::mysqlnd::{self, charset, Client, Column, Error, Head, Infile, Options, Reply};
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Key, Object, Value};
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::net::TcpStream;
use std::rc::Rc;

pub const PRELUDE: &str = include_str!("mysqli.php");

/// What mysqlnd calls itself.
const CLIENT_INFO: &str = "mysqlnd 8.6.1";
const CLIENT_VERSION: i64 = 80601;

const REPORT_ERROR: i64 = 1;
const REPORT_STRICT: i64 = 2;
const REPORT_INDEX: i64 = 4;
/// Server status flags `mysqli_report` looks at.
const NO_GOOD_INDEX_USED: u16 = 16;
const NO_INDEX_USED: u16 = 32;

const OPT_CONNECT_TIMEOUT: i64 = 0;
const OPT_LOCAL_INFILE: i64 = 8;
const OPT_LOAD_DATA_LOCAL_DIR: i64 = 43;
const SET_CHARSET_NAME: i64 = 7;
const INIT_COMMAND: i64 = 3;
const INT_AND_FLOAT_NATIVE: i64 = 201;

/// What holds for every connection of the script.
struct Driver {
    report: Cell<i64>,
    connect_errno: Cell<i64>,
    connect_error: RefCell<Option<Vec<u8>>>,
    /// Held once more by every connected link, which makes them countable.
    links: Rc<()>,
}

impl Driver {
    fn open_links(&self) -> i64 {
        Rc::strong_count(&self.links) as i64 - 1
    }
}

impl Default for Driver {
    fn default() -> Driver {
        Driver {
            report: Cell::new(REPORT_ERROR | REPORT_STRICT),
            connect_errno: Cell::new(0),
            connect_error: RefCell::new(None),
            links: Rc::default(),
        }
    }
}

/// The last error of a connection or a statement.
#[derive(Default, Clone)]
struct Trouble {
    code: u32,
    message: Vec<u8>,
    state: String,
}

impl Trouble {
    fn of(error: &Error) -> Trouble {
        Trouble { code: error.code, message: error.message.clone(), state: error.state.clone() }
    }

    fn state(&self) -> &str {
        if self.state.is_empty() { "00000" } else { &self.state }
    }

    fn list(&self) -> Array {
        if self.code == 0 {
            return Array::new();
        }
        let mut one = Array::new();
        one.set_str("errno", Value::Int(i64::from(self.code)));
        one.set_str("sqlstate", Value::from(self.state()));
        one.set_str("error", Value::str(self.message.clone()));
        Array::from_values([Value::array(one)])
    }
}

/// The state of a `mysqli` object.
#[derive(Default)]
struct Link {
    client: Option<Rc<RefCell<Client>>>,
    closed: bool,
    /// A failed `connect()` has given up the handle that keeps the errors.
    released: bool,
    /// The link's place among the open ones.
    counted: Option<Rc<()>>,
    trouble: Trouble,
    affected: i64,
    field_count: usize,
    /// The columns of the last statement, while its rows are still on the
    /// connection: no result object has taken them yet.
    waiting: Option<Vec<Column>>,
    host_info: String,
    charset: Vec<u8>,
    options: Vec<(i64, Value)>,
    /// `multi_query` has let queries hold several statements.
    multi_statements: bool,
    /// What `ssl_set` asked of the next connection.
    ssl: Wanted,
    /// A statement sent with `MYSQLI_ASYNC` awaits its answer, to be buffered
    /// or not.
    pending: Option<bool>,
}

#[derive(Default)]
struct LinkObject(RefCell<Link>);

fn link_of(object: &Object) -> Rc<LinkObject> {
    if let Some(link) = object.internal::<LinkObject>() {
        return link;
    }
    let link = Rc::new(LinkObject::default());
    object.set_internal(link.clone());
    link
}

/// How many links are connected.
fn open_links(interp: &Interp) -> i64 {
    interp.state::<Driver>().open_links()
}

/// The object a call is for, and the position of its first argument.
fn target(interp: &Interp, args: &Args, class: &str) -> Result<(Object, usize)> {
    if let Some(this) = &args.this {
        return Ok((this.clone(), 0));
    }
    match args.object(0) {
        Some(object) => Ok((object, 1)),
        None => Err(interp.type_error(format!("{}(): Argument #1 must be of type {class}", args.function.name))),
    }
}

/// A link that is connected, with its client.
fn open_link(interp: &Interp, args: &Args) -> Result<(Object, usize, Rc<LinkObject>, Rc<RefCell<Client>>)> {
    let (object, first) = target(interp, args, "mysqli")?;
    let (link, client) = connected(interp, &object)?;
    Ok((object, first, link, client))
}

/// The client of a `mysqli` object, which has to be connected.
fn connected(interp: &Interp, object: &Object) -> Result<(Rc<LinkObject>, Rc<RefCell<Client>>)> {
    let link = object.internal::<LinkObject>();
    let client = link.as_ref().and_then(|link| link.0.borrow().client.clone());
    if let (Some(link), Some(client)) = (&link, client) {
        return Ok((link.clone(), client));
    }
    // An object its constructor never ran on counts as closed.
    let what = match link.is_none_or(|link| link.0.borrow().closed) {
        true => "already closed",
        false => "not fully initialized",
    };
    Err(interp.error(format!("{} object is {what}", String::from_utf8_lossy(&object.class_name()))))
}

/// Writes a property as the extension itself does.
fn put(object: &Object, name: &str, value: Value) {
    let key = Key::from_bytes(name.as_bytes());
    let old = object.props.borrow_mut().get_slot_mut(&key).map(|slot| {
        let old = slot.get();
        slot.set(value.clone());
        old
    });
    if old.is_none() {
        object.props.borrow_mut().set(key, value);
    }
}

fn server_number(version: &[u8]) -> i64 {
    let text = String::from_utf8_lossy(version);
    let mut parts = text.split(|c: char| !c.is_ascii_digit()).map(|p| p.parse::<i64>().unwrap_or(0));
    let mut next = || parts.next().unwrap_or(0);
    next() * 10000 + next() * 100 + next()
}

/// A count the server gives, as a string past the integers; -1 after a
/// failure.
fn unsigned(number: u64, failure: bool) -> Value {
    match i64::try_from(number) {
        Ok(small) if small < i64::MAX => Value::Int(small),
        _ if failure => Value::Int(-1),
        _ => Value::str(number.to_string().into_bytes()),
    }
}

/// The properties of a `mysqli` object, from what is known now.
fn refresh(interp: &Interp, object: &Object) {
    let link = link_of(object);
    let driver = interp.state::<Driver>();
    let state = link.0.borrow();
    let client = state.client.as_ref().map(|c| c.borrow());
    let version = client.as_ref().map(|c| c.server_version.clone()).unwrap_or_default();
    let values = [
        ("affected_rows", unsigned(state.affected as u64, state.affected == -1)),
        ("client_info", Value::from(CLIENT_INFO)),
        ("client_version", Value::Int(CLIENT_VERSION)),
        ("connect_errno", Value::Int(driver.connect_errno.get())),
        ("connect_error", driver.connect_error.borrow().clone().map_or(Value::Null, Value::str)),
        ("errno", Value::Int(i64::from(state.trouble.code))),
        ("error", Value::str(state.trouble.message.clone())),
        ("error_list", Value::array(state.trouble.list())),
        ("field_count", Value::Int(state.field_count as i64)),
        ("host_info", Value::from(state.host_info.as_str())),
        ("info", client.as_ref().and_then(|c| c.info.clone()).map_or(Value::Null, Value::str)),
        ("insert_id", unsigned(client.as_ref().map_or(0, |c| c.insert_id), false)),
        ("server_info", Value::str(version.clone())),
        ("server_version", Value::Int(server_number(&version))),
        ("sqlstate", Value::from(state.trouble.state())),
        ("protocol_version", Value::Int(10)),
        ("thread_id", Value::Int(client.as_ref().map_or(0, |c| i64::from(c.thread_id)))),
        ("warning_count", Value::Int(client.as_ref().map_or(0, |c| i64::from(c.warnings)))),
    ];
    drop(client);
    drop(state);
    for (name, value) in values {
        put(object, name, value);
    }
}

/// Tells of an error as `mysqli_report` says to: an exception, a warning or
/// nothing. The call then gives false.
fn report(interp: &Interp, function: &str, trouble: &Trouble) -> Result<Value> {
    let mode = interp.state::<Driver>().report.get();
    if mode & REPORT_ERROR == 0 {
        return Ok(Value::Bool(false));
    }
    if mode & REPORT_STRICT != 0 {
        return Err(raise(interp, trouble));
    }
    interp.warning(format!(
        "{function}(): ({}/{}): {}",
        trouble.state(),
        trouble.code,
        String::from_utf8_lossy(&trouble.message)
    ))?;
    Ok(Value::Bool(false))
}

fn raise(interp: &Interp, trouble: &Trouble) -> crate::control::Unwind {
    let made = interp.require_class(b"mysqli_sql_exception").and_then(|class| interp.instantiate(&class));
    match made {
        Ok(exception) => {
            interp.set_throwable_property(&exception, "message", Value::str(trouble.message.clone()));
            interp.set_throwable_property(&exception, "code", Value::Int(i64::from(trouble.code)));
            put(&exception, "\0*\0sqlstate", Value::from(trouble.state()));
            crate::control::Unwind::Throw(exception)
        }
        Err(unwind) => unwind,
    }
}

/// `php_mysqli_report_index`: under `MYSQLI_REPORT_INDEX` a statement that
/// used no index, or a poor one, is an error.
fn report_index(interp: &Interp, function: &str, client: &RefCell<Client>, query: &[u8]) -> Result<()> {
    let mode = interp.state::<Driver>().report.get();
    let status = client.borrow().server_status();
    let index = match (status & NO_GOOD_INDEX_USED, status & NO_INDEX_USED) {
        _ if mode & REPORT_INDEX == 0 => return Ok(()),
        (0, 0) => return Ok(()),
        (0, _) => "No index",
        _ => "Bad index",
    };
    let message = [index.as_bytes(), b" used in query/prepared statement ", query].concat();
    let trouble = Trouble { code: 0, state: "00000".into(), message };
    if mode & REPORT_STRICT != 0 {
        return Err(raise(interp, &trouble));
    }
    interp.warning(format!("{function}(): (00000/0): {}", String::from_utf8_lossy(&trouble.message)))?;
    Ok(())
}

/// The warnings mysqlnd raises while it reads what the server sent.
fn warn_of(interp: &Interp, function: &str, notices: &[String]) -> Result<()> {
    for notice in notices {
        match notice.strip_prefix(mysqlnd::BARE) {
            Some(bare) => interp.warning(bare.to_string())?,
            None => interp.warning(format!("{function}(): {notice}"))?,
        };
    }
    Ok(())
}

/// Keeps the error of a command on its link and reports it.
fn failed(interp: &Interp, object: &Object, function: &str, error: &Error) -> Result<Value> {
    if error.only_warned() {
        succeeded(interp, object);
        warn_of(interp, function, &error.notices)?;
        return Ok(Value::Bool(false));
    }
    let trouble = Trouble::of(error);
    {
        let link = link_of(object);
        let mut state = link.0.borrow_mut();
        state.trouble = trouble.clone();
        state.affected = -1;
    }
    refresh(interp, object);
    warn_of(interp, function, &error.notices)?;
    report(interp, function, &trouble)
}

fn succeeded(interp: &Interp, object: &Object) {
    link_of(object).0.borrow_mut().trouble = Trouble::default();
    refresh(interp, object);
}

/// Takes the answer to a statement as the link's last one.
fn take_head(link: &LinkObject, head: Head) {
    let mut state = link.0.borrow_mut();
    state.trouble = Trouble::default();
    match head {
        Head::Ok { affected } => {
            state.affected = affected as i64;
            state.field_count = 0;
            state.waiting = None;
        }
        // The number of rows is not known before they are read.
        Head::Rows { columns } => {
            state.affected = -1;
            state.field_count = columns.len();
            state.waiting = Some(columns);
        }
    }
}

/// Sends a statement; false, after reporting, if the server refuses it.
fn send(interp: &Interp, object: &Object, client: &RefCell<Client>, function: &str, sql: &[u8]) -> Result<bool> {
    let link = link_of(object);
    let reply = {
        let mut client = client.borrow_mut();
        // Only `multi_query` takes several statements.
        if !client.more_results() && link.0.borrow().multi_statements {
            link.0.borrow_mut().multi_statements = false;
            let _ = client.set_multi_statements(false);
        }
        client.open_query(sql)
    };
    match reply {
        Ok(head) => {
            take_head(&link, head);
            refresh(interp, object);
            Ok(true)
        }
        Err(error) => {
            failed(interp, object, function, &error)?;
            Ok(false)
        }
    }
}

/// The values of a text result as the script gets them.
fn typed(link: &LinkObject, columns: &[Column], mut rows: Vec<Vec<Value>>) -> Vec<Vec<Value>> {
    let native = link.0.borrow().options.iter().any(|(o, v)| *o == INT_AND_FLOAT_NATIVE && convert::to_bool(v));
    for row in &mut rows {
        for (value, column) in row.iter_mut().zip(columns) {
            if column.kind == mysqlnd::types::BIT {
                if let Value::String(bytes) = value {
                    *value = mysqlnd::codec::bit(bytes);
                    if !native && let Value::Int(number) = value {
                        *value = Value::str(number.to_string().into_bytes());
                    }
                }
            } else if native {
                *value = mysqlnd::codec::native(value.clone(), column);
            }
        }
    }
    rows
}

/// The waiting rows as a result object; false when there are none. A
/// buffered result reads them all now, an unbuffered one as they are fetched.
/// The server may also refuse a statement among its rows.
fn take_result(interp: &Interp, object: &Object, function: &str, buffered: bool) -> Result<Value> {
    let link = link_of(object);
    let waiting = link.0.borrow_mut().waiting.take();
    let client = link.0.borrow().client.clone();
    let (Some(columns), Some(client)) = (waiting, client) else {
        return Ok(Value::Bool(false));
    };
    if !buffered {
        let source = result::Source { link: link.clone(), client };
        return Ok(Value::Object(result::make_unbuffered(interp, columns, source)?));
    }
    match read_rows(&link, &client, &columns) {
        Ok(rows) => {
            let made = result::make(interp, columns, rows, true)?;
            result::end_with(&made, client.borrow_mut().take_bad_rows());
            Ok(Value::Object(made))
        }
        Err(error) => failed(interp, object, function, &error),
    }
}

fn forget_trouble(object: &Object) {
    if let Ok(mut state) = link_of(object).0.try_borrow_mut() {
        state.trouble = Trouble::default();
        put(object, "errno", Value::Int(0));
        put(object, "error", Value::str(Vec::new()));
        put(object, "error_list", Value::array(Array::new()));
        put(object, "sqlstate", Value::from("00000"));
    }
}

/// Keeps what went wrong while rows were read.
fn keep_trouble(link: &LinkObject, error: &Error) {
    link.0.borrow_mut().trouble = Trouble::of(error);
}

/// All the rows still on the connection.
fn read_rows(link: &LinkObject, client: &RefCell<Client>, columns: &[Column]) -> std::result::Result<Vec<Vec<Value>>, Error> {
    let rows = client.borrow_mut().all_rows(columns, false)?;
    link.0.borrow_mut().affected = rows.len() as i64;
    Ok(typed(link, columns, rows))
}

fn connect_common(interp: &Interp, object: &Object, args: &Args, first: usize, function: &str) -> Result<bool> {
    let text = |index: usize, ini: &str| -> Vec<u8> {
        match args.non_null(first + index) {
            Some(value) => convert_text(interp, &value),
            None => interp.ini.get(ini).map(|v| v.to_vec()).unwrap_or_default(),
        }
    };
    let mut host = text(0, "mysqli.default_host");
    // A persistent connection is an ordinary one here.
    if let Some(rest) = host.strip_prefix(b"p:") {
        host = rest.to_vec();
    }
    // `host:port`, when the host is not an IPv6 address.
    let mut host_port = None;
    if let [name, number] = host.split(|&b| b == b':').collect::<Vec<_>>()[..] {
        host_port = std::str::from_utf8(number).ok().and_then(|n| n.parse::<i64>().ok());
        if host_port.is_some() {
            host = name.to_vec();
        }
    }
    if host.is_empty() {
        host = b"localhost".to_vec();
    }
    let user = text(1, "mysqli.default_user");
    let password = text(2, "mysqli.default_pw");
    let database = args.non_null(first + 3).map(|v| convert_text(interp, &v)).unwrap_or_default();
    let port = match args.non_null(first + 4) {
        Some(value) => convert::to_int(&value),
        None => interp.ini.get_int("mysqli.default_port"),
    };
    // mysqlnd puts the port after the host, so one the host names comes first.
    let port = host_port.unwrap_or(port);
    let port = u16::try_from(port).ok().filter(|&p| p != 0).unwrap_or(3306);
    let socket = Some(text(5, "mysqli.default_socket")).filter(|s| !s.is_empty());
    let socket = socket.unwrap_or_else(|| b"/var/run/mysqld/mysqld.sock".to_vec());
    let flags = args.non_null(first + 6).map_or(0, |v| convert::to_int(&v)) as u32;

    let link = link_of(object);
    let option = |wanted: i64| link.0.borrow().options.iter().rev().find(|(o, _)| *o == wanted).map(|(_, v)| v.clone());
    let timeout = option(OPT_CONNECT_TIMEOUT).map_or(60, |v| convert::to_int(&v));
    let over_unix = host == b"localhost";
    let old = link.0.borrow_mut().client.take();
    drop(old);
    link.0.borrow_mut().counted = None;
    let open = interp.state::<Driver>().open_links();
    let most = interp.ini.get_int("mysqli.max_links");
    if most != -1 && open >= most {
        interp.warning(format!("{function}(): Too many open links ({open})"))?;
        return Ok(false);
    }
    let option_charset = option(SET_CHARSET_NAME).map(|v| convert_text(interp, &v));
    let infile = infile(interp, &link, function)?;
    let thrown = RefCell::new(Ok(()));
    let warn = |notices: Vec<String>| {
        let raised = warn_of(interp, function, &notices);
        let _ = thrown.replace(raised);
    };
    // The flags say whether to verify; `MYSQLI_OPT_SSL_VERIFY_SERVER_CERT`
    // is overwritten by them (mysqlnd_command::enable_ssl).
    let mut wanted = link.0.borrow().ssl.clone();
    wanted.flag = flags & mysqlnd::SSL != 0;
    wanted.verify = match () {
        () if flags & mysqlnd::SSL_VERIFY != 0 => Some(true),
        () if flags & mysqlnd::SSL_DONT_VERIFY != 0 => Some(false),
        () => None,
    };
    let secure = |socket: TcpStream| match wanted.handshake(interp, function, &host, socket) {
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
        host: &host,
        port,
        socket: over_unix.then_some(socket.as_slice()),
        user: &user,
        password: &password,
        database: &database,
        flags: flags & (mysqlnd::FOUND_ROWS | mysqlnd::IGNORE_SPACE),
        timeout: u64::try_from(timeout).ok().filter(|&t| t > 0).map(std::time::Duration::from_secs),
        read_timeout: mysqlnd::read_timeout(interp),
        warn: &warn,
        tls: wanted.asked().then_some(&secure),
    });
    thrown.replace(Ok(()))?;
    let driver = interp.state::<Driver>();
    let connected = connected.and_then(|mut client| {
        client.lazy_rows = true;
        client.infile = infile;
        if let Some(charset) = option(SET_CHARSET_NAME) {
            let name = convert_text(interp, &charset);
            client.query(&[b"SET NAMES ".as_slice(), &name].concat())?;
            client.charset = charset::Cset::from_name(&String::from_utf8_lossy(&name));
        }
        if let Some(command) = option(INIT_COMMAND) {
            client.query(&convert_text(interp, &command)).and_then(|_| client.drain(false))?;
        }
        Ok(client)
    });
    match connected {
        Ok(mut client) => {
            warn_of(interp, function, &std::mem::take(&mut client.notices))?;
            driver.connect_errno.set(0);
            driver.connect_error.replace(None);
            {
                let mut state = link.0.borrow_mut();
                let charset = client.charset_name;
                state.client = Some(Rc::new(RefCell::new(client)));
                state.closed = false;
                state.released = false;
                state.counted = Some(driver.links.clone());
                state.trouble = Trouble::default();
                state.host_info = match over_unix {
                    true => "Localhost via UNIX socket".to_string(),
                    false => format!("{} via TCP/IP", String::from_utf8_lossy(&host)),
                };
                state.charset = option_charset.unwrap_or_else(|| charset.as_bytes().to_vec());
                state.pending = None;
                state.affected = 0;
                state.field_count = 0;
            }
            refresh(interp, object);
            Ok(true)
        }
        Err(error) => {
            driver.connect_errno.set(i64::from(error.code));
            driver.connect_error.replace(Some(error.message.clone()));
            // `real_connect` keeps the handle it was called on.
            link.0.borrow_mut().released = function == "mysqli::connect";
            let mut trouble = Trouble::of(&error);
            // What goes wrong while connecting is reported as general.
            trouble.state = "HY000".into();
            put(object, "connect_errno", Value::Int(i64::from(error.code)));
            put(object, "connect_error", Value::str(error.message.clone()));
            warn_of(interp, function, &error.notices)?;
            // Without exceptions a failed connection always warns.
            if driver.report.get() & REPORT_STRICT != 0 {
                return Err(raise(interp, &trouble));
            }
            interp.warning(format!(
                "{function}(): ({}/{}): {}",
                trouble.state(),
                trouble.code,
                String::from_utf8_lossy(&trouble.message)
            ))?;
            Ok(false)
        }
    }
}

/// Which files a connection may send: what `mysqli_options` said, else the
/// ini settings (`mysqli_common_connect`).
fn infile(interp: &Interp, link: &LinkObject, function: &str) -> Result<Infile> {
    let option = |wanted: i64| link.0.borrow().options.iter().rev().find(|(o, _)| *o == wanted).map(|(_, v)| v.clone());
    let enabled = match option(OPT_LOCAL_INFILE) {
        Some(value) => convert::to_bool(&value),
        None => interp.ini.get_bool("mysqli.allow_local_infile"),
    };
    let directory = match option(OPT_LOAD_DATA_LOCAL_DIR) {
        Some(value) => Some(convert_text(interp, &value)),
        None => match interp.ini.get("mysqli.local_infile_directory").filter(|d| !d.is_empty()) {
            Some(directory) if basedir::allowed(interp, function, &directory)? => Some(directory.to_vec()),
            _ => None,
        },
    };
    Ok(Infile { enabled, directory, basedir: Some(basedir::Later::new(interp)) })
}

/// An argument that the parameter types have already made a string.
fn convert_text(interp: &Interp, value: &Value) -> Vec<u8> {
    interp.to_string(value).map(|s| s.to_vec()).unwrap_or_default()
}

fn new_link(interp: &Interp) -> Result<Object> {
    let class = interp.require_class(b"mysqli")?;
    let object = interp.instantiate(&class)?;
    link_of(&object);
    Ok(object)
}

fn init(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let object = new_link(interp)?;
    refresh(interp, &object);
    Ok(Value::Object(object))
}

fn connect(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = new_link(interp)?;
    Ok(match connect_common(interp, &object, args, 0, "mysqli_connect")? {
        true => Value::Object(object),
        false => Value::Bool(false),
    })
}

/// `new mysqli` without arguments only makes the object.
fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = target(interp, args, "mysqli")?;
    if object.internal::<LinkObject>().is_some_and(|link| !link.0.borrow().closed) {
        return Err(interp.error("Cannot call constructor twice"));
    }
    link_of(&object).0.borrow_mut().closed = false;
    if (0..args.len()).any(|i| args.non_null(i).is_some()) {
        // A constructor that fails to connect leaves the object closed.
        let connected = connect_common(interp, &object, args, 0, "mysqli::__construct");
        if !matches!(connected, Ok(true)) {
            // What is known without a connection can still be read.
            refresh(interp, &object);
            link_of(&object).0.borrow_mut().closed = true;
        }
        connected?;
    } else {
        refresh(interp, &object);
    }
    Ok(Value::Null)
}

fn method_connect(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first) = target(interp, args, "mysqli")?;
    Ok(Value::Bool(connect_common(interp, &object, args, first, "mysqli::connect")?))
}

fn real_connect(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first) = target(interp, args, "mysqli")?;
    let function = if first == 0 { "mysqli::real_connect" } else { "mysqli_real_connect" };
    if link_of(&object).0.borrow().closed {
        return Err(interp.error(format!("{} object is already closed", String::from_utf8_lossy(&object.class_name()))));
    }
    Ok(Value::Bool(connect_common(interp, &object, args, first, function)?))
}

fn connect_errno(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(interp.state::<Driver>().connect_errno.get()))
}

fn connect_error(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(interp.state::<Driver>().connect_error.borrow().clone().map_or(Value::Null, Value::str))
}

fn close(interp: &Interp, args: &mut Args) -> Result<Value> {
    // A link that never connected closes too.
    let (object, _) = target(interp, args, "mysqli")?;
    let link = link_of(&object);
    if link.0.borrow().closed {
        return Err(interp.error(format!("{} object is already closed", String::from_utf8_lossy(&object.class_name()))));
    }
    let old = {
        let mut state = link.0.borrow_mut();
        state.closed = true;
        state.counted = None;
        state.waiting = None;
        state.client.take()
    };
    // Statements and results of the link may still hold the client.
    if let Some(client) = old {
        client.borrow_mut().quit();
    }
    Ok(Value::Bool(true))
}

fn query(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first, _, client) = open_link(interp, args)?;
    let sql = args.str(first).to_vec();
    if sql.is_empty() {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($query) must not be empty",
            args.function.name,
            first + 1
        )));
    }
    let mode = if args.len() > first + 1 { args.int(first + 1) } else { 0 };
    if !matches!(mode & !8, 0 | 1 | 16 | 17) {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($result_mode) must be either MYSQLI_USE_RESULT or MYSQLI_STORE_RESULT with MYSQLI_ASYNC as an optional bitmask flag",
            args.function.name,
            first + 2
        )));
    }
    if mode & 8 != 0 {
        return admin::send_only(interp, args, &sql, mode & 1 == 0);
    }
    if !send(interp, &object, &client, &args.function.name, &sql)? {
        return Ok(Value::Bool(false));
    }
    let rows = link_of(&object).0.borrow().waiting.is_some();
    if !rows {
        report_index(interp, &args.function.name, &client, &sql)?;
    }
    let result = answer(interp, &object, &args.function.name, mode & 1 == 0)?;
    if rows {
        report_index(interp, &args.function.name, &client, b"from previous query")?;
    }
    Ok(result)
}

/// What a statement that was accepted gives: its result, or true.
fn answer(interp: &Interp, object: &Object, function: &str, buffered: bool) -> Result<Value> {
    if link_of(object).0.borrow().waiting.is_none() {
        return Ok(Value::Bool(true));
    }
    take_result(interp, object, function, buffered)
}

fn real_query(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first, _, client) = open_link(interp, args)?;
    let sql = args.str(first).to_vec();
    let sent = send(interp, &object, &client, &args.function.name, &sql)?;
    if sent && link_of(&object).0.borrow().waiting.is_none() {
        report_index(interp, &args.function.name, &client, &sql)?;
    }
    Ok(Value::Bool(sent))
}

fn multi_query(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first, link, client) = open_link(interp, args)?;
    let sql = args.str(first).to_vec();
    let allowed = client.borrow_mut().set_multi_statements(true);
    if let Err(error) = allowed {
        // `MYSQLI_ENABLE_MQ` goes on to the query whatever came of it.
        warn_of(interp, &args.function.name, &error.notices)?;
    }
    // An earlier multi_query that failed must not turn them off again here.
    link.0.borrow_mut().multi_statements = false;
    let sent = send(interp, &object, &client, &args.function.name, &sql)?;
    link.0.borrow_mut().multi_statements = true;
    Ok(Value::Bool(sent))
}

fn store_result(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _, link, client) = open_link(interp, args)?;
    let none = link.0.borrow().waiting.is_none();
    let result = take_result(interp, &object, &args.function.name, true)?;
    if !matches!(result, Value::Bool(false)) {
        report_index(interp, &args.function.name, &client, b"from previous query")?;
    } else if none {
        // What the last statement failed with is told here too.
        let trouble = link.0.borrow().trouble.clone();
        if trouble.code != 0 {
            return report(interp, &args.function.name, &trouble);
        }
    }
    Ok(result)
}

fn use_result(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _, _, client) = open_link(interp, args)?;
    let result = take_result(interp, &object, &args.function.name, false)?;
    if !matches!(result, Value::Bool(false)) {
        report_index(interp, &args.function.name, &client, b"from previous query")?;
    }
    Ok(result)
}

fn more_results(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, _, _, client) = open_link(interp, args)?;
    let more = client.borrow().more_results();
    Ok(Value::Bool(more))
}

fn next_result(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _, link, client) = open_link(interp, args)?;
    if !client.borrow().more_results() {
        return Ok(Value::Bool(false));
    }
    // Rows nobody took are dropped.
    if link.0.borrow_mut().waiting.take().is_some() {
        client.borrow_mut().discard_rows();
    }
    let reply = client.borrow_mut().open_next_result();
    match reply {
        Ok(head) => {
            take_head(&link, head);
            refresh(interp, &object);
            Ok(Value::Bool(true))
        }
        Err(error) => failed(interp, &object, &args.function.name, &error),
    }
}

/// A name between back quotes, its own doubled.
fn quoted_name(name: &[u8]) -> Vec<u8> {
    let mut out = vec![b'`'];
    for &byte in name {
        out.push(byte);
        if byte == b'`' {
            out.push(byte);
        }
    }
    out.push(b'`');
    out
}

/// Runs a statement of the extension's own; its outcome as a bool.
fn run(interp: &Interp, args: &Args, sql: &[u8]) -> Result<Value> {
    let (object, _, link, client) = open_link(interp, args)?;
    let sent = send(interp, &object, &client, &args.function.name, sql)?;
    if link.0.borrow_mut().waiting.take().is_some() {
        client.borrow_mut().discard_rows();
    }
    Ok(Value::Bool(sent))
}

fn select_db(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first, _, client) = open_link(interp, args)?;
    let name = args.str(first).to_vec();
    let selected = client.borrow_mut().select_db(&name);
    match selected {
        Ok(()) => {
            succeeded(interp, &object);
            Ok(Value::Bool(true))
        }
        Err(error) => failed(interp, &object, &args.function.name, &error),
    }
}

fn autocommit(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, first) = target(interp, args, "mysqli")?;
    let sql: &[u8] = if args.bool(first) { b"SET AUTOCOMMIT=1" } else { b"SET AUTOCOMMIT=0" };
    run(interp, args, sql)
}

/// The name of a transaction goes to the server as a comment.
fn name_comment(interp: &Interp, args: &Args, index: usize) -> Result<Vec<u8>> {
    let Some(name) = args.non_null(index) else { return Ok(Vec::new()) };
    let name = interp.to_string(&name)?;
    let kept: Vec<u8> =
        name.iter().copied().filter(|b| b.is_ascii_alphanumeric() || b" -_=".contains(b)).collect();
    if kept.len() != name.len() {
        interp.warning(format!(
            "{}(): Transaction name has been truncated, since it can only contain the A-Z, a-z, 0-9, \"\\\", \"-\", \"_\", and \"=\" characters",
            args.function.name
        ))?;
    }
    Ok([b" /*".as_slice(), &kept, b"*/"].concat())
}

fn finish_transaction(interp: &Interp, args: &Args, verb: &str) -> Result<Value> {
    let (_, first) = target(interp, args, "mysqli")?;
    let flags = if args.len() > first { args.int(first) } else { 0 };
    let mut sql = verb.as_bytes().to_vec();
    if args.len() > first + 1 {
        sql.extend(name_comment(interp, args, first + 1)?);
    }
    for (bit, words) in [(1, " AND CHAIN"), (2, " AND NO CHAIN"), (4, " RELEASE"), (8, " NO RELEASE")] {
        if flags & bit != 0 {
            sql.extend_from_slice(words.as_bytes());
        }
    }
    run(interp, args, &sql)
}

fn commit(interp: &Interp, args: &mut Args) -> Result<Value> {
    finish_transaction(interp, args, "COMMIT")
}

fn rollback(interp: &Interp, args: &mut Args) -> Result<Value> {
    finish_transaction(interp, args, "ROLLBACK")
}

fn begin_transaction(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, first) = target(interp, args, "mysqli")?;
    let flags = if args.len() > first { args.int(first) } else { 0 };
    if !(0..=7).contains(&flags) {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($flags) must be one of the MYSQLI_TRANS_* constants",
            args.function.name,
            first + 1
        )));
    }
    let mut sql = b"START TRANSACTION".to_vec();
    if args.len() > first + 1 {
        sql.extend(name_comment(interp, args, first + 1)?);
    }
    let words: Vec<&str> = [(1, "WITH CONSISTENT SNAPSHOT"), (2, "READ WRITE"), (4, "READ ONLY")]
        .iter()
        .filter(|(bit, _)| flags & bit != 0)
        .map(|(_, word)| *word)
        .collect();
    if !words.is_empty() {
        sql.push(b' ');
        sql.extend_from_slice(words.join(", ").as_bytes());
    }
    run(interp, args, &sql)
}

fn savepoint_statement(interp: &Interp, args: &Args, verb: &str) -> Result<Value> {
    let (_, first) = target(interp, args, "mysqli")?;
    let name = args.str(first);
    if name.is_empty() {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($name) must not be empty",
            args.function.name,
            first + 1
        )));
    }
    let sql = [verb.as_bytes(), &quoted_name(&name)].concat();
    run(interp, args, &sql)
}

fn savepoint(interp: &Interp, args: &mut Args) -> Result<Value> {
    savepoint_statement(interp, args, "SAVEPOINT ")
}

fn release_savepoint(interp: &Interp, args: &mut Args) -> Result<Value> {
    savepoint_statement(interp, args, "RELEASE SAVEPOINT ")
}

fn kill(interp: &Interp, args: &mut Args) -> Result<Value> {
    outdated(interp, args, "kill", "8.4, use KILL CONNECTION/QUERY SQL statement instead")?;
    let (_, first) = target(interp, args, "mysqli")?;
    let id = args.int(first);
    if id <= 0 {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($process_id) must be greater than 0",
            args.function.name,
            first + 1
        )));
    }
    let (object, _, _, client) = open_link(interp, args)?;
    let own = i64::from(client.borrow().thread_id);
    let info = client.borrow().info.clone();
    let answer = client.borrow_mut().query(format!("KILL {id}").as_bytes());
    if id == own {
        // PHP does not wait for the answer to its own end.
        client.borrow_mut().info = info;
    }
    match answer {
        // A connection that ends itself hears that it was interrupted.
        Err(error) if id != own => failed(interp, &object, &args.function.name, &error),
        _ => {
            succeeded(interp, &object);
            Ok(Value::Bool(true))
        }
    }
}

fn escape(interp: &Interp, args: &Args) -> Result<Vec<u8>> {
    let (_, first, _, client) = open_link(interp, args)?;
    let client = client.borrow();
    let mut out = Vec::new();
    charset::escape_into(&mut out, &args.str(first), client.charset, client.no_backslash_escapes());
    Ok(out)
}

fn real_escape_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(escape(interp, args)?))
}

fn quote_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let escaped = escape(interp, args)?;
    Ok(Value::str([b"'".as_slice(), &escaped, b"'"].concat()))
}

fn set_charset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first, link, client) = open_link(interp, args)?;
    let name = args.str(first).to_vec();
    if name.is_empty() || !name.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_') {
        let error = Error::client(2019, "Invalid characterset or character set not supported");
        return failed(interp, &object, &args.function.name, &error);
    }
    let sql = [b"SET NAMES ".as_slice(), &name].concat();
    let sent = send(interp, &object, &client, &args.function.name, &sql)?;
    if sent {
        client.borrow_mut().charset = charset::Cset::from_name(&String::from_utf8_lossy(&name));
        link.0.borrow_mut().charset = name.to_ascii_lowercase();
    }
    Ok(Value::Bool(sent))
}

fn character_set_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, _, link, _) = open_link(interp, args)?;
    let name = link.0.borrow().charset.clone();
    Ok(Value::str(name))
}

fn get_charset(interp: &Interp, args: &mut Args) -> Result<Value> {
    outdated(interp, args, "get_charset", "8.6, did you mean mysqli_character_set_name()?")?;
    let (_, _, link, _) = open_link(interp, args)?;
    let name = link.0.borrow().charset.clone();
    let (collation, shortest, longest) = collation::described(&String::from_utf8_lossy(&name));
    let mut object = Array::new();
    object.set_str("charset", Value::str(name));
    object.set_str("collation", Value::str(collation));
    object.set_str("dir", Value::from(""));
    object.set_str("min_length", Value::Int(shortest));
    object.set_str("max_length", Value::Int(longest));
    object.set_str("number", Value::Int(0));
    object.set_str("state", Value::Int(1));
    Ok(Value::Object(interp.new_std_class(object)?))
}

fn options(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first) = target(interp, args, "mysqli")?;
    let link = link_of(&object);
    if link.0.borrow().closed {
        return Err(interp.error("mysqli object is already closed"));
    }
    let (option, value) = (args.int(first), args.get(first + 1));
    // MYSQLI_OPT_LOCAL_INFILE and the rest of the client's options.
    if !matches!(option, 0 | 1 | 3 | 4 | 5 | 7 | 8 | 11 | 21 | 35 | 37 | 43 | 201 | 202 | 203) {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} ($option) must be MYSQLI_INIT_COMMAND, MYSQLI_SET_CHARSET_NAME, \
             MYSQLI_SERVER_PUBLIC_KEY, or one of the MYSQLI_OPT_* constants",
            args.function.name,
            first + 1
        )));
    }
    // Each is read as the number or the text it stands for.
    let value = match option {
        INIT_COMMAND | SET_CHARSET_NAME | OPT_LOAD_DATA_LOCAL_DIR | 4 | 5 | 35 => Value::str(interp.to_string(&value)?.to_vec()),
        _ => value,
    };
    if option == SET_CHARSET_NAME
        && let Value::String(name) = &value
        && !charset::known(name)
    {
        return failed(interp, &object, &args.function.name, &Error::client(2019, "Unknown character set"));
    }
    link.0.borrow_mut().options.push((option, value));
    let client = link.0.borrow().client.clone();
    if let Some(client) = client
        && matches!(option, OPT_LOCAL_INFILE | OPT_LOAD_DATA_LOCAL_DIR)
    {
        let infile = infile(interp, &link, &args.function.name)?;
        client.borrow_mut().infile = infile;
    }
    Ok(Value::Bool(true))
}

/// The files and ciphers of the connection's TLS, used when it connects;
/// an empty one is none (`mysqli_ssl_set`).
fn ssl_set(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first) = target(interp, args, "mysqli")?;
    let text = |index: usize| -> Option<Vec<u8>> {
        args.non_null(first + index).map(|v| convert_text(interp, &v)).filter(|text| !text.is_empty())
    };
    let wanted = Wanted {
        key: text(0),
        certificate: text(1),
        ca: text(2),
        ca_path: text(3),
        ciphers: text(4),
        ..Wanted::default()
    };
    link_of(&object).0.borrow_mut().ssl = wanted;
    Ok(Value::Bool(true))
}

/// The notice of a method that is on its way out; a function's is given as it
/// is called.
fn outdated(interp: &Interp, args: &Args, method: &str, since: &str) -> Result<()> {
    match args.this.is_some() {
        true => interp.deprecated(format!("Method mysqli::{method}() is deprecated since {since}")),
        false => Ok(()),
    }
}

fn ping(interp: &Interp, args: &mut Args) -> Result<Value> {
    outdated(interp, args, "ping", "8.4, because the reconnect feature has been removed in PHP 8.2 and this method is now redundant")?;
    let (object, _, _, client) = open_link(interp, args)?;
    let answer = client.borrow_mut().ping();
    match answer {
        Ok(()) => {
            succeeded(interp, &object);
            Ok(Value::Bool(true))
        }
        Err(error) => failed(interp, &object, &args.function.name, &error),
    }
}

fn stat(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _, _, client) = open_link(interp, args)?;
    let answer = client.borrow_mut().statistics();
    match answer {
        Ok(text) => Ok(Value::str(text)),
        Err(error) => failed(interp, &object, &args.function.name, &error),
    }
}

fn change_user(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, first, link, client) = open_link(interp, args)?;
    let (user, password) = (args.str(first), args.str(first + 1));
    let database = args.non_null(first + 2).map(|v| convert_text(interp, &v)).unwrap_or_default();
    let changed = client.borrow_mut().change_user(&user, &password, &database);
    let notices = std::mem::take(&mut client.borrow_mut().notices);
    warn_of(interp, &args.function.name, &notices)?;
    match changed {
        Ok(()) => {
            // The character set the options ask for is set again.
            let charset = link.0.borrow().options.iter().rev().find(|(o, _)| *o == SET_CHARSET_NAME).map(|(_, v)| v.clone());
            if let Some(charset) = charset {
                let sql = [b"SET NAMES ".as_slice(), &convert_text(interp, &charset)].concat();
                if let Err(error) = client.borrow_mut().query(&sql) {
                    return failed(interp, &object, &args.function.name, &error);
                }
            }
            succeeded(interp, &object);
            Ok(Value::Bool(true))
        }
        Err(error) => failed(interp, &object, &args.function.name, &error),
    }
}

/// The rows of `SHOW WARNINGS`, as a chain of `mysqli_warning`.
fn warnings_of(interp: &Interp, client: &RefCell<Client>) -> Result<Value> {
    if client.borrow().warnings == 0 {
        return Ok(Value::Bool(false));
    }
    let Ok(Reply::Rows { rows, .. }) = client.borrow_mut().query(b"SHOW WARNINGS") else {
        return Ok(Value::Bool(false));
    };
    let mut entries = rows.iter().map(|row| {
        let text = |i: usize| row.get(i).cloned().unwrap_or(Value::Null);
        (Value::Int(convert::to_int(&text(1))), text(2))
    });
    let Some((code, message)) = entries.next() else {
        return Ok(Value::Bool(false));
    };
    let following = entries.map(|(code, message)| Value::array(Array::from_values([code, message])));
    let class = interp.require_class(b"mysqli_warning")?;
    let warning = interp.instantiate(&class)?;
    put(&warning, "message", message);
    put(&warning, "sqlstate", Value::from("HY000"));
    put(&warning, "errno", code);
    put(&warning, "\0mysqli_warning\0following", Value::array(Array::from_values(following)));
    Ok(Value::Object(warning))
}

fn get_warnings(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, _, _, client) = open_link(interp, args)?;
    warnings_of(interp, &client)
}

/// The functions that only read one property of a link.
fn property(interp: &Interp, args: &Args, name: &str) -> Result<Value> {
    let (object, ..) = open_link(interp, args)?;
    let value = object.props.borrow().get_str(name);
    Ok(value.unwrap_or(Value::Null))
}

macro_rules! properties {
    ($($function:ident: $property:literal;)*) => {
        $(fn $function(interp: &Interp, args: &mut Args) -> Result<Value> {
            property(interp, args, $property)
        })*
    };
}

properties! {
    affected_rows: "affected_rows";
    errno: "errno";
    error: "error";
    error_list: "error_list";
    field_count: "field_count";
    host_info: "host_info";
    info: "info";
    insert_id: "insert_id";
    server_info: "server_info";
    server_version: "server_version";
    sqlstate: "sqlstate";
    proto_info: "protocol_version";
    thread_id: "thread_id";
    warning_count: "warning_count";
}

fn client_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.this.is_none() && args.non_null(0).is_some() {
        interp.deprecated("mysqli_get_client_info(): Passing connection object as an argument is deprecated")?;
    }
    Ok(Value::from(CLIENT_INFO))
}

fn client_version(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(CLIENT_VERSION))
}

fn thread_safe(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(false))
}

fn set_report(interp: &Interp, args: &mut Args) -> Result<Value> {
    interp.state::<Driver>().report.set(args.int(0));
    Ok(Value::Bool(true))
}

fn driver_report(interp: &Interp, args: &mut Args) -> Result<Value> {
    let driver = interp.state::<Driver>();
    if let Some(mode) = args.non_null(0) {
        driver.report.set(convert::to_int(&mode));
    }
    Ok(Value::Int(driver.report.get()))
}

/// The operations that are a method of `mysqli` and a function.
const LINK: &[(&str, &str, Handler)] = &[
    ("autocommit", "mysqli_autocommit", autocommit),
    ("begin_transaction", "mysqli_begin_transaction", begin_transaction),
    ("change_user", "mysqli_change_user", change_user),
    ("character_set_name", "mysqli_character_set_name", character_set_name),
    ("close", "mysqli_close", close),
    ("commit", "mysqli_commit", commit),
    ("execute_query", "mysqli_execute_query", stmt::execute_query),
    ("get_charset", "mysqli_get_charset", get_charset),
    ("get_warnings", "mysqli_get_warnings", get_warnings),
    ("kill", "mysqli_kill", kill),
    ("multi_query", "mysqli_multi_query", multi_query),
    ("more_results", "mysqli_more_results", more_results),
    ("next_result", "mysqli_next_result", next_result),
    ("ping", "mysqli_ping", ping),
    ("prepare", "mysqli_prepare", stmt::prepare_new),
    ("query", "mysqli_query", query),
    ("real_connect", "mysqli_real_connect", real_connect),
    ("real_escape_string", "mysqli_real_escape_string", real_escape_string),
    ("escape_string", "mysqli_escape_string", real_escape_string),
    ("quote_string", "mysqli_quote_string", quote_string),
    ("real_query", "mysqli_real_query", real_query),
    ("release_savepoint", "mysqli_release_savepoint", release_savepoint),
    ("rollback", "mysqli_rollback", rollback),
    ("savepoint", "mysqli_savepoint", savepoint),
    ("select_db", "mysqli_select_db", select_db),
    ("set_charset", "mysqli_set_charset", set_charset),
    ("options", "mysqli_options", options),
    ("set_opt", "mysqli_set_opt", options),
    ("ssl_set", "mysqli_ssl_set", ssl_set),
    ("stat", "mysqli_stat", stat),
    ("stmt_init", "mysqli_stmt_init", stmt::init),
    ("store_result", "mysqli_store_result", store_result),
    ("thread_safe", "mysqli_thread_safe", thread_safe),
    ("use_result", "mysqli_use_result", use_result),
];

pub fn register(table: &mut Table) {
    for &(_, function, handler) in LINK {
        table.add(function, handler);
    }
    let functions: [(&str, Handler); 21] = [
        ("mysqli_init", init),
        ("mysqli_connect", connect),
        ("mysqli_connect_errno", connect_errno),
        ("mysqli_connect_error", connect_error),
        ("mysqli_affected_rows", affected_rows),
        ("mysqli_errno", errno),
        ("mysqli_error", error),
        ("mysqli_error_list", error_list),
        ("mysqli_field_count", field_count),
        ("mysqli_get_host_info", host_info),
        ("mysqli_info", info),
        ("mysqli_insert_id", insert_id),
        ("mysqli_get_server_info", server_info),
        ("mysqli_get_server_version", server_version),
        ("mysqli_sqlstate", sqlstate),
        ("mysqli_get_proto_info", proto_info),
        ("mysqli_thread_id", thread_id),
        ("mysqli_warning_count", warning_count),
        ("mysqli_get_client_info", client_info),
        ("mysqli_get_client_version", client_version),
        ("mysqli_report", set_report),
    ];
    for (name, handler) in functions {
        table.add(name, handler);
    }
    admin::register(table);
    result::register(table);
    stmt::register(table);
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let mut add = |name: String, handler: Handler| {
        table.insert(name.clone(), Rc::new(declared(&name, handler)));
    };
    for &(method, _, handler) in LINK {
        add(format!("mysqli::{method}"), handler);
    }
    add("mysqli::__construct".into(), construct);
    add("mysqli::connect".into(), method_connect);
    add("mysqli::init".into(), |interp, args| {
        outdated(interp, args, "init", "8.1, replace calls to parent::init() with parent::__construct()")?;
        let (object, _) = target(interp, args, "mysqli")?;
        link_of(&object);
        Ok(Value::Null)
    });
    add("mysqli::get_client_info".into(), |interp, args| {
        outdated(interp, args, "get_client_info", "8.1, use mysqli_get_client_info() instead")?;
        client_info(interp, args)
    });
    add("mysqli::get_server_info".into(), server_info);
    add("mysqli_driver::__report".into(), driver_report);
    admin::methods(&mut add);
    result::methods(&mut add);
    stmt::methods(&mut add);
}
