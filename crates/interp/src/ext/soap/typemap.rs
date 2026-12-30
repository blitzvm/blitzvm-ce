//! The `typemap` option: types whose conversion the script does itself.
//!
//! A close port of php-src ext/soap/soap.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::encoding::{encoder_by_key, encoder_of, Enc, TypeMap};
use super::sdl::{Codec, Encoder, Sdl, UserMap};
use super::types::UNKNOWN;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use std::rc::Rc;

pub fn create(interp: &Interp, sdl: &Sdl, entries: &Array) -> Result<Option<TypeMap>> {
    let mut typemap = TypeMap::new();
    for entry in entries.values() {
        let Value::Array(entry) = entry else {
            return Err(interp.type_error(format!(
                "SoapHeader::__construct(): \"typemap\" option must be of type array, {} given",
                entry.type_name()
            )));
        };
        let text = |name: &str| match entry.get(&Key::from(name)) {
            Some(Value::String(text)) => Some(text.to_vec()),
            _ => None,
        };
        let Some(type_name) = text("type_name") else { continue };
        let type_ns = text("type_ns");
        let found: Option<Enc> = match &type_ns {
            Some(type_ns) => encoder_of(sdl, type_ns, &type_name),
            None => encoder_by_key(sdl, &type_name),
        };
        let mut encoder = match &found {
            Some(found) => (**found).clone(),
            None => Encoder {
                code: UNKNOWN,
                name: Some(type_name.clone()),
                ns: type_ns.clone(),
                schema_type: None,
                codec: Codec::Guess,
                user: None,
            },
        };
        let mut user = encoder.user.take().unwrap_or(UserMap { to_xml: None, from_xml: None });
        if let Some(callback) = entry.get(&Key::from("to_xml")) {
            user.to_xml = Some(callback);
        }
        if let Some(callback) = entry.get(&Key::from("from_xml")) {
            user.from_xml = Some(callback);
        }
        encoder.user = Some(user);
        let key = match &type_ns {
            Some(type_ns) => [type_ns.as_slice(), b":", &type_name].concat(),
            None => type_name,
        };
        typemap.insert(key, Rc::new(encoder));
    }
    Ok((!typemap.is_empty()).then_some(typemap))
}
