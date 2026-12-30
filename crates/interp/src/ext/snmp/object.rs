//! The methods of `SNMP`. Its settings are its declared properties; the
//! session and the last error are kept beside them.
//!
//! Follows `ext/snmp/snmp.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::query::{self, Command};
use super::session::{self, Given, Wanted};
use super::{Globals, case_name, without_nul};
use crate::builtin::{Args, Builtin, declared};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_netsnmp::{OutputOptions, Settings, VERSION_1, VERSION_2C, VERSION_3};
use blitz_runtime::{Array, Object, Value};
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Default)]
pub struct State {
    pub settings: RefCell<Option<Settings>>,
    pub errno: Cell<i64>,
    pub error: RefCell<Vec<u8>>,
    string_output_format: Cell<i32>,
}

pub fn state(object: &Object) -> Rc<State> {
    object.internal::<State>().unwrap_or_else(|| {
        let state = Rc::new(State::default());
        object.set_internal(state.clone());
        state
    })
}

pub fn this(interp: &Interp, args: &Args) -> Result<Object> {
    crate::ext::dom::this_object(interp, args)
}

/// A property that holds a number, a truth value or null.
pub fn int(object: &Object, name: &str) -> i64 {
    object.props.borrow().get_str(name).map_or(0, |value| blitz_runtime::convert::to_int(&value))
}

fn set(object: &Object, name: &str, value: Value) {
    object.props.borrow_mut().set_str(name, value);
}

/// An `SNMPException`, whose code is the kind of the failure.
pub fn exception(interp: &Interp, kind: i64, message: &[u8]) -> Unwind {
    let thrown = interp.throw_new("SNMPException", message);
    if let Unwind::Throw(object) = &thrown {
        interp.set_throwable_property(object, "code", Value::Int(kind));
    }
    thrown
}

/// The options a request of this object prints with.
pub fn output_options(object: &Object, state: &State) -> OutputOptions {
    OutputOptions {
        quick_print: int(object, "quick_print") != 0,
        enum_print: int(object, "enum_print") != 0,
        numeric_index: int(object, "numeric_index") != 0,
        numeric_timeticks: int(object, "numeric_timeticks") != 0,
        extended_index: int(object, "extended_index") != 0,
        dont_print_units: int(object, "dont_print_units") != 0,
        escape_quotes: int(object, "escape_quotes") != 0,
        print_hex_text: int(object, "print_hex_text") != 0,
        string_output_format: state.string_output_format.get(),
        oid_output_format: int(object, "oid_output_format") as i32,
    }
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let this = this(interp, args)?;
    let version = args.int(0);
    let hostname = without_nul(interp, args, 1)?;
    let community = without_nul(interp, args, 2)?;
    if ![VERSION_1, VERSION_2C, VERSION_3].contains(&version) {
        return Err(interp.argument_value_error(args, 0, "must be a valid SNMP protocol version"));
    }
    let state = state(&this);
    state.settings.replace(None);
    let wanted = Wanted {
        version,
        hostname: &hostname,
        community: &community,
        timeout: args.int_or(3, -1),
        retries: args.int_or(4, -1),
        hostname_at: 1,
        timeout_at: 3,
    };
    let Some(settings) = session::open(interp, args, &wanted)? else { return Ok(Value::Null) };

    let mut info = Array::new();
    info.set_str("hostname", Value::str(settings.peername.to_bytes()));
    info.set_str("timeout", Value::Int(settings.timeout));
    info.set_str("retries", Value::Int(i64::from(settings.retries)));
    set(&this, "info", Value::array(info));
    state.settings.replace(Some(settings));

    let options = blitz_netsnmp::output_options();
    state.string_output_format.set(options.string_output_format);
    set(&this, "max_oids", Value::Null);
    set(&this, "valueretrieval", Value::Int(interp.state::<Globals>().valueretrieval.get()));
    set(&this, "quick_print", Value::Bool(options.quick_print));
    set(&this, "enum_print", Value::Bool(options.enum_print));
    set(&this, "numeric_index", Value::Bool(options.numeric_index));
    set(&this, "numeric_timeticks", Value::Bool(options.numeric_timeticks));
    set(&this, "extended_index", Value::Bool(options.extended_index));
    set(&this, "dont_print_units", Value::Bool(options.dont_print_units));
    set(&this, "escape_quotes", Value::Bool(options.escape_quotes));
    set(&this, "print_hex_text", Value::Bool(options.print_hex_text));
    set(&this, "oid_output_format", Value::Int(i64::from(options.oid_output_format)));
    set(&this, "oid_increasing_check", Value::Bool(true));
    set(&this, "exceptions_enabled", Value::Int(0));
    Ok(Value::Null)
}

