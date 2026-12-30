//! The `session_*` functions, apart from those about save handler objects.
//
// A close port of the functions in `ext/session/session.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Sascha Schumann, Andrei Zmievski and
// others.

use super::files::valid_id;
use super::headers;
use super::{headers_sent, serializers, settings, user, warn, warn_sent, Module, Session};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{numeric, Array, Str, Value};

pub(super) fn register(table: &mut Table) {
    table.add("session_abort", abort);
    table.add("session_cache_expire", cache_expire);
    table.add("session_cache_limiter", cache_limiter);
    table.add("session_create_id", create_id);
    table.add("session_decode", decode);
    table.add("session_destroy", destroy);
    table.add("session_encode", encode);
    table.add("session_gc", gc);
    table.add("session_get_cookie_params", get_cookie_params);
    table.add("session_id", id);
    table.add("session_module_name", module_name);
    table.add("session_name", name);
    table.add("session_regenerate_id", regenerate_id);
    table.add("session_reset", reset);
    table.add("session_save_path", save_path);
    table.add("session_set_cookie_params", set_cookie_params);
    table.add("session_start", start);
    table.add("session_status", status);
    table.add("session_unset", unset);
    table.add("session_write_close", write_close);
    table.alias("session_commit", "session_write_close");
}

fn text(interp: &Interp, name: &str) -> Value {
    Value::str(interp.ini.get(name).unwrap_or_default())
}

/// Whether a setting of the session may still be changed; warns if not.
fn may_change(interp: &Interp, at: &str, what: &str, cookies_matter: bool) -> Result<bool> {
    let session = interp.state::<Session>();
    if session.active.get() {
        let message = format!("Session {what} cannot be changed when a session is active");
        session.already_started(interp, at, &message, false)?;
        return Ok(false);
    }
    if headers_sent(interp) && (!cookies_matter || interp.ini.get_bool("session.use_cookies")) {
        warn_sent(interp, at, &format!("Session {what} cannot be changed after headers have already been sent"))?;
        return Ok(false);
    }
    Ok(true)
}

/// The shape of `session_name` and its kind: returns the old value and sets the
/// new one, if given.
fn setting(interp: &Interp, args: &Args, at: &str, what: &str, name: &str) -> Result<Value> {
    let new = args.non_null(0).map(|_| args.str(0));
    if let Some(new) = &new {
        if new.contains(&0) {
            let function = at.trim_end_matches("()");
            let parameter = &args.function.params[0].name;
            return Err(interp.value_error(format!(
                "{function}(): Argument #1 (${parameter}) must not contain any null bytes"
            )));
        }
        if !may_change(interp, at, what, false)? {
            return Ok(Value::Bool(false));
        }
    }
    let old = text(interp, name);
    if let Some(new) = new {
        settings::alter(interp, at, name, &new)?;
    }
    Ok(old)
}

fn name(interp: &Interp, args: &mut Args) -> Result<Value> {
    setting(interp, args, "session_name()", "name", "session.name")
}

fn save_path(interp: &Interp, args: &mut Args) -> Result<Value> {
    setting(interp, args, "session_save_path()", "save path", "session.save_path")
}

fn cache_limiter(interp: &Interp, args: &mut Args) -> Result<Value> {
    let at = "session_cache_limiter()";
    let new = args.non_null(0).map(|_| args.str(0));
    if new.is_some() && !may_change(interp, at, "cache limiter", false)? {
        return Ok(Value::Bool(false));
    }
    let old = text(interp, "session.cache_limiter");
    if let Some(new) = new {
        settings::alter(interp, at, "session.cache_limiter", &new)?;
    }
    Ok(old)
}

fn cache_expire(interp: &Interp, args: &mut Args) -> Result<Value> {
    let at = "session_cache_expire()";
    let new = args.non_null(0).map(|_| args.int(0));
    let session = interp.state::<Session>();
    let old = interp.ini.get_int("session.cache_expire");
    if new.is_some() && session.active.get() {
        session.already_started(interp, at, "Session cache expiration cannot be changed when a session is active", false)?;
        return Ok(Value::Int(old));
    }
    if new.is_some() && headers_sent(interp) {
        warn_sent(interp, at, "Session cache expiration cannot be changed after headers have already been sent")?;
        return Ok(Value::Bool(false));
    }
    if let Some(new) = new {
        settings::alter(interp, at, "session.cache_expire", new.to_string().as_bytes())?;
    }
    Ok(Value::Int(old))
}

