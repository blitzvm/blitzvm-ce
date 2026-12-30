//! The three formats of `session.serialize_handler`.
//
// A close port of the serializers in `ext/session/session.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Sascha Schumann, Andrei Zmievski and
// others.

use super::{destroy_session, warn, Session};
use crate::control::{Result, Unwind};
use crate::ext::standard::serialize::{self, Sequence};
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Slot, Value};

#[derive(Clone, Copy)]
pub(super) enum Format {
    /// "name|value" for each variable.
    Php,
    /// The length of the name in one byte, the name and the value.
    Binary,
    /// The whole array as `serialize` writes it.
    Serialize,
}

/// The longest name the binary format holds.
const BINARY_MAX: usize = 127;

pub(super) fn current(interp: &Interp) -> Option<Format> {
    let name = interp.ini.get("session.serialize_handler").unwrap_or_default().to_ascii_lowercase();
    match name.as_slice() {
        b"php" => Some(Format::Php),
        b"php_binary" => Some(Format::Binary),
        b"php_serialize" => Some(Format::Serialize),
        _ => None,
    }
}

/// `$_SESSION` as data; `None`, after a warning, if it cannot be written.
pub(super) fn encode(interp: &Interp, at: &str) -> Result<Option<Vec<u8>>> {
    let Some(array) = interp.state::<Session>().array() else {
        warn(interp, at, "Cannot encode non-existent session")?;
        return Ok(None);
    };
    let Some(format) = current(interp) else {
        return Ok(None);
    };
    // The upload progress writes back objects it did not restore
    // (`php_session_serialize_init`).
    let kept = interp.state::<Session>().updating.get();
    if let Format::Serialize = format {
        let array = Value::Array(array);
        let written = if kept {
            serialize::serialize_kept(interp, &array)?
        } else {
            serialize::serialize_value(interp, &array)?
        };
        return Ok(Some(written));
    }
    let mut names = Vec::new();
    let mut members = Array::new();
    let mut invalid = None;
    for (key, slot) in array.iter() {
        let name = match key {
            Key::Int(number) => {
                warn(interp, at, format!("Skipping numeric key {number}"))?;
                continue;
            }
            Key::Str(name) => name,
        };
        match format {
            Format::Binary if name.len() > BINARY_MAX => continue,
            Format::Php if name.contains(&b'|') => {
                invalid = Some(name.clone());
                break;
            }
            _ => {}
        }
        names.push(name.clone());
        members.set_slot(key.clone(), slot.clone());
    }
    let written = serialize::serialize_members(interp, &members, kept);
    if let Some(name) = &invalid {
        // Said before an exception that writing the values before it raised.
        let message = [b"Failed to write session data. Data contains invalid key \"".as_slice(), name, b"\""].concat();
        warn(interp, at, message)?;
    }
    let written = written?;
    if invalid.is_some() {
        return Ok(None);
    }
    let mut data = Vec::new();
    for (name, value) in names.iter().zip(written) {
        if let Format::Binary = format {
            data.push(name.len() as u8);
        }
        data.extend_from_slice(name);
        if let Format::Php = format {
            data.push(b'|');
        }
        data.extend(value);
    }
    Ok(Some(data))
}

/// Fills `$_SESSION` from data. Data that cannot be read destroys the session.
pub(super) fn decode(interp: &Interp, at: &str, data: &[u8]) -> Result<bool> {
    let session = interp.state::<Session>();
    let Some(format) = current(interp) else {
        return Ok(false);
    };
    let decoded = match format {
        Format::Serialize => decode_array(interp, at, data),
        Format::Php | Format::Binary => decode_members(interp, at, format, data),
    };
    if matches!(decoded, Ok(true)) {
        return Ok(true);
    }
    // The session goes, its stored data with it, whether reading failed or a
    // method threw (`php_session_cancel_decode`).
    destroy_session(interp, at)?;
    session.track(interp);
    let message = "Failed to decode session object. Session has been destroyed";
    match decoded {
        Ok(decoded) => {
            warn(interp, at, message)?;
            Ok(decoded)
        }
        Err(Unwind::Exit) if interp.exit_status.get() == 255 => {
            interp.outside_script();
            warn(interp, "Unknown", message)?;
            Err(Unwind::Exit)
        }
        Err(thrown) => {
            warn(interp, at, message)?;
            Err(thrown)
        }
    }
}

/// The values of session data. The upload progress is written before the
/// script runs, so no class is looked up for it
/// (`php_session_unserialize_init`).
fn sequence<'a>(interp: &'a Interp, at: &'a str, data: &'a [u8]) -> Sequence<'a> {
    let mut sequence = Sequence::new(interp, at, data);
    if interp.state::<Session>().updating.get() {
        sequence.keep_incomplete();
    }
    sequence
}

fn decode_array(interp: &Interp, at: &str, data: &[u8]) -> Result<bool> {
    let mut sequence = sequence(interp, at, data);
    let read = sequence.read(0)?;
    let succeeded = read.is_some();
    let cells = read.map(|(cell, _)| cell).into_iter().collect();
    sequence.finish(cells, |values| {
        let value = values.into_iter().next().map(|slot| slot.get()).filter(|v| !v.is_null());
        let old = interp.state::<Session>().vars().replace(value.unwrap_or_else(|| Value::array(Array::new())));
        drop(old);
    })?;
    Ok(succeeded || data.is_empty())
}

fn decode_members(interp: &Interp, at: &str, format: Format, data: &[u8]) -> Result<bool> {
    let mut sequence = sequence(interp, at, data);
    let mut names = Vec::new();
    let mut cells = Vec::new();
    let mut position = 0;
    let mut succeeded = true;
    while position < data.len() {
        let (name, value_at) = match format {
            Format::Binary => {
                let length = usize::from(data[position]) & BINARY_MAX;
                if position + length >= data.len() {
                    succeeded = false;
                    break;
                }
                (&data[position + 1..position + 1 + length], position + 1 + length)
            }
            _ => match data[position..].iter().position(|&b| b == b'|') {
                Some(length) => (&data[position..position + length], position + length + 1),
                None => {
                    succeeded = false;
                    break;
                }
            },
        };
        let Some((cell, next)) = sequence.read(value_at)? else {
            succeeded = false;
            break;
        };
        let name = Key::from_bytes(name);
        store(interp, std::iter::once((name.clone(), Slot::Ref(cell.clone()))));
        names.push(name);
        cells.push(cell);
        position = next;
    }
    sequence.finish(cells, |values| {
        store(interp, names.into_iter().zip(values));
    })?;
    Ok(succeeded)
}

fn store(interp: &Interp, values: impl Iterator<Item = (Key, Slot)>) {
    let cell = interp.state::<Session>().vars();
    let mut target = cell.borrow_mut();
    if let Value::Array(array) = &mut *target {
        let array = std::rc::Rc::make_mut(array);
        for (name, value) in values {
            array.set_slot(name, value);
        }
    }
}