fn close(interp: &Interp, args: &mut Args) -> Result<Value> {
    let this = this(interp, args)?;
    state(&this).settings.replace(None);
    set(&this, "info", Value::array(Array::new()));
    Ok(Value::Bool(true))
}

fn set_security(interp: &Interp, args: &mut Args) -> Result<Value> {
    let state = state(&this(interp, args)?);
    let Some(mut settings) = state.settings.borrow().clone() else {
        return Err(interp.error("Invalid or uninitialized SNMP object"));
    };
    let level = args.str(0);
    let [authentication, authentication_pass, privacy, privacy_pass, context_name, context_engine_id] =
        [1, 2, 3, 4, 5, 6].map(|at| (at < args.len()).then(|| args.str(at)));
    let given = Given {
        level: &level,
        authentication: authentication.as_ref().map(|s| s.as_slice()),
        authentication_pass: authentication_pass.as_ref().map(|s| s.as_slice()),
        privacy: privacy.as_ref().map(|s| s.as_slice()),
        privacy_pass: privacy_pass.as_ref().map(|s| s.as_slice()),
        context_name: context_name.as_ref().map(|s| s.as_slice()),
        context_engine_id: context_engine_id.as_ref().map(|s| s.as_slice()),
        authentication_at: 1,
        engine_id_at: 6,
    };
    // Sessions of versions 1 and 2c check the arguments and ignore them.
    let mut security = settings.security.clone().unwrap_or_else(|| blitz_netsnmp::Security {
        level: c"noAuthNoPriv".into(),
        authentication: None,
        privacy: None,
        context_name: None,
        context_engine_id: None,
    });
    let secured = session::secure(interp, args, &given, &mut security)?;
    if secured && settings.version == VERSION_3 {
        settings.security = Some(security);
        state.settings.replace(Some(settings));
    }
    Ok(Value::Bool(secured))
}

fn set_oid_output_format(interp: &Interp, args: &mut Args) -> Result<Value> {
    let this = this(interp, args)?;
    let format = super::options::oid_output_case(&case_name(&args.get(0)));
    set(&this, "oid_output_format", Value::Int(i64::from(format)));
    Ok(Value::Bool(true))
}

fn set_string_output_format(interp: &Interp, args: &mut Args) -> Result<Value> {
    let state = state(&this(interp, args)?);
    state.string_output_format.set(super::options::string_output_case(&case_name(&args.get(0))));
    Ok(Value::Bool(true))
}

fn get(interp: &Interp, args: &mut Args) -> Result<Value> {
    query::method(interp, args, Command::Get)
}

fn getnext(interp: &Interp, args: &mut Args) -> Result<Value> {
    query::method(interp, args, Command::GetNext)
}

fn walk(interp: &Interp, args: &mut Args) -> Result<Value> {
    query::method(interp, args, Command::Walk)
}

fn set_values(interp: &Interp, args: &mut Args) -> Result<Value> {
    query::method(interp, args, Command::Set)
}

fn get_errno(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(state(&this(interp, args)?).errno.get()))
}

fn get_error(interp: &Interp, args: &mut Args) -> Result<Value> {
    let state = state(&this(interp, args)?);
    let error = state.error.borrow().clone();
    Ok(Value::str(error))
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let mut add = |name: &str, handler| {
        let full = format!("SNMP::{name}");
        table.insert(full.clone(), Rc::new(declared(&full, handler)));
    };
    add("__construct", construct);
    add("close", close);
    add("setSecurity", set_security);
    add("setOidOutputFormat", set_oid_output_format);
    add("setStringOutputFormat", set_string_output_format);
    add("get", get);
    add("getnext", getnext);
    add("walk", walk);
    add("set", set_values);
    add("getErrno", get_errno);
    add("getError", get_error);
}
