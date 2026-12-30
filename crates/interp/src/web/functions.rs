//! The functions that only scripts under a web server have, and the ones
//! about uploads and the request body.

use super::multipart::Limits;
use super::Sapi;
use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::ext::standard::file::{basedir, reason};
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

pub const PRELUDE: &str = include_str!("web.php");

pub fn register(table: &mut Table) {
    table.add("apache_request_headers", request_headers);
    table.alias("getallheaders", "apache_request_headers");
    table.add("apache_response_headers", response_headers);
    table.add("fastcgi_finish_request", finish_request);
    table.alias("frankenphp_finish_request", "fastcgi_finish_request");
    table.add("frankenphp_handle_request", handle_request);
    table.add("is_uploaded_file", is_uploaded_file);
    table.add("move_uploaded_file", move_uploaded_file);
    table.add("request_parse_body", request_parse_body);
}

/// The functions that a kind of server does not have.
pub fn missing(sapi: Sapi) -> &'static [&'static str] {
    const HEADERS: [&str; 3] = ["apache_request_headers", "getallheaders", "apache_response_headers"];
    const FINISH: [&str; 2] = ["fastcgi_finish_request", "frankenphp_finish_request"];
    const WORKER: &str = "frankenphp_handle_request";
    match sapi {
        Sapi::Cli => &[HEADERS[0], HEADERS[1], HEADERS[2], FINISH[0], FINISH[1], WORKER],
        Sapi::Cgi | Sapi::CliServer => &[FINISH[0], FINISH[1], WORKER],
        Sapi::Fpm => &[FINISH[1], WORKER],
        Sapi::Worker => &[],
    }
}

fn request_headers(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let request = interp.web.request.borrow().clone();
    let mut headers = Array::new();
    for (name, value) in &request.headers {
        headers.set(blitz_runtime::Key::from_bytes(name), Value::str(value.clone()));
    }
    Ok(Value::array(headers))
}

fn response_headers(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let mut headers = Array::new();
    for line in interp.output.headers.borrow().iter() {
        let Some(colon) = line.iter().position(|&b| b == b':') else { continue };
        let name = line[..colon].trim_ascii_end();
        if !name.is_empty() {
            let value = &line[colon + 1..];
            let value = &value[value.iter().take_while(|&&b| b == b' ' || b == b'\t').count()..];
            headers.set(blitz_runtime::Key::from_bytes(name), Value::str(value.to_vec()));
        }
    }
    Ok(Value::array(headers))
}

/// Sends the whole response; the script goes on with nobody listening.
fn finish_request(interp: &Interp, _args: &mut Args) -> Result<Value> {
    if interp.web.client.borrow().is_none() {
        return Ok(Value::Bool(false));
    }
    interp.ob_end_all()?;
    interp.send_headers()?;
    interp.finish_response();
    Ok(Value::Bool(true))
}

/// Waits for a request, calls `$callback` to answer it, and returns whether
/// there may be another.
fn handle_request(interp: &Interp, args: &mut Args) -> Result<Value> {
    let callback = args.get(0);
    interp.require_callable(&callback)?;
    let next = interp.web.source.borrow_mut().as_mut().and_then(|source| source.next());
    let Some((request, client)) = next else {
        return Ok(Value::Bool(false));
    };
    interp.web.handled.set(interp.web.handled.get() + 1);
    let at = (interp.file.borrow().clone(), interp.line.get());
    let buffers = interp.output.buffers.borrow().len();
    let ran = interp.answer(request, client, &callback, buffers);
    interp.file.replace(at.0);
    interp.line.set(at.1);
    ran.map(|()| Value::Bool(true))
}

impl Interp {
    /// One request of a worker. An uncaught exception or `exit` ends the
    /// worker script, after the response is complete.
    fn answer(&self, request: super::Request, client: Box<dyn super::Client>, callback: &Value, outer: usize) -> Result<()> {
        // What the script buffers around its loop is not part of a response.
        let kept = self.output.buffers.take();
        let before = self.keep_for_next_request();
        let ran = self.begin_request(request, client).and_then(|()| self.call_value(callback, Vec::new()).map(drop));
        let ran = match ran {
            Err(Unwind::Throw(exception)) => {
                self.uncaught(exception);
                Err(Unwind::Exit)
            }
            other => other,
        };
        let ended = self.ob_end_all().and_then(|()| self.send_headers()).and_then(|()| {
            crate::ext::session::end_request(self)
        });
        self.finish_response();
        self.remove_uploads();
        self.put_back(before);
        self.output.buffers.replace(kept);
        debug_assert_eq!(self.output.buffers.borrow().len(), outer);
        ran.and(ended)
    }
}