fn module_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let at = "session_module_name()";
    let new = args.non_null(0).map(|_| args.str(0));
    if new.as_ref().is_some_and(|new| new.contains(&0)) {
        return Err(interp.value_error("session_module_name(): Argument #1 ($module) must not contain any null bytes"));
    }
    if new.is_some() && !may_change(interp, at, "save handler module", false)? {
        return Ok(Value::Bool(false));
    }
    let session = interp.state::<Session>();
    let current = session.module(interp);
    let old = Value::from(current.map_or("", Module::name));
    let Some(new) = new else { return Ok(old) };
    if new.eq_ignore_ascii_case(b"user") {
        return Err(interp.value_error("session_module_name(): Argument #1 ($module) must not be \"user\""));
    }
    if Module::named(&new).is_none() {
        let new = String::from_utf8_lossy(&new);
        warn(interp, at, format!("Session handler module \"{new}\" cannot be found"))?;
        return Ok(Value::Bool(false));
    }
    if let Some(module) = current.filter(|_| session.opened()) {
        super::close(interp, module, at)?;
    }
    settings::alter(interp, at, "session.save_handler", &new)?;
    Ok(old)
}

fn id(interp: &Interp, args: &mut Args) -> Result<Value> {
    let new = args.non_null(0).map(|_| args.str(0));
    if new.is_some() && !may_change(interp, "session_id()", "ID", true)? {
        return Ok(Value::Bool(false));
    }
    let session = interp.state::<Session>();
    let old = session.id_text();
    // Only the part before a NUL byte is told.
    let shown = old.split(|&b| b == 0).next().unwrap_or_default().to_vec();
    if let Some(new) = new {
        *session.id.borrow_mut() = Some(new);
    }
    Ok(Value::str(shown))
}

fn set_cookie_params(interp: &Interp, args: &mut Args) -> Result<Value> {
    const AT: &str = "session_set_cookie_params()";
    let session = interp.state::<Session>();
    if !interp.ini.get_bool("session.use_cookies") {
        warn(interp, AT, "Session cookies cannot be used when session.use_cookies is disabled")?;
        return Ok(Value::Bool(false));
    }
    if session.active.get() {
        session.already_started(interp, AT, "Session cookie parameters cannot be changed when a session is active", false)?;
        return Ok(Value::Bool(false));
    }
    if headers_sent(interp) {
        warn_sent(interp, AT, "Session cookie parameters cannot be changed after headers have already been sent")?;
        return Ok(Value::Bool(false));
    }
    // In the order they are set.
    const SETTINGS: [&str; 7] = ["lifetime", "path", "domain", "secure", "partitioned", "httponly", "samesite"];
    let boolean = |value: &Value| Str::new(if blitz_runtime::convert::to_bool(value) { b"1".to_vec() } else { b"0".to_vec() });
    let mut new: [Option<Str>; 7] = Default::default();
    if let Value::Array(options) = args.get(0) {
        for (index, parameter) in ["path", "domain", "secure", "httponly"].into_iter().enumerate() {
            if args.non_null(index + 1).is_some() {
                return Err(interp.value_error(format!(
                    "session_set_cookie_params(): Argument #{} (${parameter}) must be null when argument #1 ($lifetime_or_options) is an array",
                    index + 2
                )));
            }
        }
        for (key, slot) in options.iter() {
            let Value::String(key) = key.to_value() else {
                warn(interp, AT, "Argument #1 ($lifetime_or_options) cannot contain numeric keys")?;
                continue;
            };
            let value = slot.get();
            match SETTINGS.iter().position(|known| known.as_bytes().eq_ignore_ascii_case(&key)) {
                Some(index @ (3..=5)) => new[index] = Some(boolean(&value)),
                Some(index) => new[index] = Some(interp.to_string(&value)?),
                None => {
                    let key = String::from_utf8_lossy(&key);
                    warn(interp, AT, format!("Argument #1 ($lifetime_or_options) contains an unrecognized key \"{key}\""))?;
                }
            }
        }
        if new.iter().all(Option::is_none) {
            return Err(interp.value_error(
                "session_set_cookie_params(): Argument #1 ($lifetime_or_options) must contain at least 1 valid key",
            ));
        }
    } else {
        new[0] = Some(Str::new(args.int(0).to_string().into_bytes()));
        for (index, argument) in [(1, 1), (2, 2)] {
            new[index] = args.non_null(argument).map(|_| args.str(argument));
        }
        for (index, argument) in [(3, 3), (5, 4)] {
            new[index] = args.non_null(argument).map(|value| boolean(&value));
        }
    }
    for (setting, value) in SETTINGS.iter().zip(new) {
        if let Some(value) = value
            && !settings::alter(interp, AT, &format!("session.cookie_{setting}"), &value)?
        {
            return Ok(Value::Bool(false));
        }
    }
    Ok(Value::Bool(true))
}

