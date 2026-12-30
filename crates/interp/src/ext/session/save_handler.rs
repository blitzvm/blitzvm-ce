//! `session_set_save_handler` and the class `SessionHandler`, which passes a
//! user handler's calls on to the handler it replaced.
//
// A close port of `ext/session/mod_user_class.c` and of parts of
// `session.c` of php-src 8.6, Copyright (c) The PHP Group and Contributors,
// Modified BSD License (see THIRD_PARTY_NOTICES.md). Authors: Arpad Ray,
// Sascha Schumann and others.

use super::user::{self};
use super::{headers_sent, warn, warn_sent, Module, Session};
use crate::builtin::{callback_reason, declared, Args, Builtin, Handler, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Str, Value};
use indexmap::IndexMap;
use std::rc::Rc;

const SET: &str = "session_set_save_handler()";

pub(super) fn register(table: &mut Table) {
    table.add("session_set_save_handler", set_save_handler);
    table.add("session_register_shutdown", register_shutdown);
}

fn can_change(interp: &Interp) -> Result<bool> {
    let session = interp.state::<Session>();
    if session.active.get() {
        session.already_started(interp, SET, "Session save handler cannot be changed when a session is active", false)?;
        return Ok(false);
    }
    if headers_sent(interp) {
        warn_sent(interp, SET, "Session save handler cannot be changed after headers have already been sent")?;
        return Ok(false);
    }
    Ok(true)
}

/// Makes `user` the save handler, keeping the one before for `SessionHandler`.
fn use_user_module(interp: &Interp) {
    let session = interp.state::<Session>();
    let module = session.module(interp);
    if module != Some(Module::User) {
        session.default_module.set(module);
        interp.ini.set("session.save_handler", Module::User.name().into());
    }
}

/// Takes the function that `session_set_save_handler` left to run at the end
/// out of the shutdown functions.
fn remove_shutdown_entry(interp: &Interp) {
    if let Some(index) = interp.state::<Session>().shutdown_entry.take()
        && let Some(entry) = interp.shutdown_functions.borrow_mut().get_mut(index)
    {
        entry.0 = Value::Null;
    }
}

fn set_save_handler(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.len() <= 2 {
        return set_object(interp, args);
    }
    interp.deprecated(format!(
        "{SET}: Providing individual callbacks instead of an object implementing SessionHandlerInterface is deprecated"
    ))?;
    if args.len() < 6 {
        return Err(interp.argument_count_error(format!("{SET} expects at least 6 arguments, {} given", args.len())));
    }
    const NAMES: [&str; 9] =
        ["open", "close", "read", "write", "destroy", "gc", "create_sid", "validate_sid", "update_timestamp"];
    for (index, name) in NAMES.into_iter().enumerate().take(args.len()) {
        let value = args.get(index);
        let optional = index >= user::CREATE_SID;
        if optional && value.is_null() {
            continue;
        }
        if let Err(reason) = interp.resolve_callable(&value)? {
            return Err(interp.type_error(format!(
                "{SET}: Argument #{} (${name}) must be a valid callback{}, {}",
                index + 1,
                if optional { " or null" } else { "" },
                callback_reason(&value, &reason)
            )));
        }
    }
    if !can_change(interp)? {
        return Ok(Value::Bool(false));
    }
    remove_shutdown_entry(interp);
    use_user_module(interp);
    let session = interp.state::<Session>();
    let mut handlers: [Option<Value>; 9] = Default::default();
    for (index, handler) in handlers.iter_mut().enumerate() {
        // The optional ones stay as they were if not given.
        *handler = args
            .non_null(index)
            .or_else(|| (index >= user::CREATE_SID && session.user.has(index)).then(|| session.user.get(index)));
    }
    session.user.set(handlers);
    Ok(Value::Bool(true))
}

fn set_object(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(0);
    let object = match &value {
        Value::Object(object) if interp.instance_of_name(object.class_id(), b"SessionHandlerInterface") => object.clone(),
        other => {
            let given = match other {
                Value::Object(object) => interp.class_of(object).name_str(),
                _ => other.type_name(),
            };
            return Err(interp.type_error(format!(
                "{SET}: Argument #1 ($open) must be of type SessionHandlerInterface, {given} given"
            )));
        }
    };
    let register = args.len() < 2 || args.bool(1);
    if !can_change(interp)? {
        return Ok(Value::Bool(false));
    }
    let class = interp.class_of(&object);
    let method = |name: &str| Some(Value::array(Array::from_values([value.clone(), Value::from(name)])));
    let has = |name: &[u8]| class.method(name).is_some();

    let mut handlers: [Option<Value>; 9] = Default::default();
    for (handler, name) in handlers.iter_mut().zip(["open", "close", "read", "write", "destroy", "gc"]) {
        *handler = method(name);
    }
    if interp.instance_of_name(class.id, b"SessionIdInterface") || has(b"create_sid") {
        handlers[user::CREATE_SID] = method("create_sid");
    } else {
        interp.deprecated(format!(
            "{SET}: Providing an object to argument #1 ($sessionhandler) which does not have the create_sid() method defined is deprecated"
        ))?;
    }
    if interp.instance_of_name(class.id, b"SessionUpdateTimestampHandlerInterface") {
        handlers[user::VALIDATE_SID] = method("validateId");
        handlers[user::UPDATE_TIMESTAMP] = method("updateTimestamp");
    } else {
        if has(b"validateid") {
            handlers[user::VALIDATE_SID] = method("validateId");
        } else {
            interp.deprecated(format!(
                "{SET}: Providing an object to argument #1 ($sessionhandler) which does not have the validateId() method defined is deprecated"
            ))?;
        }
        if has(b"updatetimestamp") {
            handlers[user::UPDATE_TIMESTAMP] = method("updateTimestamp");
        }
    }
    let session = interp.state::<Session>();
    session.user.set(handlers);

    if !register {
        remove_shutdown_entry(interp);
    } else if session.shutdown_entry.get().is_none() {
        let mut functions = interp.shutdown_functions.borrow_mut();
        session.shutdown_entry.set(Some(functions.len()));
        functions.push((Value::from("session_register_shutdown"), Vec::new()));
    }
    if !session.active.get() {
        use_user_module(interp);
    }
    Ok(Value::Bool(true))
}

