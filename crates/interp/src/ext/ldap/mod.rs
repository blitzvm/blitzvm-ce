//! The ldap extension: the LDAP functions, over libldap (`blitz-ldap`).
//
// A port of `ext/ldap/ldap.c` of php-src 8.6, Copyright (c) The PHP Group and
// Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: Amitay Isaacs, Eric Warnke, Jani Taskinen.

mod controls;
mod entries;
mod options;
mod search;
mod write;

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::ext::optional::Extension;
use crate::ext::standard::file::check_path;
use crate::interp::Interp;
use blitz_ldap as ldap;
use blitz_runtime::{Object, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "ldap",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("ldap.php"),
    constants: include_str!("constants.tsv"),
    ini: &[("ldap.max_links", "-1")],
    owns: |name| name.starts_with("ldap_"),
    start: |_| Ok(()),
    // It is set for the whole process.
    alter: |_, name, _| Ok(name != "ldap.max_links"),
};

fn register(table: &mut Table) {
    table.add("ldap_connect", connect);
    table.add("ldap_unbind", unbind);
    table.add("ldap_close", unbind);
    table.add("ldap_bind", bind);
    table.add("ldap_bind_ext", bind_ext);
    table.add("ldap_sasl_bind", sasl_bind);
    table.add("ldap_start_tls", start_tls);
    table.add("ldap_set_rebind_proc", set_rebind_proc);
    search::register(table);
    entries::register(table);
    write::register(table);
    options::register(table);
}

/// What the extension keeps for the script.
#[derive(Default)]
struct State {
    open: Rc<Cell<i64>>,
    /// Whether the TLS context of the process was built from the settings it
    /// has now.
    tls_current: Cell<bool>,
}

/// A session with a server.
struct Conn {
    ldap: ldap::Connection,
    /// The callback of `ldap_set_rebind_proc`.
    rebind: RefCell<Option<Value>>,
    open: Rc<Cell<i64>>,
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.open.set(self.open.get() - 1);
    }
}

/// What an `LDAP\Connection` holds: nothing once closed.
type LinkState = RefCell<Option<Rc<Conn>>>;

/// An open `LDAP\Connection` and its session.
struct Link {
    object: Object,
    conn: Rc<Conn>,
}

impl Link {
    /// Runs a request, with the script's callback answering the referrals.
    fn run<R>(&self, interp: &Interp, call: impl FnOnce(&ldap::Connection) -> R) -> Result<R> {
        let Some(function) = self.conn.rebind.borrow().clone() else {
            return Ok(call(&self.conn.ldap));
        };
        let mut thrown: Option<Unwind> = None;
        let mut handler = |url: &[u8]| {
            if thrown.is_some() {
                return ldap::OTHER;
            }
            let open = self.object.internal::<LinkState>().is_some_and(|link| link.borrow().is_some());
            if !open {
                thrown = Some(interp.error("LDAP connection has already been closed"));
                return ldap::OTHER;
            }
            let given = vec![Value::Object(self.object.clone()), Value::str(url)];
            match interp.call_value(&function, given) {
                Ok(code) => blitz_runtime::convert::to_int(&code) as i32,
                Err(unwind) => {
                    thrown = Some(unwind);
                    ldap::OTHER
                }
            }
        };
        let result = ldap::with_rebind(&mut handler, || call(&self.conn.ldap));
        match thrown {
            Some(unwind) => Err(unwind),
            None => Ok(result),
        }
    }
}

fn link_of(interp: &Interp, value: &Value) -> Result<Option<Link>> {
    let Value::Object(object) = value else {
        return Ok(None);
    };
    let Some(state) = object.internal::<LinkState>() else {
        return Ok(None);
    };
    let conn = state.borrow().clone();
    match conn {
        Some(conn) => Ok(Some(Link { object: object.clone(), conn })),
        None => Err(interp.error("LDAP connection has already been closed")),
    }
}

/// The open link of an argument that the signature says is one.
fn link(interp: &Interp, args: &Args, index: usize) -> Result<Link> {
    link_of(interp, &args.get(index))?.ok_or_else(|| interp.error("LDAP connection has already been closed"))
}

/// Warns "function(): text".
fn warn(interp: &Interp, args: &Args, text: impl AsRef<[u8]>) -> Result<()> {
    interp.warning([args.function.name.as_bytes(), b"(): ", text.as_ref()].concat())
}

/// Warns "function(): what: the library's words".
fn warn_code(interp: &Interp, args: &Args, what: &str, code: i32) -> Result<()> {
    warn(interp, args, [what.as_bytes(), b": ", &ldap::error_string(code)].concat())
}

/// Warns "function(): what: the library's words (code)".
fn warn_numbered(interp: &Interp, args: &Args, what: &[u8], code: i32) -> Result<()> {
    let number = format!(" ({code})");
    warn(interp, args, [what, b": ", &ldap::error_string(code), number.as_bytes()].concat())
}

/// A string parameter that may not contain NUL.
fn path(interp: &Interp, args: &Args, index: usize) -> Result<Rc<Vec<u8>>> {
    let value = args.str(index);
    let name = args.function.params.get(index).map_or("", |p| p.name.as_str());
    check_path(interp, &args.function.name, index as u32 + 1, name, &value)?;
    Ok(value)
}