fn get_cookie_params(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let flag = |name: &str| Value::Bool(interp.ini.get_bool(name));
    let mut params = Array::new();
    params.set_str("lifetime", interp.ini.get_int("session.cookie_lifetime"));
    params.set_str("path", text(interp, "session.cookie_path"));
    params.set_str("domain", text(interp, "session.cookie_domain"));
    params.set_str("secure", flag("session.cookie_secure"));
    params.set_str("partitioned", flag("session.cookie_partitioned"));
    params.set_str("httponly", flag("session.cookie_httponly"));
    params.set_str("samesite", text(interp, "session.cookie_samesite"));
    Ok(Value::array(params))
}

fn start(interp: &Interp, args: &mut Args) -> Result<Value> {
    const AT: &str = "session_start()";
    let session = interp.state::<Session>();
    if session.active.get() {
        session.already_started(interp, AT, "Ignoring session_start() because a session is already active", true)?;
        return Ok(Value::Bool(true));
    }
    if interp.ini.get_bool("session.use_cookies") && headers_sent(interp) {
        warn_sent(interp, AT, "Session cannot be started after headers have already been sent")?;
        return Ok(Value::Bool(false));
    }
    let mut read_and_close = false;
    for (key, slot) in args.array(0).iter() {
        let Value::String(key) = key.to_value() else {
            return Err(interp.value_error("session_start(): Argument #1 ($options) must be of type array with keys as string"));
        };
        let value = slot.get();
        let name = String::from_utf8_lossy(&key).into_owned();
        if !matches!(value, Value::String(_) | Value::Bool(_) | Value::Int(_)) {
            let given = match &value {
                Value::Object(object) => interp.class_of(object).name_str(),
                _ => value.type_name(),
            };
            return Err(interp.type_error(format!(
                "session_start(): Option \"{name}\" must be of type string|int|bool, {given} given"
            )));
        }
        if name == "read_and_close" {
            let number = match &value {
                Value::String(written) => match numeric::parse(written) {
                    Some(numeric::Number::Int(number)) => number,
                    _ => {
                        let written = String::from_utf8_lossy(written);
                        return Err(interp.type_error(format!(
                            "session_start(): Option \"{name}\" value must be of type compatible with int, \"{written}\" given"
                        )));
                    }
                },
                other => blitz_runtime::convert::to_int(other),
            };
            read_and_close = number > 0;
        } else {
            let value = interp.to_string(&value)?;
            if !settings::set_option(interp, AT, &format!("session.{name}"), &value)? {
                warn(interp, AT, format!("Setting option \"{name}\" failed"))?;
            }
        }
    }

    super::start(interp, AT)?;
    if !session.active.get() {
        if session.array().is_some() {
            let old = session.vars().replace(Value::array(Array::new()));
            drop(old);
        }
        return Ok(Value::Bool(false));
    }
    if read_and_close {
        super::flush(interp, AT, false)?;
    }
    Ok(Value::Bool(true))
}

fn status(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(interp.state::<Session>().status(interp)))
}

fn destroy(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(super::destroy_session(interp, "session_destroy()")?))
}

fn unset(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let session = interp.state::<Session>();
    if !session.active.get() {
        return Ok(Value::Bool(false));
    }
    if session.array().is_some() {
        let old = session.vars().replace(Value::array(Array::new()));
        drop(old);
    }
    Ok(Value::Bool(true))
}

fn gc(interp: &Interp, _args: &mut Args) -> Result<Value> {
    const AT: &str = "session_gc()";
    if !interp.state::<Session>().active.get() {
        warn(interp, AT, "Session cannot be garbage collected when there is no active session")?;
        return Ok(Value::Bool(false));
    }
    let removed = super::gc(interp, AT, true)?;
    Ok(if removed < 0 { Value::Bool(false) } else { Value::Int(removed) })
}

fn write_close(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(super::flush(interp, "session_write_close()", true)?))
}

fn abort(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(super::abort(interp, "session_abort()")?))
}

fn reset(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let active = interp.state::<Session>().active.get();
    Ok(Value::Bool(active && super::initialize(interp, "session_reset()")?))
}

fn encode(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(serializers::encode(interp, "session_encode()")?.map_or(Value::Bool(false), Value::str))
}

fn decode(interp: &Interp, args: &mut Args) -> Result<Value> {
    const AT: &str = "session_decode()";
    if !interp.state::<Session>().active.get() {
        warn(interp, AT, "Session data cannot be decoded when there is no active session")?;
        return Ok(Value::Bool(false));
    }
    Ok(Value::Bool(serializers::decode(interp, AT, &args.str(0))?))
}

