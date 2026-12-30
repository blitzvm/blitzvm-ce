//! The properties of `XMLReader`: read from the reader, never written.
//!
//! Follows `ext/xmlreader/php_xmlreader.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::state_of;
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_libxml::{Number, Reader, Text};
use blitz_runtime::{Array, Key, Object, Str, Value};

/// What a property is read from.
enum Kind {
    Int(Number),
    Bool(Number),
    String(Text),
}

const PROPERTIES: [(&str, Kind); 14] = [
    ("attributeCount", Kind::Int(Number::AttributeCount)),
    ("baseURI", Kind::String(Text::BaseUri)),
    ("depth", Kind::Int(Number::Depth)),
    ("hasAttributes", Kind::Bool(Number::HasAttributes)),
    ("hasValue", Kind::Bool(Number::HasValue)),
    ("isDefault", Kind::Bool(Number::IsDefault)),
    ("isEmptyElement", Kind::Bool(Number::IsEmptyElement)),
    ("localName", Kind::String(Text::LocalName)),
    ("name", Kind::String(Text::Name)),
    ("namespaceURI", Kind::String(Text::NamespaceUri)),
    ("nodeType", Kind::Int(Number::NodeType)),
    ("prefix", Kind::String(Text::Prefix)),
    ("value", Kind::String(Text::Value)),
    ("xmlLang", Kind::String(Text::XmlLang)),
];

/// The value from the reader, or what it is without one; `None` when the
/// reader cannot say.
fn value(reader: Option<&Reader>, kind: &Kind) -> Option<Value> {
    let number = |n: &Number| match reader {
        Some(reader) => Some(reader.number(*n)).filter(|&v| v != -1),
        None => Some(0),
    };
    Some(match kind {
        Kind::Int(n) => Value::Int(i64::from(number(n)?)),
        Kind::Bool(n) => Value::Bool(number(n)? != 0),
        Kind::String(t) => Value::str(reader.map(|r| r.text(*t)).unwrap_or_default()),
    })
}

fn read(object: &Object, kind: &Kind) -> Option<Value> {
    let state = state_of(object);
    let open = state.as_ref().and_then(|state| state.0.try_borrow().ok());
    value(open.as_ref().and_then(|open| open.as_ref()).map(|open| &open.reader), kind)
}

/// Whether a declared property of the class named is one of these.
fn owns(interp: &Interp, class_id: usize, name: &[u8]) -> Option<&'static Kind> {
    let (_, kind) = PROPERTIES.iter().find(|(known, _)| known.as_bytes() == name)?;
    (interp.class(class_id).name.as_slice() == b"XMLReader").then_some(kind)
}

/// The value of `name`, if the class that declared it is `XMLReader`.
pub fn property(interp: &Interp, object: &Object, class_id: usize, name: &[u8]) -> Option<Result<Value>> {
    let kind = owns(interp, class_id, name)?;
    Some(read(object, kind).ok_or_else(|| interp.error("Failed to read property because no XML data has been read yet")))
}

/// The error of writing or unsetting one of the properties.
pub fn refuse_change(interp: &Interp, object: &Object, class_id: usize, name: &[u8], what: &str) -> Option<Unwind> {
    owns(interp, class_id, name)?;
    let class = interp.class_of(object);
    Some(interp.error(format!("Cannot {what} {}", interp.property_text(&class, name))))
}

/// `var_dump` shows what can be read and then throws for what cannot, as the
/// read handler does while the properties are collected.
pub fn dump_failure(interp: &Interp, object: &Object) -> Option<Unwind> {
    if !interp.instance_of_name(object.class_id(), b"XMLReader") {
        return None;
    }
    PROPERTIES
        .iter()
        .any(|(_, kind)| read(object, kind).is_none())
        .then(|| interp.error("Failed to read property because no XML data has been read yet"))
}

/// What `var_dump` shows: the stored properties, then these.
pub fn debug_properties(interp: &Interp, object: &Object) -> Option<Array> {
    if !interp.instance_of_name(object.class_id(), b"XMLReader") {
        return None;
    }
    let mut shown = crate::ext::date::shown_properties(object);
    for (name, kind) in &PROPERTIES {
        // A declared property without storage of its own is listed once, last.
        shown.remove(&Key::from_str_value(&Str::new(name.as_bytes().to_vec())));
        if let Some(value) = read(object, kind) {
            shown.set_str(name, value);
        }
    }
    Some(shown)
}
