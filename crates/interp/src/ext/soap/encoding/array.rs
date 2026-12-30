//! SOAP arrays, and the Apache map for arrays with keys of their own.
//!
//! A close port of php-src ext/soap/php_encoding.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::object::code_of;
use super::{encoder_by_key, encoder_of, is_nil, Coder, Enc};
use crate::ext::soap::fail::{fail, Result};
use crate::ext::soap::ns;
use crate::ext::soap::sdl::{SchemaType, TypeId, Use};
use crate::ext::soap::types::*;
use crate::ext::soap::xml;
use blitz_libxml::{Node, Ns};
use blitz_runtime::{Array, Key, Value};
use std::rc::Rc;

/// The `SOAP_USE_XSI_ARRAY_TYPE` feature.
const XSI_ARRAY_TYPE: i64 = 4;

/// The number of dimensions of an `arrayType` such as `[2,3]`.
fn dimensions(text: &[u8]) -> usize {
    1 + text.iter().take_while(|&&b| b != b']').filter(|&&b| b == b',').count()
}

fn add_digit(position: i64, digit: u8) -> Result<i64> {
    let next = position.saturating_mul(10) + i64::from(digit - b'0');
    if next > i64::from(i32::MAX) {
        return Err(fail("Encoding: array index out of range"));
    }
    Ok(next)
}

/// Reads `1,2]` into `positions`.
fn positions_of(text: &[u8], positions: &mut [i64]) -> Result<()> {
    positions.fill(0);
    let mut at = 0;
    for &b in text.iter().take_while(|&&b| b != b']') {
        if at >= positions.len() {
            break;
        }
        if b.is_ascii_digit() {
            positions[at] = add_digit(positions[at], b)?;
        } else if b == b',' {
            at += 1;
        }
    }
    Ok(())
}

/// Reads a SOAP 1.2 `arraySize` such as `* 3`.
fn array_size(text: &[u8]) -> Result<Vec<i64>> {
    let start = text.iter().position(|&b| b.is_ascii_digit() || b == b'*').unwrap_or(text.len());
    let mut sizes = Vec::new();
    let mut rest = &text[start..];
    if rest.first() == Some(&b'*') {
        sizes.push(0);
        rest = &rest[1..];
    }
    let mut in_number = false;
    for &b in rest {
        if b.is_ascii_digit() {
            if !in_number {
                sizes.push(0);
                in_number = true;
            }
            if let Some(last) = sizes.last_mut() {
                *last = add_digit(*last, b)?;
            }
        } else if b == b'*' {
            return Err(fail("Encoding: '*' may only be first arraySize value in list"));
        } else {
            in_number = false;
        }
    }
    if sizes.is_empty() {
        sizes.push(0);
    }
    Ok(sizes)
}

fn joined(numbers: &[i64], separator: &str) -> String {
    numbers.iter().map(i64::to_string).collect::<Vec<_>>().join(separator)
}

/// Puts a value at the position of a many-dimensional array.
fn put(array: &mut Array, position: &[i64], value: Value) {
    let Some((&first, rest)) = position.split_first() else { return };
    let key = Key::Int(first);
    if rest.is_empty() {
        array.set(key, value);
        return;
    }
    let mut inner = match array.get(&key) {
        Some(Value::Array(inner)) => inner,
        _ => Rc::new(Array::new()),
    };
    // Taken out, so that the copy made to write it is the only one.
    array.set(key.clone(), Value::Null);
    put(Rc::make_mut(&mut inner), rest, value);
    array.set(key, Value::Array(inner));
}

/// What the elements of an array are written with.
struct Items {
    /// The declaration that names them.
    named: Option<TypeId>,
    encoder: Option<Enc>,
    ns: Option<Ns>,
}

/// The `wsdl:` attribute of the schema's `soap-enc:` attribute, giving the
/// namespace and the value.
fn declared<'a>(schema: &'a SchemaType, encoding: &[u8], name: &[u8]) -> Option<&'a (Option<Vec<u8>>, Vec<u8>)> {
    let attribute = schema.attribute(&[encoding, b":", name].concat())?;
    attribute.extra.get(&[ns::WSDL, b":", name].concat())
}

