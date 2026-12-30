//! The `session.*` settings: their values and what each accepts.
//
// A close port of the ini handlers in `ext/session/session.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Sascha Schumann, Andrei Zmievski and
// others.

use super::{headers_sent, warn, warn_sent, Module, Session};
use crate::control::Result;
use crate::errors::{E_DEPRECATED, E_ERROR};
use crate::ini::{parse_bool, parse_quantity, Ini};
use crate::interp::Interp;
use crate::web::Sapi;
use blitz_runtime::numeric::{self, Number};

/// In the order PHP registers them.
const SETTINGS: &[(&str, &str)] = &[
    ("session.save_path", ""),
    ("session.name", "PHPSESSID"),
    ("session.save_handler", "files"),
    ("session.auto_start", "0"),
    ("session.gc_probability", "1"),
    ("session.gc_divisor", "100"),
    ("session.gc_maxlifetime", "1440"),
    ("session.serialize_handler", "php"),
    ("session.cookie_lifetime", "0"),
    ("session.cookie_path", "/"),
    ("session.cookie_domain", ""),
    ("session.cookie_secure", "0"),
    ("session.cookie_partitioned", "0"),
    ("session.cookie_httponly", "1"),
    ("session.cookie_samesite", "Lax"),
    ("session.use_cookies", "1"),
    ("session.use_only_cookies", "1"),
    ("session.use_strict_mode", "1"),
    ("session.referer_check", ""),
    ("session.cache_limiter", "nocache"),
    ("session.cache_expire", "180"),
    ("session.use_trans_sid", "0"),
    ("session.trans_sid_tags", "a=href,area=href,frame=src,form="),
    ("session.trans_sid_hosts", ""),
    ("session.sid_length", "32"),
    ("session.sid_bits_per_character", "4"),
    ("session.lazy_write", "1"),
    ("session.upload_progress.enabled", "0"),
    ("session.upload_progress.cleanup", "1"),
    ("session.upload_progress.prefix", "upload_progress_"),
    ("session.upload_progress.name", "PHP_SESSION_UPLOAD_PROGRESS"),
    ("session.upload_progress.freq", "1%"),
    ("session.upload_progress.min_freq", "1"),
];

pub fn defaults() -> &'static [(&'static str, &'static str)] {
    SETTINGS
}

pub fn is_setting(name: &str) -> bool {
    SETTINGS.iter().any(|(known, _)| *known == name)
}

/// Whether a script may change the setting at all.
pub fn settable(name: &str) -> bool {
    name != "session.auto_start" && !name.starts_with("session.upload_progress.")
}

/// Sets a setting that a `session_start` option names.
pub(super) fn set_option(interp: &Interp, at: &str, name: &str, value: &[u8]) -> Result<bool> {
    if !is_setting(name) || !settable(name) {
        return Ok(false);
    }
    alter(interp, at, name, value)
}

/// Changes a setting while the script runs, if the value is accepted.
pub fn alter(interp: &Interp, at: &str, name: &str, value: &[u8]) -> Result<bool> {
    let session = interp.state::<Session>();
    // The rewriter's settings may change at any time.
    if name.starts_with("session.trans_sid_") {
        check(interp, at, name, value)?;
        session.altered.borrow_mut().push(name.to_string());
        interp.ini.set(name, value.to_vec());
        return Ok(true);
    }
    if interp.ini.get_bool("session.upload_progress.enabled") {
        return Err(interp.error("Session ini settings cannot be changed at runtime when session.upload_progress.enabled is On"));
    }
    if session.active.get() {
        session.already_started(interp, at, "Session ini settings cannot be changed when a session is active", false)?;
        return Ok(false);
    }
    if headers_sent(interp) {
        warn_sent(interp, at, "Session ini settings cannot be changed after headers have already been sent")?;
        return Ok(false);
    }
    if name == "session.save_handler" {
        match Module::named(value) {
            None => {
                let value = String::from_utf8_lossy(value);
                warn(interp, at, format!("Session save handler \"{value}\" cannot be found"))?;
                return Ok(false);
            }
            Some(Module::User) => {
                warn(interp, at, "Session save handler \"user\" cannot be set by ini_set()")?;
                return Ok(false);
            }
            Some(_) => session.default_module.set(session.module(interp)),
        }
    }
    if name == "session.save_path" && !value.is_empty() {
        // The directory is what follows the depth and the mode.
        let directory = value.splitn(3, |&b| b == b';').last().unwrap_or_default();
        let function = at.trim_end_matches("()");
        if !directory.is_empty() && !crate::ext::standard::file::basedir::allowed(interp, function, directory)? {
            return Ok(false);
        }
    }
    if !check(interp, at, name, value)? {
        return Ok(false);
    }
    interp.ini.set(name, value.to_vec());
    Ok(true)
}

