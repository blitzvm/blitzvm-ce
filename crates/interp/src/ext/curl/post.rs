//! `CURLOPT_POSTFIELDS`: a body as given, or a multipart form of an array,
//! with the files `CURLFile` and `CURLStringFile` name.
//
// Follows `build_mime_structure_from_hash` of `ext/curl/interface.c` of
// php-src 8.6, Copyright (c) The PHP Group and Contributors, Modified BSD
// License (see THIRD_PARTY_NOTICES.md).

use super::handle::Handle;
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_curl::Part;
use blitz_runtime::{Array, Key, Object, Str, Value};

pub fn set(interp: &Interp, args: &Args, handle: &Handle, value: Value) -> Result<bool> {
    let code = match value {
        Value::Array(fields) if !fields.is_empty() => {
            let parts = parts(interp, args, handle, &fields)?;
            let Some(parts) = parts else { return Ok(false) };
            let code = handle.easy.set_form(&parts);
            let old = handle.options.borrow_mut().form.replace(fields);
            drop(old);
            code
        }
        Value::Array(_) => handle.easy.set_body(b""),
        other => {
            let body = interp.to_string(&other)?;
            handle.easy.set_body(&body)
        }
    };
    Ok(handle.saved(code))
}

/// The parts of the form; `None` when a file may not be read.
fn parts(interp: &Interp, args: &Args, handle: &Handle, fields: &Array) -> Result<Option<Vec<Part>>> {
    let mut parts = Vec::new();
    for (key, slot) in fields.iter() {
        let name = match key {
            Key::Int(number) => number.to_string().into_bytes(),
            Key::Str(name) => name.to_vec(),
        };
        let part = |name: &[u8], data: Vec<u8>| Part { name: name.to_vec(), data, filename: None, content_type: None };
        match slot.get() {
            Value::Object(object) if interp.instance_of_name(object.class_id(), b"CURLFile") => {
                let path = property(interp, &object, "name")?;
                let full = match path.is_empty() {
                    true => Vec::new(),
                    false => match crate::ext::standard::file::basedir::checked(interp, &args.function.name, &path)? {
                        Some(full) => full,
                        None => return Ok(None),
                    },
                };
                let read = interp.call_value(&Value::str(b"file_get_contents"), vec![Value::str(full)])?;
                let data = match read {
                    Value::String(data) => data.to_vec(),
                    _ => {
                        handle.unreadable.set(true);
                        Vec::new()
                    }
                };
                let mime = property(interp, &object, "mime")?;
                let posted = property(interp, &object, "postname")?;
                parts.push(Part {
                    filename: Some(if posted.is_empty() { path.to_vec() } else { posted.to_vec() }),
                    content_type: Some(if mime.is_empty() { b"application/octet-stream".to_vec() } else { mime.to_vec() }),
                    ..part(&name, data)
                });
            }
            Value::Object(object) if interp.instance_of_name(object.class_id(), b"CURLStringFile") => {
                let filename = property(interp, &object, "postname")?;
                let content_type = property(interp, &object, "mime")?;
                let data = property(interp, &object, "data")?;
                parts.push(Part {
                    filename: Some(filename.to_vec()),
                    content_type: Some(content_type.to_vec()),
                    ..part(&name, data.to_vec())
                });
            }
            Value::Array(values) => {
                for (_, value) in values.iter() {
                    let text = interp.to_string(&value.get())?;
                    parts.push(part(&name, text.to_vec()));
                }
            }
            value => {
                let text = interp.to_string(&value)?;
                parts.push(part(&name, text.to_vec()));
            }
        }
    }
    Ok(Some(parts))
}

fn property(interp: &Interp, object: &Object, name: &str) -> Result<Str> {
    let value = interp.read_property(object, &Str::new(name.as_bytes().to_vec()))?;
    interp.to_string(&value)
}
