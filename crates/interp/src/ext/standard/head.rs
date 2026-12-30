//! Response headers (`header`, `setcookie`), following `ext/standard/head.c`
//! and `main/SAPI.c` of php-src (see THIRD_PARTY_NOTICES).
//!
//! On the command line nothing sends the headers and `headers_list` is empty,
//! as in php-cli.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use crate::web::response::{self, may_modify};
use crate::web::Sapi;
use blitz_runtime::{Array, Value};
use std::time::{SystemTime, UNIX_EPOCH};
use super::strings::encoding::url_encode;

pub fn register(table: &mut Table) {
    table.add("header", header);
    table.add("header_register_callback", header_register_callback);
    table.add("header_remove", header_remove);
    table.add("headers_list", headers_list);
    table.add("headers_sent", headers_sent);
    table.add("http_response_code", http_response_code);
    table.add("setcookie", setcookie);
    table.add("setrawcookie", setrawcookie);
}

/// Removes the header lines that begin with `start`.
pub(crate) fn remove_headers_starting(interp: &Interp, start: &[u8]) {
    interp.output.headers.borrow_mut().retain(|held| !held.to_ascii_lowercase().starts_with(&start.to_ascii_lowercase()));
}

fn header(interp: &Interp, args: &mut Args) -> Result<Value> {
    let line = args.str(0);
    let code = args.int_or(2, 0);
    let replace = args.non_null(1).is_none_or(|_| args.bool(1));
    response::header(interp, &line, replace, code)?;
    Ok(Value::Null)
}

fn header_register_callback(interp: &Interp, args: &mut Args) -> Result<Value> {
    let callback = args.get(0);
    interp.require_callable(&callback)?;
    let old = interp.output.header_callback.replace(Some(callback));
    drop(old);
    Ok(Value::Bool(true))
}

fn header_remove(interp: &Interp, args: &mut Args) -> Result<Value> {
    if !may_modify(interp)? {
        return Ok(Value::Null);
    }
    match args.non_null(0).map(|_| args.str(0)) {
        Some(name) if name.contains(&b':') => interp.warning("Header to delete may not contain colon.")?,
        Some(name) => interp.output.headers.borrow_mut().retain(|held| !response::named(held, name.trim_ascii_end())),
        None => interp.output.headers.borrow_mut().clear(),
    }
    Ok(Value::Null)
}

/// php-cli keeps no headers.
fn headers_list(interp: &Interp, _args: &mut Args) -> Result<Value> {
    if interp.sapi == Sapi::Cli {
        return Ok(Value::array(Array::new()));
    }
    let lines: Vec<Value> = interp.output.headers.borrow().iter().map(|line| Value::str(line.clone())).collect();
    Ok(Value::array(Array::from_values(lines)))
}

fn headers_sent(interp: &Interp, args: &mut Args) -> Result<Value> {
    let started = interp.output.started.borrow().clone().filter(|_| interp.output.sent.get());
    let sent = interp.output.sent.get();
    let (file, line) = started.map_or((Value::from(""), 0), |(file, line)| (Value::str(file.to_vec()), line));
    let values = [file, Value::Int(i64::from(line))];
    for (index, value) in values.into_iter().enumerate().take(args.len()) {
        let previous = args.cell(index).replace(value);
        drop(previous);
    }
    Ok(Value::Bool(sent))
}

fn http_response_code(interp: &Interp, args: &mut Args) -> Result<Value> {
    let output = &interp.output;
    let code = args.int_or(0, 0);
    let old = output.response_code.get();
    if code == 0 {
        return Ok(if old == 0 { Value::Bool(false) } else { Value::Int(old) });
    }
    if output.sent.get() {
        let at = output.started.borrow().as_ref().map_or_else(String::new, |(file, line)| {
            format!(" (output started at {}:{line})", String::from_utf8_lossy(file))
        });
        interp.warning(format!("http_response_code(): Cannot set response code - headers already sent{at}"))?;
        return Ok(Value::Bool(false));
    }
    if output.status_line.borrow().is_some() {
        interp.warning("http_response_code(): Calling http_response_code() after header('HTTP/...') has no effect")?;
    }
    output.response_code.set(code);
    Ok(if old == 0 { Value::Bool(true) } else { Value::Int(old) })
}

fn setcookie(interp: &Interp, args: &mut Args) -> Result<Value> {
    cookie(interp, args, "setcookie", false)
}

fn setrawcookie(interp: &Interp, args: &mut Args) -> Result<Value> {
    cookie(interp, args, "setrawcookie", true)
}

/// The settings of a cookie that can be refused.
#[derive(Default)]
struct Cookie {
    expires: i64,
    path: Vec<u8>,
    domain: Vec<u8>,
    secure: bool,
    http_only: bool,
    same_site: Vec<u8>,
    partitioned: bool,
}

const FORBIDDEN: &str = r#"",", ";", " ", "\t", "\r", "\n", "\013", or "\014""#;