/// At the end of the request PHP puts changed settings back, and checks them
/// again as it does so.
pub(super) fn restore(interp: &Interp) -> Result<()> {
    let altered = interp.state::<Session>().altered.take();
    for (index, name) in altered.iter().enumerate() {
        if altered[..index].contains(name) {
            continue;
        }
        if let Some(value) = interp.ini.initial(name) {
            check(interp, "PHP Request Shutdown", name, &value)?;
            interp.ini.restore(name);
        }
    }
    Ok(())
}

/// The checks that the command line's values get too. False if the value is
/// refused.
fn check(interp: &Interp, at: &str, name: &str, value: &[u8]) -> Result<bool> {
    let refuse = |message: String| warn(interp, at, message).map(|()| false);
    let deprecated = |message: &str| interp.diagnose(E_DEPRECATED, format!("{at}: {message}").as_bytes());
    let null_byte = value.contains(&0);
    match name {
        "session.save_path" | "session.cookie_path" | "session.cookie_domain" | "session.cache_limiter"
        | "session.referer_check"
            if null_byte =>
        {
            return refuse(format!("\"{name}\" must not contain null bytes"));
        }
        "session.name" => {
            let numeric = numeric::parse(value).is_some();
            if value.is_empty() || null_byte || numeric || value.iter().any(|b| b"=,;.[ \t\r\n\x0b\x0c".contains(b)) {
                let shown = String::from_utf8_lossy(value);
                return refuse(format!(
                    "session.name \"{shown}\" must not be numeric, empty, contain null bytes or any of the following characters \"=,;.[ \\t\\r\\n\\013\\014\""
                ));
            }
        }
        "session.serialize_handler" => {
            let known: [&[u8]; 3] = [b"php", b"php_binary", b"php_serialize"];
            if !known.iter().any(|k| k.eq_ignore_ascii_case(value)) {
                let shown = String::from_utf8_lossy(value);
                return refuse(format!("Serialization handler \"{shown}\" cannot be found"));
            }
        }
        "session.cookie_lifetime" => {
            const MAX: i64 = i64::MAX - i32::MAX as i64 - 1;
            let range = format!("session.cookie_lifetime must be between 0 and {MAX}");
            match numeric::parse(value) {
                Some(Number::Int(number)) if (0..=MAX).contains(&number) => {}
                Some(Number::Int(_)) => return refuse(range),
                // Digits too large for an integer.
                Some(_) if value.trim_ascii().iter().all(|&b| b.is_ascii_digit() || b == b'-') => return refuse(range),
                _ => return refuse("session.cookie_lifetime must be of type int".to_string()),
            }
        }
        "session.cookie_samesite" => {
            let known: [&[u8]; 4] = [b"Strict", b"Lax", b"None", b""];
            if !known.iter().any(|k| k.eq_ignore_ascii_case(value)) {
                return refuse("session.cookie_samesite must be \"Strict\", \"Lax\", \"None\", or \"\"".to_string());
            }
        }
        "session.gc_probability" if parse_quantity(value) < 0 => {
            return refuse("session.gc_probability must be greater than or equal to 0".to_string());
        }
        "session.gc_divisor" if parse_quantity(value) <= 0 => {
            return refuse("session.gc_divisor must be greater than 0".to_string());
        }
        "session.sid_length" => {
            let number = std::str::from_utf8(value).ok().and_then(|v| v.parse::<i64>().ok());
            if number != Some(32) {
                deprecated("session.sid_length INI setting is deprecated")?;
            }
            if !number.is_some_and(|n| (22..=256).contains(&n)) {
                return refuse("session.configuration \"session.sid_length\" must be between 22 and 256".to_string());
            }
        }
        "session.sid_bits_per_character" => {
            let number = std::str::from_utf8(value).ok().and_then(|v| v.parse::<i64>().ok());
            if number != Some(4) {
                deprecated("session.sid_bits_per_character INI setting is deprecated")?;
            }
            if !number.is_some_and(|n| (4..=6).contains(&n)) {
                return refuse("session.configuration \"session.sid_bits_per_character\" must be between 4 and 6".to_string());
            }
        }
        "session.use_only_cookies" if !parse_bool(value) => {
            deprecated("Disabling session.use_only_cookies INI setting is deprecated")?;
        }
        "session.use_trans_sid" if parse_bool(value) => {
            deprecated("Enabling session.use_trans_sid INI setting is deprecated")?;
        }
        "session.trans_sid_tags" if !value.starts_with(b"a=href,area=href,frame=src,form=") => {
            deprecated("Usage of session.trans_sid_tags INI setting is deprecated")?;
        }
        "session.trans_sid_hosts" if !value.is_empty() => {
            deprecated("Usage of session.trans_sid_hosts INI setting is deprecated")?;
        }
        "session.referer_check" if !value.is_empty() => {
            deprecated("Usage of session.referer_check INI setting is deprecated")?;
        }
        "session.upload_progress.freq" => {
            let number = parse_quantity(value);
            if number < 0 {
                return refuse("session.upload_progress.freq must be greater than or equal to 0".to_string());
            }
            if value.ends_with(b"%") && number > 100 {
                return refuse("session.upload_progress.freq must be less than or equal to 100%".to_string());
            }
        }
        _ => {}
    }
    Ok(true)
}

