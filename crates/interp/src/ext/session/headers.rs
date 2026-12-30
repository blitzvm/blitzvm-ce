//! What a session sends: the cookie, the headers of the cache limiter and the
//! `SID` constant.
//
// A close port of parts of `ext/session/session.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Sascha Schumann, Andrei Zmievski and
// others.

use super::{abort, headers_sent, warn, warn_sent, Session};
use crate::control::Result;
use crate::ext::standard::head;
use crate::ext::standard::url_rewriter;
use crate::interp::Interp;
use crate::web::response::{self, http_date};
use super::global_entry;
use blitz_runtime::Value;
use std::time::{SystemTime, UNIX_EPOCH};

/// Sends the cookie if it is due and sets `SID`.
pub(super) fn reset_id(interp: &Interp, at: &str) -> Result<bool> {
    let session = interp.state::<Session>();
    let Some(id) = session.id.borrow().clone() else {
        warn(interp, at, "Cannot set session ID - session ID is not initialized")?;
        return Ok(false);
    };
    if interp.ini.get_bool("session.use_cookies") && session.send_cookie.get() {
        if !send_cookie(interp, at, &id)? {
            return Ok(false);
        }
        session.send_cookie.set(false);
    }
    let sid = if session.define_sid.get() {
        let name = interp.ini.get("session.name").unwrap_or_default();
        [name.as_slice(), b"=", &id].concat()
    } else {
        Vec::new()
    };
    interp.constants.borrow_mut().insert(b"SID".to_vec(), Value::str(sid));
    add_to_urls(interp, &id);
    Ok(true)
}

/// `session.use_trans_sid`: the ID goes into links and forms while no cookie
/// brought it.
fn add_to_urls(interp: &Interp, id: &[u8]) {
    let ini = &interp.ini;
    if !ini.get_bool("session.use_trans_sid") || ini.get_bool("session.use_only_cookies") {
        return;
    }
    let name = ini.get("session.name").unwrap_or_default();
    if ini.get_bool("session.use_cookies") && global_entry(interp, b"_COOKIE", &name).is_some() {
        return;
    }
    // The name may have changed since the last time.
    url_rewriter::remove_session_var(interp, &name);
    url_rewriter::add_var(interp, true, &name, id);
}

/// Seconds since 1970.
fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn send_cookie(interp: &Interp, at: &str, id: &[u8]) -> Result<bool> {
    if headers_sent(interp) {
        warn_sent(interp, at, "Session cookie cannot be sent after headers have already been sent")?;
        return Ok(false);
    }
    let text = |name: &str| interp.ini.get(&format!("session.{name}")).unwrap_or_default();
    let flag = |name: &str| interp.ini.get_bool(&format!("session.{name}"));
    if flag("cookie_partitioned") && !flag("cookie_secure") {
        warn(interp, at, "Partitioned session cookie cannot be used without also configuring it as secure")?;
        return Ok(false);
    }
    let name = text("name");
    let mut line = [b"Set-Cookie: ".as_slice(), &name, b"="].concat();
    let prefix = line.clone();
    // The identifier may have come from the client.
    line.extend(url_encode(id));
    let lifetime = interp.ini.get_int("session.cookie_lifetime");
    if lifetime > 0 {
        let expires = now().saturating_add(lifetime);
        line.extend(format!("; expires={}; Max-Age={lifetime}", http_date(expires)).bytes());
    }
    for (attribute, value) in [("; path=", text("cookie_path")), ("; domain=", text("cookie_domain"))] {
        if !value.is_empty() {
            line.extend(attribute.bytes());
            line.extend(value);
        }
    }
    for (attribute, set) in [
        ("; secure", flag("cookie_secure")),
        ("; Partitioned", flag("cookie_partitioned")),
        ("; HttpOnly", flag("cookie_httponly")),
    ] {
        if set {
            line.extend(attribute.bytes());
        }
    }
    let same_site = text("cookie_samesite");
    if !same_site.is_empty() {
        line.extend(b"; SameSite=");
        line.extend(same_site);
    }
    // Takes the place of an earlier session cookie, not of other cookies.
    head::remove_headers_starting(interp, &prefix);
    let broken = if line.iter().any(|&b| b == b'\n' || b == b'\r') {
        Some("Header may not contain more than a single header, new line detected")
    } else if line.contains(&0) {
        Some("Header may not contain NUL bytes")
    } else {
        None
    };
    if let Some(message) = broken {
        interp.warning(message)?;
        return Ok(false);
    }
    response::add_line(interp, line, false);
    Ok(true)
}

/// `urlencode`
fn url_encode(text: &[u8]) -> Vec<u8> {
    let mut encoded = Vec::new();
    for &byte in text {
        match byte {
            b' ' => encoded.push(b'+'),
            b'-' | b'.' | b'_' => encoded.push(byte),
            _ if byte.is_ascii_alphanumeric() => encoded.push(byte),
            _ => encoded.extend(format!("%{byte:02X}").bytes()),
        }
    }
    encoded
}

/// Sends the headers of `session.cache_limiter`. False, with the session
/// closed, if it is too late for headers.
pub(super) fn cache_limiter(interp: &Interp, at: &str) -> Result<bool> {
    let limiter = interp.ini.get("session.cache_limiter").unwrap_or_default().to_ascii_lowercase();
    if limiter.is_empty() || !interp.state::<Session>().active.get() {
        return Ok(true);
    }
    if headers_sent(interp) {
        abort(interp, at)?;
        warn_sent(interp, at, "Session cache limiter cannot be sent after headers have already been sent")?;
        return Ok(false);
    }
    let add = |line: String| response::add_line(interp, line.into_bytes(), true);
    let age = interp.ini.get_int("session.cache_expire").saturating_mul(60);
    let expired = "Expires: Thu, 19 Nov 1981 08:52:00 GMT".to_string();
    match limiter.as_slice() {
        b"public" => {
            add(format!("Expires: {}", http_date(now().saturating_add(age))));
            add(format!("Cache-Control: public, max-age={age}"));
            last_modified(interp);
        }
        b"private" | b"private_no_expire" => {
            if limiter == b"private" {
                add(expired);
            }
            add(format!("Cache-Control: private, max-age={age}"));
            last_modified(interp);
        }
        b"nocache" => {
            add(expired);
            add("Cache-Control: no-store, no-cache, must-revalidate".to_string());
            add("Pragma: no-cache".to_string());
        }
        _ => {}
    }
    Ok(true)
}

/// When the script was last changed.
fn last_modified(interp: &Interp) {
    let Some(script) = super::global_entry(interp, b"_SERVER", b"PATH_TRANSLATED") else {
        return;
    };
    let Value::String(path) = script else { return };
    let changed = std::fs::metadata(crate::include::os_path(&path))
        .and_then(|m| m.modified())
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok());
    if let Some(changed) = changed {
        let line = format!("Last-Modified: {}", http_date(changed.as_secs() as i64));
        response::add_line(interp, line.into_bytes(), true);
    }
}
