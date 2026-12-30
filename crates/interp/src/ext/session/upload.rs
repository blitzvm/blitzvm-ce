//! `session.upload_progress`: what a `multipart/form-data` request uploads is
//! noted in the session of its client.
//
// Follows `php_session_rfc1867_callback` of `ext/session/session.c` of
// php-src 8.6, Copyright (c) The PHP Group and Contributors, Modified BSD
// License (see THIRD_PARTY_NOTICES.md). The body is in memory and parsed before
// this runs, so only the first and the last state of the progress are written.

use super::{AT_STARTUP, Session, flush, forget, global_entry, initialize};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Str, Value};
use std::rc::Rc;

/// A part of a form, as the parser met it.
pub(crate) enum Part {
    Field { name: Vec<u8>, value: Vec<u8> },
    File(Upload),
}

pub(crate) struct Upload {
    pub field: Vec<u8>,
    pub filename: Vec<u8>,
    /// Empty when no temporary file was made.
    pub path: Vec<u8>,
    pub error: i64,
    pub length: usize,
}

/// The parts of the request's body and its length, kept until the session
/// extension starts.
pub(crate) fn uploaded(interp: &Interp, parts: Vec<Part>, length: usize) {
    *interp.state::<Session>().uploads.borrow_mut() = Some((parts, length));
}

fn text(interp: &Interp, global: &[u8], name: &[u8]) -> Option<Str> {
    match global_entry(interp, global, name) {
        Some(Value::String(text)) => Some(text),
        _ => None,
    }
}

fn entry(upload: &Upload, time: i64) -> Value {
    let mut file = Array::new();
    file.set_str("field_name", Value::str(upload.field.clone()));
    file.set_str("name", Value::str(upload.filename.clone()));
    let path = (!upload.path.is_empty()).then(|| Value::str(upload.path.clone()));
    file.set_str("tmp_name", path.unwrap_or_default());
    file.set_str("error", Value::Int(upload.error));
    file.set_str("done", true);
    file.set_str("start_time", time);
    file.set_str("bytes_processed", upload.length as i64);
    Value::array(file)
}

/// Puts the progress in the session, or takes it out, and saves.
fn update(interp: &Interp, id: &Str, key: &Key, progress: Option<Value>) -> Result<()> {
    let session = interp.state::<Session>();
    session.updating.set(true);
    let updated = write(interp, &session, id, key, progress);
    session.updating.set(false);
    updated
}

fn write(interp: &Interp, session: &Session, id: &Str, key: &Key, progress: Option<Value>) -> Result<()> {
    *session.id.borrow_mut() = Some(id.clone());
    session.send_cookie.set(false);
    if !initialize(interp, AT_STARTUP)? || !session.active.get() {
        return Ok(());
    }
    if let Value::Array(vars) = &mut *session.vars().borrow_mut() {
        let vars = Rc::make_mut(vars);
        match progress {
            Some(progress) => vars.set(key.clone(), progress),
            None => {
                vars.remove(key);
            }
        }
    }
    flush(interp, AT_STARTUP, true)?;
    Ok(())
}

/// Whether the session was touched.
pub(super) fn record(interp: &Interp) -> Result<bool> {
    let Some((parts, length)) = interp.state::<Session>().uploads.borrow_mut().take() else {
        return Ok(false);
    };
    if !interp.ini.get_bool("session.upload_progress.enabled") {
        return Ok(false);
    }
    let setting = |name| interp.ini.get(name).unwrap_or_default();
    let session_name = setting("session.name");
    let field_name = setting("session.upload_progress.name");
    let prefix = setting("session.upload_progress.prefix");
    let use_cookies = interp.ini.get_bool("session.use_cookies");
    let only_cookies = interp.ini.get_bool("session.use_only_cookies");

    let mut id: Option<Str> = None;
    let mut key: Option<Vec<u8>> = None;
    let mut files = Vec::new();
    for part in parts {
        match part {
            Part::Field { name, value } => {
                if (id.is_some() && key.is_some()) || value.is_empty() {
                    continue;
                }
                if !only_cookies && name == session_name {
                    id = Some(Rc::new(value));
                } else if name == field_name {
                    key = Some([prefix.as_slice(), &value].concat());
                    // `php_session_rfc1867_early_find_sid`
                    let cookie = use_cookies.then(|| text(interp, b"_COOKIE", &session_name)).flatten();
                    let get = || (!only_cookies).then(|| text(interp, b"_GET", &session_name)).flatten();
                    if let Some(found) = cookie.or_else(get) {
                        id = Some(found);
                    }
                }
            }
            Part::File(upload) => {
                if id.is_some() && key.is_some() {
                    files.push(upload);
                }
            }
        }
    }
    let (Some(id), Some(key)) = (id, key) else { return Ok(false) };
    if files.is_empty() {
        return Ok(false);
    }

    let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let time = time.as_secs() as i64;
    let progress = |files: &[Upload], done: bool| {
        let mut data = Array::new();
        data.set_str("start_time", time);
        data.set_str("content_length", length as i64);
        data.set_str("bytes_processed", length as i64);
        data.set_str("done", done);
        data.set_str("files", Value::array(Array::from_values(files.iter().map(|file| entry(file, time)))));
        Value::array(data)
    };
    let key = Key::from_bytes(&key);
    update(interp, &id, &key, Some(progress(&files[..1], false)))?;
    let last = (!interp.ini.get_bool("session.upload_progress.cleanup")).then(|| progress(&files, true));
    update(interp, &id, &key, last)?;

    // The script's session starts afresh.
    forget(interp, AT_STARTUP)?;
    let session = interp.state::<Session>();
    session.define_sid.set(false);
    session.send_cookie.set(false);
    Ok(true)
}
