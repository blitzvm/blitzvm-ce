//! The superglobals of a request.
//
// Follows `main/php_variables.c`, `main/SAPI.c` and `php_handle_auth_data` of
// php-src 8.6, Copyright (c) The PHP Group and Contributors, Modified BSD
// License (see THIRD_PARTY_NOTICES.md). Authors: Rasmus Lerdorf, Zeev Suraski
// and others.

use super::multipart::{self, Limits, Parsed};
use super::Request;
use crate::control::Result;
use crate::ext::mbstring::{Source, translate_pairs, translates_input};
use crate::ext::standard::strings::encoding::query::register_variable;
use crate::ext::standard::strings::encoding::{decode_base64, url_decode};
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use std::os::unix::ffi::OsStringExt;
use std::rc::Rc;

/// The name warnings have while the request is read.
const AT: &str = "PHP Request Startup";

/// What `Content-Type` says the body is.
fn media_type(content_type: &[u8]) -> Vec<u8> {
    let end = content_type.iter().position(|&b| matches!(b, b';' | b',' | b' ')).unwrap_or(content_type.len());
    content_type[..end].to_ascii_lowercase()
}

/// The body parsed as `Content-Type` says, or `None` for a type that is not
/// form data.
pub(crate) fn parse_body(interp: &Interp, limits: &Limits) -> Result<Option<Parsed>> {
    let request = interp.web.request.borrow().clone();
    let Some(content_type) = &request.content_type else { return Ok(None) };
    match media_type(content_type).as_slice() {
        b"application/x-www-form-urlencoded" => {
            let mut parsed = Parsed::default();
            if limits.post_too_large(request.content_length) {
                limits.too_large(interp, request.content_length)?;
            } else {
                urlencoded(interp, &request.body, limits, &mut parsed.post)?;
            }
            Ok(Some(parsed))
        }
        b"multipart/form-data" => Ok(Some(multipart::parse(interp, &request, content_type, limits)?)),
        _ => Ok(None),
    }
}

/// What a body that is not the request's own gives as `$_POST` and `$_FILES`;
/// both are empty for a content type that is not form data.
#[cfg(feature = "zend_test")]
pub(crate) fn parse_given(interp: &Interp, content_type: &[u8], body: &[u8], length: usize) -> Result<(Array, Array)> {
    let own = interp.web.request.borrow().clone();
    let given = super::Request {
        content_type: Some(content_type.to_vec()),
        content_length: length,
        body: body.to_vec(),
        ..(*own).clone()
    };
    *interp.web.request.borrow_mut() = std::rc::Rc::new(given);
    let parsed = parse_body(interp, &Limits::configured(interp, AT));
    *interp.web.request.borrow_mut() = own;
    Ok(parsed?.map_or_else(Default::default, |parsed| (parsed.post, parsed.files)))
}

fn urlencoded(interp: &Interp, body: &[u8], limits: &Limits, post: &mut Array) -> Result<()> {
    if body.is_empty() {
        return Ok(());
    }
    let pairs = body.strip_suffix(b"&").unwrap_or(body).split(|&b| b == b'&');
    let decoded = pairs.map(|pair| {
        let (name, value) = split_pair(pair);
        (url_decode(name, false), url_decode(value, false))
    });
    if translates_input(interp) {
        // mbstring takes no variable when there are too many.
        let mut decoded: Vec<_> = decoded.collect();
        if decoded.len() as i64 > limits.max_input_vars {
            return limits.too_many(interp);
        }
        translate_pairs(interp, Source::Post, &mut decoded)?;
        for (name, value) in decoded {
            register_variable(interp, post, &name, Value::str(value), false, AT)?;
        }
        return Ok(());
    }
    for (count, (name, value)) in decoded.enumerate() {
        register_variable(interp, post, &name, Value::str(value), false, AT)?;
        // PHP counts after it has taken the variable.
        if count as i64 + 1 > limits.max_input_vars {
            limits.too_many(interp)?;
            break;
        }
    }
    Ok(())
}