fn create_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    const AT: &str = "session_create_id()";
    let prefix = args.str(0);
    if prefix.contains(&0) {
        return Err(interp.value_error("session_create_id(): Argument #1 ($prefix) must not contain any null bytes"));
    }
    if !prefix.is_empty() {
        if prefix.len() > 256 {
            return Err(interp.value_error("session_create_id(): Argument #1 ($prefix) cannot be longer than 256 characters"));
        }
        if !valid_id(&prefix) {
            warn(interp, AT, "Prefix cannot contain special characters. Only the A-Z, a-z, 0-9, \"-\", and \",\" characters are allowed")?;
            return Ok(Value::Bool(false));
        }
    }
    let session = interp.state::<Session>();
    let module = session.module(interp).filter(|_| session.active.get() && !session.user.in_handler.get());
    let new = match module {
        Some(module) => {
            let mut chosen = None;
            for _ in 0..3 {
                let Some(id) = super::create_sid(interp, module, AT)? else {
                    break;
                };
                let can_check = module != Module::User || session.user.has(user::VALIDATE_SID);
                if can_check && super::validate_sid(interp, module, AT, &id)? {
                    continue;
                }
                chosen = Some(id);
                break;
            }
            chosen
        }
        None => Some(super::random_id(interp)),
    };
    let Some(new) = new else {
        warn(interp, AT, "Failed to create new ID")?;
        return Ok(Value::Bool(false));
    };
    Ok(Value::str([prefix.as_slice(), &new].concat()))
}

fn regenerate_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    const AT: &str = "session_regenerate_id()";
    let session = interp.state::<Session>();
    if !session.active.get() {
        session.already_started(interp, AT, "Session ID cannot be regenerated when there is no active session", false)?;
        return Ok(Value::Bool(false));
    }
    if headers_sent(interp) {
        warn_sent(interp, AT, "Session ID cannot be regenerated after headers have already been sent")?;
        return Ok(Value::Bool(false));
    }
    let regenerated = replace_id(interp, args.bool(0));
    if regenerated.is_err() {
        session.active.set(false);
    }
    Ok(Value::Bool(regenerated?))
}

fn replace_id(interp: &Interp, delete_old: bool) -> Result<bool> {
    const AT: &str = "session_regenerate_id()";
    let session = interp.state::<Session>();
    let Some(module) = session.module(interp) else {
        return Ok(false);
    };
    let failed = |what: &str| format!("{what}: {} (path: {})", module.name(), session.save_path(interp));
    let id = session.id_text();
    // The old data is deleted, or written under the old identifier.
    let failure = if delete_old {
        (!super::destroy(interp, module, AT, &id)?).then(|| Some(failed("Session object destruction failed. ID")))
    } else {
        match serializers::encode(interp, AT)? {
            Some(data) => (!super::write(interp, module, AT, &id, &Str::new(data))?)
                .then(|| Some(failed("Session write failed. ID"))),
            None => Some(None),
        }
    };
    super::close(interp, module, AT)?;
    if let Some(message) = failure {
        session.active.set(false);
        if let Some(message) = message {
            warn(interp, AT, message)?;
        }
        return Ok(false);
    }
    if !session.active.get() {
        warn(interp, AT, "Session ID cannot be regenerated because the save handler closed the session")?;
        return Ok(false);
    }

    session.read.borrow_mut().take();
    session.id.borrow_mut().take();
    let path = interp.ini.get("session.save_path").unwrap_or_default();
    let name = interp.ini.get("session.name").unwrap_or_default();
    if !super::open(interp, module, AT, &path, &name)? {
        return Err(interp.error(failed("Failed to open session")));
    }
    let Some(mut id) = super::create_sid(interp, module, AT)? else {
        return Err(interp.error(failed("Failed to create new session ID")));
    };
    let can_check = module != Module::User || session.user.has(user::VALIDATE_SID);
    if interp.ini.get_bool("session.use_strict_mode") && can_check {
        for _ in 0..3 {
            if !super::validate_sid(interp, module, AT, &id)? {
                break;
            }
            let Some(other) = super::create_sid(interp, module, AT)? else {
                super::close(interp, module, AT)?;
                return Err(interp.error(failed("Failed to create session ID by collision")));
            };
            id = other;
        }
    }
    *session.id.borrow_mut() = Some(id);
    // The handler expects the new session to be read.
    if super::read(interp, module, AT, &session.id_text())?.is_none() {
        super::close(interp, module, AT)?;
        return Err(interp.error(failed("Failed to create(read) session ID")));
    }
    if interp.ini.get_bool("session.use_cookies") {
        session.send_cookie.set(true);
    }
    headers::reset_id(interp, AT)
}
