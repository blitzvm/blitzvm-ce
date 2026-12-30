//! Strings, numbers, booleans, dates and binary data.
//!
//! A close port of php-src ext/soap/php_encoding.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::{is_nil, Coder, Enc};
use crate::ext::soap::fail::{fail, Result};
use crate::ext::soap::sdl::{Codec, Encoder, TimeKind, Use};
use crate::ext::mbstring::base64_encode;
use crate::ext::soap::xml;
use crate::ext::standard::decode_base64;
use blitz_libxml::{Node, NodeType};
use blitz_runtime::numeric::{self, Number};
use blitz_runtime::Value;

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r')
}

/// The `replace` whitespace facet.
pub fn replace_space(text: &[u8]) -> Vec<u8> {
    text.iter().map(|&b| if matches!(b, b'\t' | b'\n' | b'\r') { b' ' } else { b }).collect()
}

/// The `collapse` whitespace facet.
pub fn collapse_space(text: &[u8]) -> Vec<u8> {
    text.split(|&b| is_space(b)).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(&b' ')
}

pub fn type_name(encoder: &Encoder) -> String {
    encoder.name.as_ref().map_or_else(|| "unknown".to_string(), |n| String::from_utf8_lossy(n).into_owned())
}

/// The one text or CDATA node an element of a simple type holds: `None` for
/// an empty one.
pub fn only_child(encoder: &Encoder, node: &Node) -> Result<Option<(NodeType, Vec<u8>)>> {
    let Some(child) = node.first_child() else { return Ok(None) };
    let kind = child.kind();
    if !matches!(kind, NodeType::Text | NodeType::CData) || child.next_sibling().is_some() {
        return Err(fail(format!(
            "Encoding: Type '{}' value must contain a single text or CDATA node",
            type_name(encoder)
        )));
    }
    Ok(Some((kind, child.content())))
}

fn invalid(encoder: &Encoder) -> crate::ext::soap::fail::Fail {
    fail(format!("Encoding: Invalid value for type '{}'", type_name(encoder)))
}

/// The bytes of a string that is not UTF-8, as the error shows them.
fn shown_invalid(text: &[u8]) -> String {
    let valid = match std::str::from_utf8(text) {
        Ok(_) => text.len(),
        Err(e) => e.valid_up_to(),
    };
    let mut shown = String::from_utf8_lossy(&text[..valid]).into_owned();
    if let Some(&bad) = text.get(valid) {
        shown.push_str(&format!("\\x{bad:02x}..."));
    }
    shown
}