/// Checks what the command line set; a refused value gives way to the
/// default.
pub(super) fn check_startup(interp: &Interp) -> Result<()> {
    // The settings are of PHP's own startup, which may be told to say nothing.
    let quiet = !interp.ini.get_bool("display_startup_errors");
    let shown = quiet.then(|| interp.ini.set("display_errors", b"0".to_vec())).flatten();
    let checked = check_given(interp);
    if let Some(shown) = shown {
        interp.ini.set("display_errors", shown);
    }
    // PHP reports these before the response begins: headers are not yet sent.
    // (A web server's client has its response head by then, which stands.)
    interp.output.started.borrow_mut().take();
    if interp.sapi == Sapi::Cli {
        interp.output.sent.set(false);
    }
    checked
}

fn check_given(interp: &Interp) -> Result<()> {
    for &(name, default) in SETTINGS {
        // Handler names are only looked up when a session starts.
        if matches!(name, "session.save_handler" | "session.serialize_handler") {
            let user = interp.ini.configured(name).is_some_and(|v| v.eq_ignore_ascii_case(b"user"));
            if name == "session.save_handler" && user {
                interp.diagnose(E_ERROR, b"PHP Startup: Session save handler \"user\" cannot be set by ini_set()")?;
                interp.ini.set(name, default.into());
            }
            continue;
        }
        let Some(value) = interp.ini.configured(name) else {
            continue;
        };
        if !check(interp, "PHP Startup", name, &value)? {
            interp.ini.set(name, Ini::builtin(name).unwrap_or(default).into());
        }
    }
    Ok(())
}