fn has_forbidden(text: &[u8]) -> bool {
    text.iter().any(|b| b",; \t\r\n\x0b\x0c".contains(b))
}

fn cookie(interp: &Interp, args: &mut Args, function: &str, raw: bool) -> Result<Value> {
    let name = args.str(0);
    let value = args.str(1);
    let mut cookie = Cookie::default();
    if let Value::Array(options) = args.get(2) {
        if args.len() > 3 {
            return Err(interp.argument_count_error(format!(
                "{function}(): Expects exactly 3 arguments when argument #3 ($expires_or_options) is an array"
            )));
        }
        for (key, slot) in options.iter() {
            let Value::String(key) = key.to_value() else {
                return Err(interp.value_error(format!("{function}(): option array cannot have numeric keys")));
            };
            let value = slot.get();
            match key.to_ascii_lowercase().as_slice() {
                b"expires" => cookie.expires = blitz_runtime::convert::to_int(&value),
                b"path" => cookie.path = interp.to_string(&value)?.to_vec(),
                b"domain" => cookie.domain = interp.to_string(&value)?.to_vec(),
                b"secure" => cookie.secure = blitz_runtime::convert::to_bool(&value),
                b"httponly" => cookie.http_only = blitz_runtime::convert::to_bool(&value),
                b"samesite" => cookie.same_site = interp.to_string(&value)?.to_vec(),
                b"partitioned" => cookie.partitioned = blitz_runtime::convert::to_bool(&value),
                _ => {
                    let key = String::from_utf8_lossy(&key).into_owned();
                    return Err(interp.value_error(format!("{function}(): option \"{key}\" is invalid")));
                }
            }
        }
    } else {
        cookie.expires = args.int_or(2, 0);
        cookie.path = args.str(3).to_vec();
        cookie.domain = args.str(4).to_vec();
        cookie.secure = args.bool(5);
        cookie.http_only = args.bool(6);
    }
    let refused = |message: String| Err(interp.value_error(format!("{function}(): {message}")));
    if name.is_empty() {
        return refused("Argument #1 ($name) must not be empty".to_string());
    }
    if name.contains(&b'=') || has_forbidden(&name) {
        return refused(format!("Argument #1 ($name) cannot contain \"=\", {FORBIDDEN}"));
    }
    if raw && has_forbidden(&value) {
        return refused(format!("Argument #2 ($value) cannot contain {FORBIDDEN}"));
    }
    if has_forbidden(&cookie.path) {
        return refused(format!("\"path\" option cannot contain {FORBIDDEN}"));
    }
    if has_forbidden(&cookie.domain) {
        return refused(format!("\"domain\" option cannot contain {FORBIDDEN}"));
    }
    if cookie.expires >= 253_402_300_800 {
        return refused("\"expires\" option cannot have a year greater than 9999".to_string());
    }
    if cookie.partitioned && !cookie.secure {
        return refused("\"partitioned\" option cannot be used without \"secure\" option".to_string());
    }
    let known = [&b"strict"[..], b"lax", b"none", b""];
    if !known.contains(&cookie.same_site.to_ascii_lowercase().as_slice()) {
        return refused("\"samesite\" option must be \"Strict\", \"Lax\", \"None\", or \"\"".to_string());
    }
    let line = set_cookie_line(&name, &value, &cookie, raw);
    Ok(Value::Bool(response::header(interp, &line, false, 0)?))
}

fn set_cookie_line(name: &[u8], value: &[u8], cookie: &Cookie, raw: bool) -> Vec<u8> {
    let mut line = [b"Set-Cookie: ".as_slice(), name, b"="].concat();
    if value.is_empty() {
        // Deleting is done with a date in the past.
        line.extend_from_slice(b"deleted; expires=Thu, 01 Jan 1970 00:00:01 GMT; Max-Age=0");
    } else {
        if raw {
            line.extend_from_slice(value);
        } else {
            line.extend(url_encode(value, true));
        }
        if cookie.expires > 0 {
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
            let max_age = (cookie.expires - now).max(0);
            line.extend(format!("; expires={}; Max-Age={max_age}", crate::web::response::http_date(cookie.expires)).bytes());
        }
    }
    for (attribute, value) in [("; path=", &cookie.path), ("; domain=", &cookie.domain)] {
        if !value.is_empty() {
            line.extend_from_slice(attribute.as_bytes());
            line.extend_from_slice(value);
        }
    }
    if cookie.secure {
        line.extend_from_slice(b"; secure");
    }
    if cookie.http_only {
        line.extend_from_slice(b"; HttpOnly");
    }
    if !cookie.same_site.is_empty() {
        line.extend_from_slice(b"; SameSite=");
        line.extend_from_slice(&cookie.same_site);
    }
    if cookie.partitioned {
        line.extend_from_slice(b"; Partitioned");
    }
    line
}