fn split_pair(pair: &[u8]) -> (&[u8], &[u8]) {
    match pair.iter().position(|&b| b == b'=') {
        Some(at) => (&pair[..at], &pair[at + 1..]),
        None => (pair, b""),
    }
}

/// A query string or a `Cookie` header.
fn listed(interp: &Interp, text: &[u8], separators: &[u8], cookie: bool) -> Result<Array> {
    let limit = interp.ini.get_int("max_input_vars");
    let mut result = Array::new();
    let mut count = 0;
    // For mbstring, which sees every variable before it takes one.
    let translates = translates_input(interp);
    let mut all = Vec::new();
    for mut pair in text.split(|b| separators.contains(b)).filter(|pair| !pair.is_empty()) {
        if cookie {
            pair = &pair[pair.iter().take_while(|b| b.is_ascii_whitespace() || **b == 0x0B).count()..];
            if pair.is_empty() || pair[0] == b'=' {
                continue;
            }
        }
        count += 1;
        if count > limit {
            all.clear();
            interp.warning(format!(
                "{AT}: Input variables exceeded {limit}. To increase the limit change max_input_vars in php.ini."
            ))?;
            break;
        }
        let (name, value) = split_pair(pair);
        // A cookie's name is taken as it is, and its "+" stays one.
        let name = if cookie { name.to_vec() } else { url_decode(name, false) };
        let value = url_decode(value, cookie);
        if translates {
            all.push((name, value));
        } else {
            register_variable(interp, &mut result, &name, Value::str(value), cookie, AT)?;
        }
    }
    translate_pairs(interp, if cookie { Source::Cookie } else { Source::Get }, &mut all)?;
    for (name, value) in all {
        register_variable(interp, &mut result, &name, Value::str(value), cookie, AT)?;
    }
    Ok(result)
}

/// `PHP_AUTH_USER`, `PHP_AUTH_PW` or `PHP_AUTH_DIGEST`.
fn authorization(header: &[u8], server: &mut Array) {
    let starts = |scheme: &[u8]| header.len() > scheme.len() && header[..scheme.len()].eq_ignore_ascii_case(scheme);
    if starts(b"Basic ") {
        let decoded = decode_base64(&header[6..], false).unwrap_or_default();
        let decoded = decoded.split(|&b| b == 0).next().unwrap_or_default();
        if let Some(colon) = decoded.iter().position(|&b| b == b':') {
            server.set_str("PHP_AUTH_USER", Value::str(decoded[..colon].to_vec()));
            if colon + 1 < decoded.len() {
                server.set_str("PHP_AUTH_PW", Value::str(decoded[colon + 1..].to_vec()));
            }
        }
    } else if starts(b"Digest ") {
        server.set_str("PHP_AUTH_DIGEST", Value::str(header[7..].to_vec()));
    }
}

/// Entries of `src` go into `dest`, arrays into arrays.
fn merge(dest: &mut Array, src: &Array) {
    for (key, slot) in src.iter() {
        let value = slot.get();
        match (&value, dest.get(key)) {
            (Value::Array(from), Some(Value::Array(mut into))) => {
                merge(Rc::make_mut(&mut into), from);
                dest.set(key.clone(), Value::Array(into));
            }
            _ => dest.set(key.clone(), value),
        }
    }
}

pub(crate) fn environment() -> Array {
    let mut env = Array::new();
    for (name, value) in std::env::vars_os() {
        env.set(Key::from_bytes(&name.into_vec()), Value::str(value.into_vec()));
    }
    env
}

impl Interp {
    /// Gives a superglobal a value, in the storage it has.
    pub(crate) fn set_global(&self, name: &str, value: Value) {
        let cell = self.globals.borrow().get(name.as_bytes()).cloned();
        match cell {
            Some(cell) => {
                let old = cell.replace(value);
                drop(old);
            }
            None => {
                self.globals.borrow_mut().insert(name.as_bytes().to_vec(), value.cell());
            }
        }
    }

