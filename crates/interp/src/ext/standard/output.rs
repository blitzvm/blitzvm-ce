//! `ob_start` and its family, and `flush`.
//!
//! Follows `main/output.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::call::closure::{ClosureCode, ClosureData};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use crate::output::*;
use blitz_runtime::{Array, Value};

pub fn register(table: &mut Table) {
    table.add("ob_start", ob_start);
    table.add("ob_get_clean", ob_get_clean);
    table.add("ob_get_contents", ob_get_contents);
    table.add("ob_get_flush", ob_get_flush);
    table.add("ob_get_length", ob_get_length);
    table.add("ob_get_level", ob_get_level);
    table.add("ob_end_clean", ob_end_clean);
    table.add("ob_end_flush", ob_end_flush);
    table.add("ob_clean", ob_clean);
    table.add("ob_flush", ob_flush);
    table.add("ob_implicit_flush", nothing);
    table.add("ob_get_status", ob_get_status);
    table.add("ob_list_handlers", ob_list_handlers);
    table.add("flush", flush);
}

fn nothing(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Null)
}

/// A web server gets the headers now; the body is never held back.
fn flush(interp: &Interp, _args: &mut Args) -> Result<Value> {
    if interp.sapi.is_web() {
        interp.send_headers()?;
    }
    Ok(Value::Null)
}

/// Handlers may not use the output functions.
/// A handler may not work on the buffers: they are given up and the script
/// ends (php_output_lock_error).
pub(crate) fn check_not_in_handler(interp: &Interp, function: &'static str) -> Result<()> {
    if interp.output.in_handler.get() {
        interp.output.in_handler.set(false);
        let buffers = interp.output.buffers.take();
        drop(buffers);
        interp.output.deactivated.set(true);
        return Err(interp.fatal(format!("{function}(): Cannot use output buffering in output buffering display handlers")));
    }
    interp.output.function.set(function);
    Ok(())
}

fn ob_start(interp: &Interp, args: &mut Args) -> Result<Value> {
    check_not_in_handler(interp, "ob_start")?;
    let handler = args.non_null(0);
    let name = match &handler {
        None => b"default output handler".to_vec(),
        Some(value) => handler_name(interp, value),
    };
    // An extension's handler by name, which is no function.
    #[cfg(feature = "tidy")]
    if crate::ext::tidy::is_handler(&name) {
        let chunk_size = args.int_or(1, 0).max(0) as usize;
        let flags = args.int_or(2, HANDLER_STDFLAGS) & HANDLER_STDFLAGS;
        let started = crate::ext::tidy::start_handler(interp, chunk_size, flags)?;
        return Ok(Value::Bool(started));
    }
    // A name the extension answers to, with no function behind it.
    let iconv = name == b"ob_iconv_handler";
    if let Some(value) = &handler
        && !iconv
        && interp.resolve_callable(value)?.is_err()
    {
        let reason = interp.resolve_callable(value)?.err().unwrap_or_default();
        interp.warning(format!("ob_start(): {}", crate::builtin::callback_reason(value, &reason)))?;
        interp.notice("ob_start(): Failed to create buffer")?;
        return Ok(Value::Bool(false));
    }
    let chunk_size = args.int_or(1, 0).max(0) as usize;
    let flags = args.int_or(2, HANDLER_STDFLAGS) & HANDLER_STDFLAGS;
    #[cfg(feature = "zlib")]
    if name == b"ob_gzhandler" {
        let started = crate::ext::zlib::start_handler(interp, "ob_gzhandler", chunk_size, flags)?;
        return Ok(Value::Bool(started));
    }
    // `php_output_lock_error` has shut output buffering down.
    if interp.output.deactivated.get() {
        interp.notice("ob_start(): Failed to create buffer")?;
        return Ok(Value::Bool(false));
    }
    if iconv {
        crate::ext::iconv::start_handler(interp, chunk_size, flags);
        return Ok(Value::Bool(true));
    }
    let native = None;
    interp.output.buffers.borrow_mut().push(Buffer { data: Vec::new(), handler, rewriter: None, native, name, chunk_size, flags });
    Ok(Value::Bool(true))
}

fn handler_name(interp: &Interp, handler: &Value) -> Vec<u8> {
    match handler {
        Value::String(s) => s.to_vec(),
        Value::Array(a) => {
            let class = match a.get(&0.into()) {
                Some(Value::Object(o)) => o.class_name().to_vec(),
                Some(Value::String(s)) => s.to_vec(),
                _ => Vec::new(),
            };
            let method = a.get(&1.into()).and_then(|m| interp.to_string(&m).ok()).unwrap_or_default();
            [class.as_slice(), b"::", &method].concat()
        }
        Value::Object(o) => match o.internal::<ClosureData>().as_deref().map(|closure| &closure.code) {
            Some(ClosureCode::Code(function)) => function.name.to_vec(),
            _ => [o.class_name().as_slice(), b"::__invoke"].concat(),
        },
        _ => Vec::new(),
    }
}