impl Coder<'_> {
    /// The string a value is written as: an enum case stands for its value.
    pub(super) fn serialization_string(&mut self, value: &Value) -> Result<Vec<u8>> {
        if let Value::Object(object) = value {
            let class = self.interp.class_of(object);
            if class.is_enum() {
                if class.enum_backing.is_none() {
                    return Err(self.interp.value_error("Non-backed enums have no default serialization").into());
                }
                let backing = object.props.borrow().get_str("value").unwrap_or_default();
                return Ok(self.interp.to_string(&backing)?.to_vec());
            }
        }
        Ok(self.interp.to_string(value)?.to_vec())
    }

    fn serialization_long(&mut self, value: &Value) -> Result<i64> {
        if let Value::Object(object) = value {
            let class = self.interp.class_of(object);
            if class.is_enum() {
                return match object.props.borrow().get_str("value") {
                    Some(Value::Int(i)) => Ok(i),
                    Some(_) => Err(self.interp.value_error("String-backed enum cannot be serialized as int").into()),
                    None => Err(self.interp.value_error("Non-backed enums have no default serialization").into()),
                };
            }
        }
        Ok(blitz_runtime::convert::to_int(value))
    }

    /// Text from the document in the encoding PHP's strings are in.
    fn from_utf8(&self, text: Vec<u8>) -> Value {
        let converted = self.encoding.as_ref().and_then(|encoding| blitz_libxml::encode(&text, encoding));
        Value::str(converted.unwrap_or(text))
    }

    fn string_to_xml(&mut self, value: &Value) -> Result<Vec<u8>> {
        let text = self.serialization_string(value)?;
        let text = match self.encoding.as_ref().and_then(|encoding| blitz_libxml::decode(&text, encoding)) {
            Some(converted) => converted,
            None => text,
        };
        if std::str::from_utf8(&text).is_err() {
            return Err(fail(format!("Encoding: string '{}' is not a valid utf-8 string", shown_invalid(&text))));
        }
        Ok(text)
    }

    pub(super) fn scalar_to_xml(&mut self, encoder: &Enc, value: &Value, style: Use, parent: &Node) -> Result<Node> {
        if encoder.codec == Codec::List {
            return self.list_to_xml(encoder, value, style, parent);
        }
        let node = xml::append_element(parent, b"BOGUS");
        if value.is_null() {
            if style == Use::Encoded {
                self.set_nil(&node)?;
            }
            return Ok(node);
        }
        match encoder.codec {
            Codec::Long => {
                let text = match value {
                    Value::Float(f) if f.is_nan() => "NAN".to_string(),
                    Value::Float(f) if f.is_infinite() => if *f < 0.0 { "-INF" } else { "INF" }.to_string(),
                    Value::Float(f) => format!("{:.0}", f.floor()),
                    _ => self.serialization_long(value)?.to_string(),
                };
                xml::append_text(&node, text.as_bytes());
            }
            Codec::Double => {
                let text = self.interp.float_to_string(blitz_runtime::convert::to_float(value));
                xml::append_text(&node, text.as_bytes());
            }
            Codec::Bool => {
                let text: &[u8] = if blitz_runtime::convert::to_bool(value) { b"true" } else { b"false" };
                xml::append_text(&node, text);
            }
            Codec::Base64 => {
                let text = self.serialization_string(value)?;
                xml::append_text(&node, &base64_encode(&text));
            }
            Codec::HexBinary => {
                let text = self.serialization_string(value)?;
                let hex: String = text.iter().map(|b| format!("{b:02X}")).collect();
                xml::append_text(&node, hex.as_bytes());
            }
            Codec::Time(kind) if kind != TimeKind::Duration => self.time_to_xml(kind, value, &node)?,
            _ => {
                let text = self.string_to_xml(value)?;
                xml::append_text(&node, &text);
            }
        }
        if style == Use::Encoded {
            self.set_type_of(&node, encoder)?;
        }
        Ok(node)
    }

    fn time_to_xml(&mut self, kind: TimeKind, value: &Value, node: &Node) -> Result<()> {
        // What `date()` writes for a timestamp, and a `DateTime` for itself.
        let (stamp, object) = match kind {
            TimeKind::DateTime => ("Y-m-d\\TH:i:s", "Y-m-d\\TH:i:s.up"),
            TimeKind::Time => ("H:i:s", "H:i:s.up"),
            TimeKind::Date => ("Y-m-d", "Y-m-dp"),
            TimeKind::GYearMonth => ("Y-m", "Y-mp"),
            TimeKind::GYear => ("Y", "Yp"),
            TimeKind::GMonthDay => ("--m-d", "--m-dp"),
            TimeKind::GDay => ("---d", "---dp"),
            TimeKind::GMonth | TimeKind::Duration => ("--m--", "--m--p"),
        };
        match value {
            Value::Int(timestamp) => {
                // `Z` for every zone that is at UTC, whatever it is called.
                let format = format!("{stamp}P");
                let mut text = crate::ext::date::format_in_system_zone(self.interp, format.as_bytes(), *timestamp);
                if text.ends_with(b"+00:00") {
                    text.truncate(text.len() - 6);
                    text.push(b'Z');
                }
                xml::append_text(node, &text);
            }
            Value::String(text) => xml::append_text(node, text),
            Value::Object(date) if self.interp.instance_of_name(date.class_id(), b"DateTimeInterface") => {
                let text = self.interp.call_named_method(date, "format", vec![Value::str(object)])?;
                let text = self.interp.to_string(&text)?;
                xml::append_text(node, &text);
            }
            _ => {}
        }
        Ok(())
    }

    fn list_item(&mut self, list: &Enc, item: Option<Enc>, value: &Value, parent: &Node, out: &mut Vec<u8>) -> Result<()> {
        let dummy = self.to_xml(item.clone(), value, Use::Literal, parent)?;
        let text = dummy.first_child().filter(|c| c.kind() != NodeType::Element).map(|c| c.content());
        dummy.unlink();
        let Some(text) = text else {
            let union = list.schema_type.is_some_and(|id| {
                self.sdl.types[id].kind == crate::ext::soap::sdl::TypeKind::Union
            });
            return Err(fail(if union {
                format!("Encoding: Value does not match any member type of union type '{}'", type_name(list))
            } else {
                format!(
                    "Encoding: Failed to encode list item of type '{}' for list type '{}'",
                    item.as_deref().map_or_else(|| "unknown".to_string(), type_name),
                    type_name(list)
                )
            }));
        };
        if !out.is_empty() {
            out.push(b' ');
        }
        out.extend_from_slice(&text);
        Ok(())
    }

    /// A list, from an array of its items or from text that names them.
    pub(super) fn list_to_xml(&mut self, encoder: &Enc, value: &Value, style: Use, parent: &Node) -> Result<Node> {
        let item = encoder
            .schema_type
            .filter(|&id| self.sdl.types[id].kind == crate::ext::soap::sdl::TypeKind::List)
            .and_then(|id| self.sdl.types[id].elements.first().map(|(_, element)| *element))
            .and_then(|element| self.sdl.types[element].encoder)
            .map(|index| self.sdl.encoders[index].clone());
        let node = xml::append_element(parent, b"BOGUS");
        if value.is_null() {
            if style == Use::Encoded {
                self.set_nil(&node)?;
            }
            return Ok(node);
        }
        // A list is literal text: nothing in it can be referred to.
        let written = std::mem::take(&mut self.written);
        let mut out = Vec::new();
        match value {
            Value::Array(array) => {
                for value in array.values() {
                    self.list_item(encoder, item.clone(), &value, &node, &mut out)?;
                }
            }
            _ => {
                let text = collapse_space(&self.serialization_string(value)?);
                for word in text.split(|&b| b == b' ').filter(|w| !w.is_empty()) {
                    self.list_item(encoder, item.clone(), &Value::str(word), &node, &mut out)?;
                }
            }
        }
        self.written = written;
        xml::append_text(&node, &out);
        Ok(node)
    }

    pub(super) fn scalar_to_value(&mut self, encoder: &Enc, node: &Node) -> Result<Value> {
        if is_nil(node) {
            return Ok(Value::Null);
        }
        match encoder.codec {
            Codec::Bool => {
                let Some(first) = node.first_child() else { return Ok(Value::Null) };
                if first.kind() != NodeType::Text || first.next_sibling().is_some() {
                    return Err(fail(format!(
                        "Encoding: Type '{}' value must contain a single text or CDATA node",
                        type_name(encoder)
                    )));
                }
                let text = collapse_space(&first.content());
                let no = [&b""[..], b"0", b"f", b"false"].iter().any(|w| text.eq_ignore_ascii_case(w));
                Ok(Value::Bool(!no))
            }
            Codec::Long | Codec::Double => {
                let Some((kind, text)) = only_child(encoder, node)? else { return Ok(Value::Null) };
                if kind != NodeType::Text {
                    return Err(fail(format!(
                        "Encoding: Type '{}' value must contain a single text or CDATA node",
                        type_name(encoder)
                    )));
                }
                let text = collapse_space(&text);
                let number = numeric::number_prefix(&text).filter(|(_, used)| *used == text.len());
                match (number, encoder.codec) {
                    (Some((Number::Int(i), _)), Codec::Long) => Ok(Value::Int(i)),
                    (Some((number, _)), _) => Ok(Value::Float(number.to_f64())),
                    (None, Codec::Double) => {
                        let starts = |word: &[u8]| text.get(..word.len()).is_some_and(|s| s.eq_ignore_ascii_case(word));
                        if starts(b"NaN") {
                            Ok(Value::Float(f64::NAN))
                        } else if starts(b"INF") {
                            Ok(Value::Float(f64::INFINITY))
                        } else if starts(b"-INF") {
                            Ok(Value::Float(f64::NEG_INFINITY))
                        } else {
                            Err(invalid(encoder))
                        }
                    }
                    (None, _) => Err(invalid(encoder)),
                }
            }
            Codec::Base64 => {
                let Some((kind, mut text)) = only_child(encoder, node)? else { return Ok(Value::str("")) };
                if kind == NodeType::Text {
                    text = collapse_space(&text);
                }
                decode_base64(&text, false).map(Value::str).ok_or_else(|| invalid(encoder))
            }
            Codec::HexBinary => {
                let Some((kind, mut text)) = only_child(encoder, node)? else { return Ok(Value::str("")) };
                if kind == NodeType::Text {
                    text = collapse_space(&text);
                }
                if text.len() % 2 != 0 {
                    return Err(fail(format!(
                        "Encoding: Type '{}' value must contain an even number of hexadecimal digits",
                        type_name(encoder)
                    )));
                }
                let digit = |b: u8| (b as char).to_digit(16).map(|d| d as u8).ok_or_else(|| invalid(encoder));
                let mut out = Vec::with_capacity(text.len() / 2);
                for pair in text.chunks(2) {
                    out.push(digit(pair[0])? << 4 | digit(pair[1])?);
                }
                Ok(Value::str(out))
            }
            _ => {
                let Some((kind, text)) = only_child(encoder, node)? else { return Ok(Value::str("")) };
                let text = match (kind, encoder.codec) {
                    (NodeType::CData, _) => return Ok(Value::str(text)),
                    (_, Codec::String) => text,
                    (_, Codec::NormalizedString) => replace_space(&text),
                    _ => collapse_space(&text),
                };
                Ok(self.from_utf8(text))
            }
        }
    }
}
