//! Values and elements that no declared type speaks for, and XML passed
//! through as it is.
//!
//! A close port of php-src ext/soap/php_encoding.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::object::code_of;
use super::{encoder_of_qname, is_nil, Coder, Enc};
use crate::ext::soap::fail::Result;
use crate::ext::soap::ns;
use crate::ext::soap::sdl::{TypeKind, Use};
use crate::ext::soap::types::*;
use crate::ext::soap::xml;
use blitz_libxml::{Node, NodeType};
use blitz_runtime::{Key, Value};
use std::rc::Rc;

impl Coder<'_> {
    /// Writes a value by what it is.
    pub(super) fn guess_to_xml(&mut self, _encoder: &Enc, value: &Value, style: Use, parent: &Node) -> Result<Node> {
        let by_type = self.default_encoder(code_of(value))?;
        // Without a second look at the class map.
        let by_type = self.mapped(&by_type).unwrap_or(by_type);
        if let Value::Object(object) = value
            && self.interp.instance_of_name(object.class_id(), b"SoapVar")
        {
            return self.to_xml(Some(by_type), value, style, parent);
        }
        self.encode(&by_type, value, style, parent)
    }

    /// Reads an element by its `xsi:type`, or else by its look. `from` is the
    /// encoder that left the question open, which the type may not repeat.
    pub(super) fn guess_to_value(&mut self, from: &Enc, node: &Node) -> Result<Value> {
        let node = self.resolve_reference(node)?;
        let mut said = None;
        let mut found = None;
        if is_nil(&node) {
            found = Some(self.default_encoder(IS_NULL)?);
        } else {
            said = xml::attribute_in(&node, "type", ns::XSI);
            if let Some(qname) = &said {
                found = encoder_of_qname(&self.sdl, &node, qname)
                    .filter(|e| !Rc::ptr_eq(from, e))
                    .filter(|e| !self.loops(e));
            }
        }
        let encoder = match found {
            Some(encoder) => encoder,
            None => {
                let is_array = ["arrayType", "itemType", "arraySize"].iter().any(|name| {
                    xml::attribute_node(&node, name, Some(ns::SOAP_1_1_ENCODING)).is_some()
                        || xml::attribute_node(&node, name, Some(ns::SOAP_1_2_ENCODING)).is_some()
                });
                let code = if is_array {
                    SOAP_ENC_ARRAY
                } else if node.children().iter().any(|c| c.kind() == NodeType::Element) {
                    SOAP_ENC_OBJECT
                } else {
                    XSD_STRING
                };
                self.default_encoder(code)?
            }
        };
        let encoder = self.mapped(&encoder).unwrap_or(encoder);
        let value = self.decode(&encoder, &node)?;
        let Some(said) = said.filter(|_| self.sdl.has_wsdl() && encoder.schema_type.is_some()) else {
            return Ok(value);
        };
        // What the sender called it is kept with the value.
        let class = self.interp.require_class(b"SoapVar")?;
        let var = self.interp.instantiate(&class)?;
        let (prefix, local) = xml::split_qname(&said);
        {
            let mut props = var.props.borrow_mut();
            props.set(Key::from("enc_type"), Value::Int(encoder.code));
            props.set(Key::from("enc_value"), value);
            props.set(Key::from("enc_stype"), Value::str(local));
            if let Some(ns) = node.lookup_ns(prefix) {
                props.set(Key::from("enc_ns"), Value::str(ns.href));
            }
        }
        Ok(Value::Object(var))
    }

    /// Whether a simple type's chain of bases comes back to it.
    fn loops(&self, encoder: &Enc) -> bool {
        let mut current = encoder.clone();
        for _ in 0..super::MAX_DEPTH {
            let Some(id) = current.schema_type else { return false };
            if self.sdl.types[id].kind == TypeKind::Complex {
                return false;
            }
            let Some(base) = self.sdl.types[id].encoder.map(|index| self.sdl.encoders[index].clone()) else {
                return false;
            };
            if Rc::ptr_eq(&base, encoder) || Rc::ptr_eq(&base, &current) {
                return true;
            }
            current = base;
        }
        false
    }

    pub(super) fn any_to_value(&mut self, node: &Node) -> Result<Value> {
        let name = match node.ns() {
            Some(ns) => [ns.href.as_slice(), b":", &node.name()].concat(),
            None => node.name(),
        };
        if let Some(&id) = self.sdl.elements.get(&name)
            && let Some(index) = self.sdl.types[id].encoder
        {
            let encoder = self.sdl.encoders[index].clone();
            let encoder = self.mapped(&encoder).unwrap_or(encoder);
            return self.decode(&encoder, node);
        }
        Ok(Value::str(blitz_libxml::dump_xml(node, None, 0).unwrap_or_default()))
    }

    /// Text is written as it is given, markup and all. An array writes each of
    /// its values, named by its key.
    pub(super) fn any_to_xml(&mut self, value: &Value, style: Use, parent: &Node) -> Result<Node> {
        if let Value::Array(array) = value {
            let encoder = self.default_encoder(XSD_ANYXML)?;
            let mut last = None;
            for (key, item) in array.pairs() {
                let written = self.to_xml(Some(encoder.clone()), &item, style, parent)?;
                if let Key::Str(name) = key
                    && written.kind() == NodeType::Element
                {
                    written.set_name(&name);
                }
                last = Some(written);
            }
            return Ok(last.unwrap_or_else(|| parent.clone()));
        }
        let text = self.serialization_string(value)?;
        let node = parent.document().new_text(&text);
        parent.insert(&node, None);
        node.keep_raw();
        Ok(node)
    }
}