impl Coder<'_> {
    /// The only element declaration of an array type.
    fn only_element(&self, schema: &SchemaType) -> Option<(TypeId, Enc)> {
        let [(_, element)] = schema.elements.as_slice() else { return None };
        let encoder = self.sdl.types[*element].encoder?;
        Some((*element, self.sdl.encoders[encoder].clone()))
    }

    /// The encoder all values of an array share, and its name.
    fn item_type(&mut self, node: &Node, array: &Array) -> Result<(Option<Enc>, Vec<u8>)> {
        let mut common: Option<(i64, Option<Vec<u8>>, Option<Vec<u8>>)> = None;
        let mut mixed = false;
        for value in array.values() {
            let current = match &value {
                Value::Object(var) if self.interp.instance_of_name(var.class_id(), b"SoapVar") => {
                    let property = |name: &str| var.props.borrow().get_str(name).unwrap_or_default();
                    let text = |name: &str| match property(name) {
                        Value::String(s) => Some(s.to_vec()),
                        _ => None,
                    };
                    let Value::Int(mut code) = property("enc_type") else {
                        return Err(fail("Encoding: SoapVar has no 'enc_type' property"));
                    };
                    if code == UNKNOWN {
                        code = code_of(&property("enc_value"));
                    }
                    (code, text("enc_stype"), text("enc_ns"))
                }
                Value::Array(inner) if !inner.is_list() => (APACHE_MAP, None, None),
                other => (code_of(other), None, None),
            };
            if common.as_ref().is_some_and(|previous| *previous != current) {
                mixed = true;
                break;
            }
            common = Some(current);
        }
        match common {
            Some((code, stype, type_ns)) if !mixed => match stype {
                Some(stype) => {
                    let mut name = Vec::new();
                    let found = match &type_ns {
                        Some(type_ns) => {
                            let ns = self.add_ns(node, type_ns);
                            name.extend_from_slice(ns.prefix.as_deref().unwrap_or_default());
                            name.push(b':');
                            encoder_of(&self.sdl, type_ns, &stype)
                        }
                        None => encoder_by_key(&self.sdl, &stype),
                    };
                    name.extend_from_slice(&stype);
                    Ok((found, name))
                }
                None => {
                    let encoder = self.default_encoder(code)?;
                    let name = self.type_name(
                        node,
                        encoder.ns.as_deref(),
                        encoder.name.as_deref().unwrap_or_default(),
                    );
                    Ok((Some(encoder), name))
                }
            },
            _ => Ok((Some(self.default_encoder(XSD_ANYTYPE)?), b"xsd:anyType".to_vec())),
        }
    }

    pub(super) fn php_array_to_xml(&mut self, value: &Value, style: Use, parent: &Node) -> Result<Node> {
        let code = match value {
            Value::Array(array) if !array.is_list() => APACHE_MAP,
            Value::Array(_) => SOAP_ENC_ARRAY,
            _ => IS_NULL,
        };
        let encoder = self.default_encoder(code)?;
        self.to_xml(Some(encoder), value, style, parent)
    }

    fn set_array_type_of(&mut self, node: &Node, encoder: &Enc) -> Result<()> {
        if self.features & XSI_ARRAY_TYPE != 0 {
            let href = if self.version == 1 { ns::SOAP_1_1_ENCODING } else { ns::SOAP_1_2_ENCODING };
            self.set_type(node, Some(href), b"Array")
        } else {
            self.set_type_of(node, encoder)
        }
    }

    /// Marks an array as being written, so that one that holds itself ends.
    fn enter(&mut self, array: &Rc<Array>) -> Result<()> {
        let address = Rc::as_ptr(array);
        if self.open_arrays.contains(&address) {
            return Err(self.interp.value_error("Recursive array cannot be encoded").into());
        }
        self.open_arrays.push(address);
        Ok(())
    }

    fn item_element(&mut self, node: &Node, value: Option<&Value>, items: &Items, style: Use) -> Result<()> {
        let child = match value {
            Some(value) => {
                let encoder = match &items.encoder {
                    Some(encoder) => encoder.clone(),
                    None => self.default_encoder(code_of(value))?,
                };
                self.to_xml(Some(encoder), value, style, node)?
            }
            None => xml::append_element(node, b"BOGUS"),
        };
        let literal_name = items.encoder.as_ref().filter(|_| style == Use::Literal).and_then(|e| e.name.clone());
        if let Some(named) = items.named {
            child.set_name(&self.sdl.types[named].name);
        } else if let Some(name) = literal_name {
            child.set_name(&name);
            match &items.ns {
                Some(ns) => {
                    child.use_ns(ns.prefix.as_deref(), &ns.href);
                }
                None => child.clear_ns(),
            }
        } else {
            child.set_name(b"item");
        }
        Ok(())
    }

    /// Writes the values of `data`, one dimension at a time, padding with
    /// empty elements up to the declared sizes.
    fn array_items(&mut self, node: &Node, items: &Items, sizes: &[i64], data: Option<&Value>, style: Use) -> Result<()> {
        let Some((&size, inner)) = sizes.split_first() else { return Ok(()) };
        let mut count = 0;
        if let Some(Value::Array(array)) = data {
            self.enter(array)?;
            for value in array.values() {
                if count >= size {
                    break;
                }
                if inner.is_empty() {
                    self.item_element(node, Some(&value), items, style)?;
                } else {
                    self.array_items(node, items, inner, Some(&value), style)?;
                }
                count += 1;
            }
            self.open_arrays.pop();
        }
        while count < size {
            if inner.is_empty() {
                self.item_element(node, None, items, style)?;
            } else {
                self.array_items(node, items, inner, None, style)?;
            }
            count += 1;
        }
        Ok(())
    }

    pub(super) fn array_to_xml(&mut self, encoder: &Enc, value: &Value, style: Use, parent: &Node) -> Result<Node> {
        let node = xml::append_element(parent, b"BOGUS");
        if value.is_null() {
            if style == Use::Encoded {
                self.set_nil(&node)?;
                self.set_array_type_of(&node, encoder)?;
            }
            return Ok(node);
        }
        let mut value = value.clone();
        if let Value::Object(object) = &value
            && self.interp.instance_of_name(object.class_id(), b"Traversable")
        {
            let mut array = Array::new();
            for (key, item) in self.interp.iterate_all(object)? {
                let key = self.interp.array_key(&key)?;
                array.set(key, item);
            }
            value = Value::array(array);
        }
        if let Value::Array(array) = &value {
            let array = array.clone();
            let count = array.len() as i64;
            let sdl = self.sdl.clone();
            let schema = encoder.schema_type.map(|id| &sdl.types[id]);
            let mut items = Items { named: None, encoder: None, ns: None };
            let mut type_name;
            let mut sizes = vec![count];
            let soap_1_1 = schema.and_then(|s| declared(s, ns::SOAP_1_1_ENCODING, b"arrayType"));
            let item_type = schema.and_then(|s| declared(s, ns::SOAP_1_2_ENCODING, b"itemType"));
            let size = schema.and_then(|s| declared(s, ns::SOAP_1_2_ENCODING, b"arraySize"));
            let element = schema.and_then(|s| self.only_element(s)).filter(|(_, e)| e.name.is_some());
            if let Some((type_ns, text)) = soap_1_1 {
                let mut text = text.as_slice();
                if let Some(open) = text.iter().rposition(|&b| b == b'[') {
                    let dimension = dimensions(&text[open + 1..]);
                    text = &text[..open];
                    // Each further size is that of the first value below.
                    let mut first = Some(value.clone());
                    for _ in 1..dimension {
                        first = match &first {
                            Some(Value::Array(a)) => a.values().next(),
                            _ => None,
                        };
                        sizes.push(match &first {
                            Some(Value::Array(a)) => a.len() as i64,
                            _ => 0,
                        });
                    }
                }
                match type_ns {
                    Some(type_ns) => {
                        items.encoder = encoder_of(&sdl, type_ns, text);
                        type_name = self.type_name(&node, Some(type_ns), text);
                    }
                    None => type_name = text.to_vec(),
                }
            } else if let Some((type_ns, text)) = item_type {
                match type_ns {
                    Some(type_ns) => {
                        items.encoder = encoder_of(&sdl, type_ns, text);
                        type_name = self.type_name(&node, Some(type_ns), text);
                    }
                    None => type_name = text.clone(),
                }
                if let Some((_, size)) = size {
                    sizes = array_size(size)?;
                    if sizes[0] == 0 {
                        sizes[0] = count;
                    }
                }
            } else {
                if let Some((_, size)) = size {
                    sizes = array_size(size)?;
                    if sizes[0] == 0 {
                        sizes[0] = count;
                    }
                }
                match element {
                    Some((named, found)) => {
                        items.named = Some(named);
                        type_name = self.type_name(&node, found.ns.as_deref(), found.name.as_deref().unwrap_or_default());
                        items.encoder = Some(found);
                    }
                    None => (items.encoder, type_name) = self.item_type(&node, &array)?,
                }
            }
            if style == Use::Encoded {
                if self.version == 1 {
                    if type_name == b"xsd:anyType" {
                        type_name = b"xsd:ur-type".to_vec();
                    }
                    let text = [type_name.as_slice(), b"[", joined(&sizes, ",").as_bytes(), b"]"].concat();
                    self.set_ns_prop(&node, ns::SOAP_1_1_ENCODING, "arrayType", &text)?;
                } else {
                    self.set_ns_prop(&node, ns::SOAP_1_2_ENCODING, "itemType", &type_name)?;
                    self.set_ns_prop(&node, ns::SOAP_1_2_ENCODING, "arraySize", joined(&sizes, " ").as_bytes())?;
                }
            }
            if let Some(href) = items.encoder.as_ref().and_then(|e| e.ns.clone()) {
                items.ns = Some(self.add_ns(&node, &href));
            }
            self.array_items(&node, &items, &sizes, Some(&value), style)?;
        }
        if style == Use::Encoded {
            self.set_array_type_of(&node, encoder)?;
        }
        Ok(node)
    }

    pub(super) fn array_to_value(&mut self, encoder: &Enc, node: &Node) -> Result<Value> {
        if is_nil(node) {
            return Ok(Value::Null);
        }
        let attribute = |name: &str| {
            xml::attribute_node(node, name, Some(ns::SOAP_1_1_ENCODING))
                .or_else(|| xml::attribute_node(node, name, Some(ns::SOAP_1_2_ENCODING)))
                .map(|a| a.content())
        };
        let sdl = self.sdl.clone();
        let schema = encoder.schema_type.map(|id| &sdl.types[id]);
        let named = |coder: &Coder<'_>, qname: &[u8]| {
            let (prefix, local) = xml::split_qname(qname);
            node.lookup_ns(prefix).and_then(|ns| encoder_of(&coder.sdl, &ns.href, local))
        };
        let soap_1_1 = schema.and_then(|s| declared(s, ns::SOAP_1_1_ENCODING, b"arrayType"));
        let item_type = schema.and_then(|s| declared(s, ns::SOAP_1_2_ENCODING, b"itemType"));
        let size = schema.and_then(|s| declared(s, ns::SOAP_1_2_ENCODING, b"arraySize"));
        let only = schema.and_then(|s| self.only_element(s)).map(|(_, encoder)| encoder);
        let mut item = None;
        let mut sizes = None;
        if let Some(text) = attribute("arrayType").filter(|t| !t.is_empty()) {
            let (prefix, mut local) = xml::split_qname(&text);
            if let Some(open) = local.iter().rposition(|&b| b == b'[') {
                let mut at = vec![0; dimensions(&local[open + 1..])];
                positions_of(&local[open + 1..], &mut at)?;
                sizes = Some(at);
                local = &local[..open];
            }
            item = node.lookup_ns(prefix).and_then(|ns| encoder_of(&self.sdl, &ns.href, local));
        } else if let Some(text) = attribute("itemType").filter(|t| !t.is_empty()) {
            item = named(self, &text);
            if let Some(size) = attribute("arraySize").filter(|t| !t.is_empty()) {
                sizes = Some(array_size(&size)?);
            }
        } else if let Some(size) = attribute("arraySize").filter(|t| !t.is_empty()) {
            sizes = Some(array_size(&size)?);
        } else if let Some((type_ns, text)) = soap_1_1 {
            let text = match text.iter().rposition(|&b| b == b'[') {
                Some(open) => &text[..open],
                None => text.as_slice(),
            };
            item = type_ns.as_ref().and_then(|type_ns| encoder_of(&self.sdl, type_ns, text));
        } else if let Some((type_ns, text)) = item_type {
            item = type_ns.as_ref().and_then(|type_ns| encoder_of(&self.sdl, type_ns, text));
            if let Some((_, size)) = size {
                sizes = Some(array_size(size)?);
            }
        } else if let Some((_, size)) = size {
            sizes = Some(array_size(size)?);
            item = only;
        } else {
            item = only;
        }
        let sizes = sizes.unwrap_or_else(|| vec![0]);
        let mut position = vec![0; sizes.len()];
        if let Some(offset) = attribute("offset").filter(|t| !t.is_empty()) {
            let start = offset.iter().rposition(|&b| b == b'[').map_or(0, |open| open + 1);
            positions_of(&offset[start..], &mut position)?;
        }
        let mut result = Array::new();
        for child in xml::elements(node) {
            let value = self.to_value(item.clone(), &child)?;
            let given = xml::attribute_node(&child, "position", Some(ns::SOAP_1_1_ENCODING))
                .or_else(|| xml::attribute_node(&child, "position", Some(ns::SOAP_1_2_ENCODING)));
            if let Some(given) = given.map(|a| a.content()).filter(|t| !t.is_empty()) {
                let start = given.iter().rposition(|&b| b == b'[').map_or(0, |open| open + 1);
                positions_of(&given[start..], &mut position)?;
            }
            put(&mut result, &position, value);
            // Moves on to the next position, the last dimension first.
            for at in (0..position.len()).rev() {
                if position[at] == i64::from(i32::MAX) {
                    return Err(fail("Encoding: array index out of range"));
                }
                position[at] += 1;
                if position[at] < sizes[at] {
                    break;
                }
                if at > 0 {
                    position[at] = 0;
                }
            }
        }
        Ok(Value::array(result))
    }

    pub(super) fn map_to_xml(&mut self, encoder: &Enc, value: &Value, style: Use, parent: &Node) -> Result<Node> {
        let node = xml::append_element(parent, b"BOGUS");
        if value.is_null() {
            if style == Use::Encoded {
                self.set_nil(&node)?;
            }
            return Ok(node);
        }
        if let Value::Array(array) = value {
            self.enter(array)?;
            for (key, item) in array.pairs() {
                let entry = xml::append_element(&node, b"item");
                let key_node = xml::append_element(&entry, b"key");
                let (type_name, text): (&[u8], Vec<u8>) = match key {
                    Key::Str(name) => (b"xsd:string", name.to_vec()),
                    Key::Int(i) => (b"xsd:int", i.to_string().into_bytes()),
                };
                if style == Use::Encoded {
                    self.set_xsi_type(&key_node, type_name)?;
                }
                xml::append_text(&key_node, &text);
                let by_type = self.default_encoder(code_of(&item))?;
                let written = self.to_xml(Some(by_type), &item, style, &entry)?;
                written.set_name(b"value");
            }
            self.open_arrays.pop();
        }
        if style == Use::Encoded {
            self.set_type_of(&node, encoder)?;
        }
        Ok(node)
    }

    pub(super) fn map_to_value(&mut self, _encoder: &Enc, node: &Node) -> Result<Value> {
        if is_nil(node) || node.first_child().is_none() {
            return Ok(Value::Null);
        }
        let mut result = Array::new();
        for entry in xml::elements(node).into_iter().filter(|child| child.name() == b"item") {
            let Some(key) = xml::child(&entry, "key", None) else {
                return Err(fail("Encoding: Can't decode apache map, missing key"));
            };
            let Some(value) = xml::child(&entry, "value", None) else {
                return Err(fail("Encoding: Can't decode apache map, missing value"));
            };
            let key = self.to_value(None, &key)?;
            let value = self.to_value(None, &value)?;
            let key = match key {
                Value::String(s) => Key::from_bytes(&s),
                Value::Int(i) => Key::Int(i),
                _ => return Err(fail("Encoding: Can't decode apache map, only Strings or Longs are allowed as keys")),
            };
            result.set(key, value);
        }
        Ok(Value::array(result))
    }

}