fn is_uploaded(interp: &Interp, path: &[u8]) -> bool {
    interp.web.uploads.borrow().contains(path)
}

fn is_uploaded_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(is_uploaded(interp, &args.str(0))))
}

fn move_uploaded_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (from, to) = (args.str(0), args.str(1));
    if !is_uploaded(interp, &from) {
        return Ok(Value::Bool(false));
    }
    let Some(full) = basedir::checked(interp, "move_uploaded_file", &to)? else {
        return Ok(Value::Bool(false));
    };
    let source = OsStr::from_bytes(&from);
    let target = OsStr::from_bytes(&to);
    let moved = std::fs::rename(source, target).or_else(|_| {
        // A copy follows links, so it is made to the name that was judged.
        std::fs::copy(source, OsStr::from_bytes(&full)).and_then(|_| std::fs::remove_file(source))
    });
    match moved {
        Ok(()) => {
            // The temporary file was private; the script's file is as any other.
            let mask = rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o77));
            rustix::process::umask(mask);
            let mode = 0o666 & !mask.as_raw_mode();
            if let Err(error) = std::fs::set_permissions(target, std::fs::Permissions::from_mode(mode)) {
                interp.warning(format!("move_uploaded_file(): {}", reason(&error)))?;
            }
            interp.web.uploads.borrow_mut().forget(from.as_slice());
            Ok(Value::Bool(true))
        }
        Err(_) => {
            let shown = (String::from_utf8_lossy(&from), String::from_utf8_lossy(&to));
            interp.warning(format!("move_uploaded_file(): Unable to move \"{}\" to \"{}\"", shown.0, shown.1))?;
            Ok(Value::Bool(false))
        }
    }
}

/// The settings `$options` of `request_parse_body` may replace.
fn configure(interp: &Interp, limits: &mut Limits, options: &Array) -> Result<()> {
    for (key, slot) in options.iter() {
        let Value::String(key) = key.to_value() else {
            return Err(interp.value_error("Invalid integer key in $options argument"));
        };
        if key.is_empty() {
            return Err(interp.value_error("Invalid empty string key in $options argument"));
        }
        let limit = match key.to_ascii_lowercase().as_slice() {
            b"max_file_uploads" => &mut limits.max_file_uploads,
            b"max_input_vars" => &mut limits.max_input_vars,
            b"max_multipart_body_parts" => &mut limits.max_body_parts,
            b"post_max_size" => &mut limits.post_max_size,
            b"upload_max_filesize" => &mut limits.upload_max_filesize,
            _ => {
                let key = String::from_utf8_lossy(&key);
                return Err(interp.value_error(format!("Invalid key \"{key}\" in $options argument")));
            }
        };
        *limit = match slot.get() {
            Value::Int(value) => value,
            Value::String(text) => {
                let (value, warning) = crate::quantity::quantity(&text);
                if let Some(warning) = warning {
                    interp.warning(warning)?;
                }
                value
            }
            other => {
                let name = other.type_name();
                return Err(interp.value_error(format!("Invalid {name} value in $options argument")));
            }
        };
    }
    Ok(())
}

fn request_parse_body(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut limits = Limits::configured(interp, "");
    if let Some(Value::Array(options)) = args.non_null(0) {
        configure(interp, &mut limits, &options)?;
    }
    let request = interp.web.request.borrow().clone();
    let throw = |message: String| Err(interp.throw_new("RequestParseBodyException", message));
    let Some(content_type) = &request.content_type else {
        return throw("Request does not provide a content type".into());
    };
    let parsed = super::input::parse_body(interp, &limits);
    // The body is read as it is parsed: nothing is left for another call.
    if !matches!(parsed, Ok(None)) {
        *interp.web.request.borrow_mut() = Rc::new(super::Request { body: Vec::new(), ..(*request).clone() });
    }
    let Some(parsed) = parsed? else {
        return throw(format!("Content-Type \"{}\" is not supported", String::from_utf8_lossy(content_type)));
    };
    Ok(Value::array(Array::from_values([Value::array(parsed.post), Value::array(parsed.files)])))
}