/// Puts `session_write_close` after the shutdown functions registered so far,
/// which still find the session open.
fn register_shutdown(interp: &Interp, _args: &mut Args) -> Result<Value> {
    interp.shutdown_functions.borrow_mut().push((Value::from("session_write_close"), Vec::new()));
    Ok(Value::Null)
}

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let methods: [(&str, Handler); 8] = [
        ("open", handler_open),
        ("close", handler_close),
        ("read", handler_read),
        ("write", handler_write),
        ("destroy", handler_destroy),
        ("gc", handler_gc),
        ("create_sid", handler_create_sid),
        ("validateId", handler_validate_id),
    ];
    for (name, handler) in methods {
        let full = format!("SessionHandler::{name}");
        table.insert(full.clone(), Rc::new(declared(&full, handler)));
    }
}

/// The handler below, if a session is active.
fn below(interp: &Interp) -> Result<Module> {
    let session = interp.state::<Session>();
    if !session.active.get() {
        return Err(interp.error("Session is not active"));
    }
    match session.default_module.get() {
        Some(module) => Ok(module),
        None => Err(interp.error("Cannot call default session handler")),
    }
}

/// The handler below, if `SessionHandler::open` has opened it.
fn opened_below(interp: &Interp, at: &str) -> Result<Option<Module>> {
    let module = below(interp)?;
    if interp.state::<Session>().user.parent_open.get() {
        return Ok(Some(module));
    }
    warn(interp, at, "Parent session handler is not open")?;
    Ok(None)
}

fn handler_open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let module = below(interp)?;
    let opened = super::open(interp, module, "SessionHandler::open()", &args.str(0), &args.str(1));
    if opened.is_err() {
        interp.state::<Session>().active.set(false);
    }
    let opened = opened?;
    if opened {
        interp.state::<Session>().user.parent_open.set(true);
    }
    Ok(Value::Bool(opened))
}

fn handler_close(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let at = "SessionHandler::close()";
    let Some(module) = opened_below(interp, at)? else {
        return Ok(Value::Bool(false));
    };
    interp.state::<Session>().user.parent_open.set(false);
    Ok(Value::Bool(super::close(interp, module, at)?))
}

fn handler_read(interp: &Interp, args: &mut Args) -> Result<Value> {
    let at = "SessionHandler::read()";
    let Some(module) = opened_below(interp, at)? else {
        return Ok(Value::Bool(false));
    };
    Ok(super::read(interp, module, at, &args.str(0))?.map_or(Value::Bool(false), Value::String))
}

fn handler_write(interp: &Interp, args: &mut Args) -> Result<Value> {
    let at = "SessionHandler::write()";
    let Some(module) = opened_below(interp, at)? else {
        return Ok(Value::Bool(false));
    };
    let (id, data): (Str, Str) = (args.str(0), args.str(1));
    Ok(Value::Bool(super::write(interp, module, at, &id, &data)?))
}

fn handler_destroy(interp: &Interp, args: &mut Args) -> Result<Value> {
    let at = "SessionHandler::destroy()";
    let Some(module) = opened_below(interp, at)? else {
        return Ok(Value::Bool(false));
    };
    Ok(Value::Bool(super::destroy(interp, module, at, &args.str(0))?))
}

fn handler_gc(interp: &Interp, args: &mut Args) -> Result<Value> {
    let at = "SessionHandler::gc()";
    let Some(module) = opened_below(interp, at)? else {
        return Ok(Value::Bool(false));
    };
    let removed = super::collect(interp, module, at, args.int(0))?;
    Ok(if removed < 0 { Value::Bool(false) } else { Value::Int(removed) })
}

fn handler_create_sid(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let at = "SessionHandler::create_sid()";
    let module = below(interp)?;
    if !interp.state::<Session>().user.parent_open.get() {
        warn(interp, at, "Parent session handler is not open, defaulting to session_create_id()")?;
        return Ok(Value::String(super::random_id(interp)));
    }
    match super::create_sid(interp, module, at)? {
        Some(id) => Ok(Value::String(id)),
        None => Err(interp.error("Failed to create session ID")),
    }
}

fn handler_validate_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    let at = "SessionHandler::validateId()";
    let module = below(interp)?;
    if !interp.state::<Session>().user.parent_open.get() {
        warn(interp, at, "Parent session handler is not open, ignoring ID validation")?;
        return Ok(Value::Bool(true));
    }
    Ok(Value::Bool(super::validate_sid(interp, module, at, &args.str(0))?))
}