fn optional_path(interp: &Interp, args: &Args, index: usize) -> Result<Option<Rc<Vec<u8>>>> {
    args.non_null(index).map(|_| path(interp, args, index)).transpose()
}

fn slice(value: &Option<Rc<Vec<u8>>>) -> Option<&[u8]> {
    value.as_ref().map(|v| v.as_slice())
}

fn string_or_false(value: Option<Vec<u8>>) -> Value {
    value.map_or(Value::Bool(false), Value::str)
}

fn connect(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.len() == 2 {
        interp.deprecated("Usage of ldap_connect with two arguments is deprecated")?;
    }
    let state = interp.state::<State>();
    let limit = interp.ini.get_int("ldap.max_links");
    if limit != -1 && state.open.get() >= limit {
        warn(interp, args, format!("Too many open links ({})", state.open.get()))?;
        return Ok(Value::Bool(false));
    }
    let mut url = args.non_null(0).map(|_| args.str(0).to_vec());
    let port = args.int_or(1, 389);
    if let Some(host) = url.as_mut().filter(|host| !ldap::is_url(host)) {
        if !(1..=65535).contains(&port) {
            return Err(interp.argument_value_error(args, 1, "must be between 1 and 65535"));
        }
        *host = [b"ldap://".as_slice(), host, format!(":{port}").as_bytes()].concat();
    }
    if !state.tls_current.get() && url.as_ref().is_some_and(|url| url.starts_with(b"ldaps:")) {
        if !ldap::renew_global_tls() {
            warn(interp, args, "Could not create new security context")?;
            return Ok(Value::Bool(false));
        }
        state.tls_current.set(true);
    }
    let session = match ldap::Connection::open(url.as_deref()) {
        Ok(session) => session,
        Err(code) => {
            warn_code(interp, args, "Could not create session handle", code)?;
            return Ok(Value::Bool(false));
        }
    };
    state.open.set(state.open.get() + 1);
    let conn = Rc::new(Conn { ldap: session, rebind: RefCell::default(), open: state.open.clone() });
    let object = interp.new_internal_object(b"LDAP\\Connection")?;
    object.set_internal(Rc::new(LinkState::new(Some(conn))));
    Ok(Value::Object(object))
}

fn unbind(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    if let Some(state) = link.object.internal::<LinkState>() {
        let old = state.borrow_mut().take();
        drop(old);
    }
    Ok(Value::Bool(true))
}

fn bind(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let dn = optional_path(interp, args, 1)?;
    let password = optional_path(interp, args, 2)?;
    let code = link.run(interp, |session| session.bind(slice(&dn), slice(&password)))?;
    if code != ldap::SUCCESS {
        warn_code(interp, args, "Unable to bind to server", code)?;
    }
    Ok(Value::Bool(code == ldap::SUCCESS))
}

fn bind_ext(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let dn = optional_path(interp, args, 1)?;
    let password = optional_path(interp, args, 2)?;
    let Ok(controls) = controls::argument(interp, args, 3, &link.conn.ldap)? else {
        return Ok(Value::Bool(false));
    };
    let sent = link.run(interp, |session| session.start_bind(slice(&dn), slice(&password), controls.as_deref()))?;
    match sent {
        Ok(id) => write::answer(interp, args, &link, id, "Bind operation failed"),
        Err(code) => {
            warn_numbered(interp, args, b"Unable to bind to server", code)?;
            Ok(Value::Bool(false))
        }
    }
}

fn sasl_bind(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let mut given: [Option<Rc<Vec<u8>>>; 7] = Default::default();
    for (index, value) in given.iter_mut().enumerate() {
        *value = optional_path(interp, args, index + 1)?;
    }
    let [dn, password, mechanism, realm, authentication_id, authorization_id, properties] = &given;
    let sasl = ldap::Sasl {
        dn: slice(dn),
        password: slice(password),
        mechanism: slice(mechanism),
        realm: slice(realm),
        authentication_id: slice(authentication_id),
        authorization_id: slice(authorization_id),
        properties: slice(properties),
    };
    let code = link.run(interp, |session| session.sasl_bind(&sasl))?;
    if code != ldap::SUCCESS {
        warn_code(interp, args, "Unable to bind to server", code)?;
    }
    Ok(Value::Bool(code == ldap::SUCCESS))
}

fn start_tls(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let state = interp.state::<State>();
    let renew = !state.tls_current.get();
    let code = link.run(interp, |session| session.start_tls(renew))?;
    if code != ldap::SUCCESS {
        warn_code(interp, args, "Unable to start TLS", code)?;
        return Ok(Value::Bool(false));
    }
    state.tls_current.set(true);
    Ok(Value::Bool(true))
}

fn set_rebind_proc(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let callback = args.non_null(1);
    link.conn.ldap.set_rebind(callback.is_some());
    let old = link.conn.rebind.replace(callback);
    drop(old);
    Ok(Value::Bool(true))
}