/// The level that a flush, clean or end acts on, if it allows it. The notice
/// names the function and what was not possible.
fn level_allowing(interp: &Interp, flag: i64, function: &'static str, verb: &str) -> Result<bool> {
    check_not_in_handler(interp, function)?;
    let found = interp
        .output
        .buffers
        .borrow()
        .last()
        .map(|b| (b.flags & flag != 0, b.name.clone()));
    let level = interp.output.buffers.borrow().len();
    match found {
        None => {
            interp.notice(format!("{function}(): Failed to {verb} buffer. No buffer to {verb}"))?;
            Ok(false)
        }
        Some((false, name)) => {
            // The functions that return the contents say first what could not
            // be done with the buffer.
            let first = match function {
                "ob_get_clean" => Some("discard"),
                "ob_get_flush" => Some("send"),
                _ => None,
            };
            if let Some(verb) = first {
                let shown = String::from_utf8_lossy(&name);
                interp.notice(format!("{function}(): Failed to {verb} buffer of {shown} ({})", level - 1))?;
            }
            interp.notice(format!(
                "{function}(): Failed to {verb} buffer of {} ({})",
                String::from_utf8_lossy(&name),
                level - 1
            ))?;
            Ok(false)
        }
        Some((true, _)) => Ok(true),
    }
}

fn contents(interp: &Interp) -> Option<Vec<u8>> {
    interp.output.buffers.borrow().last().map(|b| b.data.clone())
}

fn ob_get_contents(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(contents(interp).map_or(Value::Bool(false), Value::str))
}

fn ob_get_length(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(contents(interp).map_or(Value::Bool(false), |c| Value::Int(c.len() as i64)))
}

fn ob_get_level(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(interp.output.buffers.borrow().len() as i64))
}

fn ob_get_clean(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let Some(data) = contents(interp) else {
        return Ok(Value::Bool(false));
    };
    if level_allowing(interp, HANDLER_REMOVABLE, "ob_get_clean", "delete")? {
        interp.ob_end(false)?;
    }
    Ok(Value::str(data))
}

fn ob_get_flush(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let Some(data) = contents(interp) else {
        interp.notice("ob_get_flush(): Failed to delete and flush buffer. No buffer to delete or flush")?;
        return Ok(Value::Bool(false));
    };
    if level_allowing(interp, HANDLER_REMOVABLE, "ob_get_flush", "delete")? {
        interp.ob_end(true)?;
    }
    Ok(Value::str(data))
}

fn ob_end_clean(interp: &Interp, _args: &mut Args) -> Result<Value> {
    if interp.output.buffers.borrow().is_empty() {
        interp.notice("ob_end_clean(): Failed to delete buffer. No buffer to delete")?;
        return Ok(Value::Bool(false));
    }
    let allowed = level_allowing(interp, HANDLER_REMOVABLE, "ob_end_clean", "discard")?;
    if allowed {
        interp.ob_end(false)?;
    }
    Ok(Value::Bool(allowed))
}

fn ob_end_flush(interp: &Interp, _args: &mut Args) -> Result<Value> {
    if interp.output.buffers.borrow().is_empty() {
        interp.notice("ob_end_flush(): Failed to delete and flush buffer. No buffer to delete or flush")?;
        return Ok(Value::Bool(false));
    }
    let allowed = level_allowing(interp, HANDLER_REMOVABLE, "ob_end_flush", "send")?;
    if allowed {
        interp.ob_end(true)?;
    }
    Ok(Value::Bool(allowed))
}

fn ob_clean(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let allowed = level_allowing(interp, HANDLER_CLEANABLE, "ob_clean", "delete")?;
    if allowed {
        interp.ob_clean()?;
    }
    Ok(Value::Bool(allowed))
}

fn ob_flush(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let allowed = level_allowing(interp, HANDLER_FLUSHABLE, "ob_flush", "flush")?;
    if allowed {
        interp.ob_flush(HANDLER_FLUSH)?;
    }
    Ok(Value::Bool(allowed))
}

fn ob_get_status(interp: &Interp, args: &mut Args) -> Result<Value> {
    let levels = interp.output.buffers.borrow().len();
    Ok(if args.bool(0) {
        Value::array(Array::from_values((0..levels).map(|l| Value::array(interp.ob_status(l)))))
    } else if levels > 0 {
        Value::array(interp.ob_status(levels - 1))
    } else {
        Value::array(Array::new())
    })
}

fn ob_list_handlers(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let names = interp.output.buffers.borrow().iter().map(|b| Value::str(b.name.clone())).collect::<Vec<_>>();
    Ok(Value::array(Array::from_values(names)))
}