    /// The array `filter_input` reads: as the request brought it, whatever the
    /// script has done to the superglobal since.
    pub(crate) fn keep_input(&self, name: &'static str, array: &Array) {
        self.web.input.borrow_mut().insert(name, Rc::new(array.clone()));
    }

    fn server_variables(&self, request: &Request) -> Result<Array> {
        let mut server = Array::new();
        for (name, value) in &request.server {
            register_variable(self, &mut server, name, Value::str(value.clone()), false, AT)?;
        }
        if let Some(header) = &request.authorization {
            authorization(header, &mut server);
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        server.set_str("REQUEST_TIME_FLOAT", now.as_secs_f64());
        server.set_str("REQUEST_TIME", now.as_secs() as i64);
        Ok(server)
    }

    /// Fills the superglobals from the request.
    pub(crate) fn activate_input(&self) -> Result<()> {
        let request = self.web.request.borrow().clone();
        let order = self.ini.get("variables_order").unwrap_or_default().to_ascii_uppercase();
        let has = |letter: u8| order.contains(&letter);

        let server = if has(b'S') { self.server_variables(&request)? } else { Array::new() };
        let env = if has(b'E') { environment() } else { Array::new() };
        let separators = self.ini.get("arg_separator.input").unwrap_or_else(|| b"&".to_vec());
        let get = if has(b'G') { listed(self, &request.query_string, &separators, false)? } else { Array::new() };
        let cookie = match &request.cookie {
            Some(header) if has(b'C') => listed(self, header, b";", true)?,
            _ => Array::new(),
        };
        let mut parsed = Parsed::default();
        if request.method == b"POST" && self.ini.get_bool("enable_post_data_reading") {
            let limits = Limits::configured(self, "PHP Request Startup: ");
            if let Some(found) = parse_body(self, &limits)? {
                parsed = found;
            } else if limits.post_too_large(request.content_length) {
                limits.too_large(self, request.content_length)?;
            }
            // A multipart body is read as it is parsed: `php://input` and
            // `request_parse_body()` find nothing left.
            let multipart = request.content_type.as_ref().is_some_and(|t| {
                t.to_ascii_lowercase().starts_with(b"multipart/form-data")
            });
            if multipart {
                *self.web.request.borrow_mut() = Rc::new(Request { body: Vec::new(), ..(*request).clone() });
            }
        }
        // The session extension reads them when it starts, after the
        // superglobals it looks for an identifier in are filled.
        if !parsed.parts.is_empty() {
            let parts = std::mem::take(&mut parsed.parts);
            crate::ext::session::uploaded(self, parts, request.content_length);
        }
        if !has(b'P') {
            parsed.post = Array::new();
        }

        let mut order = self.ini.get("request_order").unwrap_or_default();
        if order.is_empty() {
            order = self.ini.get("variables_order").unwrap_or_default();
        }
        let mut merged = Array::new();
        let mut taken = Vec::new();
        for letter in order.to_ascii_uppercase() {
            let source = match letter {
                b'G' => &get,
                b'P' => &parsed.post,
                b'C' => &cookie,
                _ => continue,
            };
            if !taken.contains(&letter) {
                taken.push(letter);
                merge(&mut merged, source);
            }
        }

        self.web.input.borrow_mut().clear();
        for (name, array) in
            [("_SERVER", server), ("_ENV", env), ("_GET", get), ("_POST", parsed.post), ("_COOKIE", cookie)]
        {
            self.keep_input(name, &array);
            self.set_global(name, Value::array(array));
        }
        self.set_global("_FILES", Value::array(parsed.files));
        self.set_global("_REQUEST", Value::array(merged));
        Ok(())
    }
}
