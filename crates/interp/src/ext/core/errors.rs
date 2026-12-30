//! Error handling and reporting functions.

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::errors::*;
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

pub fn register(table: &mut Table) {
    table.add("error_reporting", error_reporting);
    table.add("set_error_handler", set_error_handler);
    table.add("restore_error_handler", restore_error_handler);
    table.add("set_exception_handler", set_exception_handler);
    table.add("restore_exception_handler", restore_exception_handler);
    table.add("trigger_error", trigger_error);
    table.alias("user_error", "trigger_error");
    table.add("error_get_last", error_get_last);
    table.add("error_clear_last", error_clear_last);
    table.add("error_log", error_log);
    table.add("get_error_handler", get_error_handler);
    table.add("get_exception_handler", get_exception_handler);
}

fn error_reporting(interp: &Interp, args: &mut Args) -> Result<Value> {
    let old = interp.errors.reporting.get();
    if let Some(level) = args.non_null(0) {
        let level = blitz_runtime::convert::to_int(&level);
        interp.errors.reporting.set(level);
        interp.ini.set("error_reporting", level.to_string().into_bytes());
    }
    Ok(Value::Int(old))
}

fn set_error_handler(interp: &Interp, args: &mut Args) -> Result<Value> {
    let previous = interp.errors.handlers.borrow().last().map_or(Value::Null, |(h, _)| h.clone());
    interp.errors.handlers.borrow_mut().push((args.get(0), args.int_or(1, E_ALL)));
    Ok(previous)
}

fn restore_error_handler(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let old = interp.errors.handlers.borrow_mut().pop();
    drop(old);
    Ok(Value::Bool(true))
}

fn get_error_handler(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(interp.errors.handlers.borrow().last().map_or(Value::Null, |(h, _)| h.clone()))
}

fn set_exception_handler(interp: &Interp, args: &mut Args) -> Result<Value> {
    let previous = interp.errors.exception_handlers.borrow().last().cloned().unwrap_or_default();
    interp.errors.exception_handlers.borrow_mut().push(args.get(0));
    Ok(previous)
}

fn restore_exception_handler(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let old = interp.errors.exception_handlers.borrow_mut().pop();
    drop(old);
    Ok(Value::Bool(true))
}

fn get_exception_handler(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(interp.errors.exception_handlers.borrow().last().cloned().unwrap_or_default())
}

fn trigger_error(interp: &Interp, args: &mut Args) -> Result<Value> {
    let message = args.str(0);
    let level = args.int_or(1, E_USER_NOTICE);
    if ![E_USER_ERROR, E_USER_WARNING, E_USER_NOTICE, E_USER_DEPRECATED].contains(&level) {
        return Err(interp.value_error(
            "trigger_error(): Argument #2 ($error_level) must be one of E_USER_ERROR, E_USER_WARNING, E_USER_NOTICE, or E_USER_DEPRECATED",
        ));
    }
    // The message is reported at the line of this call.
    if level == E_USER_ERROR {
        interp.deprecated("Passing E_USER_ERROR to trigger_error() is deprecated since 8.4, throw an exception or call exit with a string message instead")?;
        let (file, line) = interp.location();
        if !interp.call_error_handler(level, &message, &file, line)? {
            interp.report_fatal(E_USER_ERROR, &message);
            return Err(Unwind::Exit);
        }
        return Ok(Value::Bool(true));
    }
    interp.diagnose(level, &message)?;
    Ok(Value::Bool(true))
}

fn error_get_last(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let Some((level, message, file, line)) = interp.errors.last.borrow().clone() else {
        return Ok(Value::Null);
    };
    let mut array = Array::new();
    array.set_str("type", level);
    array.set_str("message", Value::String(message));
    array.set_str("file", Value::String(file));
    array.set_str("line", i64::from(line));
    if let Some(trace) = interp.errors.last_trace.borrow().clone() {
        array.set_str("trace", Value::array(trace));
    }
    Ok(Value::array(array))
}

fn error_clear_last(interp: &Interp, _args: &mut Args) -> Result<Value> {
    *interp.errors.last.borrow_mut() = None;
    interp.errors.last_trace.take();
    Ok(Value::Null)
}

fn error_log(interp: &Interp, args: &mut Args) -> Result<Value> {
    let message = args.str(0).to_vec();
    let kind = args.int_or(1, 0);
    if kind == 1 {
        let to = args.str(2);
        if to.is_empty() {
            return Ok(Value::Bool(false));
        }
        let headers = args.str(3);
        let mail = vec![Value::str(to.as_slice()), Value::from("PHP error_log message"), Value::str(message), Value::str(headers.as_slice())];
        return interp.call_value(&Value::from("mail"), mail);
    }
    if kind == 3 {
        use std::io::Write;
        let path = args.str(2);
        if path.is_empty() {
            return Err(interp.value_error("Path must not be empty"));
        }
        let Some(full) = basedir::checked(interp, "error_log", &path)? else {
            interp.warning("error_log(): Failed to open stream: Operation not permitted")?;
            return Ok(Value::Bool(false));
        };
        let mut options = std::fs::OpenOptions::new();
        options.append(true).create(true);
        let written = basedir::open(interp, &full, &mut options, false).and_then(|mut f| f.write_all(&message));
        return Ok(Value::Bool(written.is_ok()));
    }
    Ok(Value::Bool(interp.write_log(&message)?))
}
