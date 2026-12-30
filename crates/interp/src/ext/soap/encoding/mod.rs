//! Values to XML and back: finding the encoder for a value or an element, and
//! the namespaces and types written on the way.
//!
//! A close port of php-src ext/soap/php_encoding.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

mod array;
mod guess;
mod object;
mod scalar;
mod schema;

use super::defaults::{by_code, by_key};
use super::fail::{fail, Result};
use super::ns;
use super::sdl::{Codec, Encoder, Sdl, TypeKind, Use};
use super::types::*;
use super::xml;
use crate::interp::Interp;
use blitz_libxml::{Node, Ns};
use blitz_runtime::{Array, Value};
use indexmap::IndexMap;
use std::collections::HashMap;
use std::rc::Rc;

pub type Enc = Rc<Encoder>;
/// The encoders of a `typemap` option, by `namespace:name`.
pub type TypeMap = IndexMap<Vec<u8>, Enc>;

/// How deeply values may nest, as PHP bounds what it reads.
pub const MAX_DEPTH: u32 = 4096;
/// How deeply the writing of a value may recurse. PHP has no bound of its
/// own here and runs out of C stack somewhere in the tens of thousands.
const MAX_WRITE_DEPTH: u32 = 20_000;

/// What writing or reading one message goes by.
pub struct Coder<'a> {
    pub interp: &'a Interp,
    pub sdl: Rc<Sdl>,
    pub version: i64,
    /// The character encoding PHP's strings are in, if not UTF-8.
    pub encoding: Option<Vec<u8>>,
    pub typemap: Option<Rc<TypeMap>>,
    pub class_map: Option<Rc<Array>>,
    pub features: i64,
    /// Where each object was written, to refer to it the next time.
    written: HashMap<u32, Node>,
    /// What each element was read as, for references to it.
    read: HashMap<usize, Value>,
    /// The arrays being written, to stop at one that holds itself.
    open_arrays: Vec<*const Array>,
    next_ns: u32,
    next_ref: u32,
    depth: u32,
    write_depth: u32,
}

/// The encoder of values that say nothing about their type, or of a number.
pub fn default_encoder(sdl: &Sdl, code: i64) -> Result<Enc> {
    by_code(code).map(|index| sdl.encoders[index].clone()).ok_or_else(|| fail("Encoding: Cannot find encoding"))
}

/// The encoder of `namespace:name`, built in or declared.
pub fn encoder_by_key(sdl: &Sdl, key: &[u8]) -> Option<Enc> {
    let index = by_key(key).or_else(|| sdl.named.get(key).copied())?;
    Some(sdl.encoders[index].clone())
}

/// The encoder of a type of a namespace. The SOAP encoding namespaces also
/// have the schema's types.
pub fn encoder_of(sdl: &Sdl, ns: &[u8], name: &[u8]) -> Option<Enc> {
    let key = [ns, b":", name].concat();
    if let Some(found) = encoder_by_key(sdl, &key) {
        return Some(found);
    }
    if ns != ns::SOAP_1_1_ENCODING && ns != ns::SOAP_1_2_ENCODING {
        return None;
    }
    let index = by_key(&[ns::XSD, b":", name].concat())?;
    let mut copy = (*sdl.encoders[index]).clone();
    copy.ns = Some(ns.to_vec());
    Some(Rc::new(copy))
}

/// The encoder a `prefix:name` means at this element.
pub fn encoder_of_qname(sdl: &Sdl, node: &Node, qname: &[u8]) -> Option<Enc> {
    let (prefix, local) = xml::split_qname(qname);
    match node.lookup_ns(prefix) {
        Some(ns) => encoder_of(sdl, &ns.href, local).or_else(|| encoder_by_key(sdl, local)),
        None => encoder_by_key(sdl, qname),
    }
}

fn map_key(ns: Option<&[u8]>, name: &[u8]) -> Vec<u8> {
    match ns {
        Some(ns) => [ns, b":", name].concat(),
        None => name.to_vec(),
    }
}

/// Whether an element says it is nil.
pub fn is_nil(node: &Node) -> bool {
    xml::attribute_node(node, "nil", Some(ns::XSI)).is_some()
}

impl<'a> Coder<'a> {
    pub fn new(interp: &'a Interp, sdl: Rc<Sdl>, version: i64) -> Coder<'a> {
        Coder {
            interp,
            sdl,
            version,
            encoding: None,
            typemap: None,
            class_map: None,
            features: 0,
            written: HashMap::new(),
            read: HashMap::new(),
            open_arrays: Vec::new(),
            next_ns: 0,
            next_ref: 0,
            depth: 0,
            write_depth: 0,
        }
    }

    pub fn default_encoder(&self, code: i64) -> Result<Enc> {
        default_encoder(&self.sdl, code)
    }

    fn mapped(&self, encoder: &Enc) -> Option<Enc> {
        let name = encoder.name.as_deref()?;
        self.typemap.as_ref()?.get(&map_key(encoder.ns.as_deref(), name)).cloned()
    }

    /// Writes `value` as a new child of `parent`, to be renamed by the caller.
    pub fn to_xml(&mut self, encoder: Option<Enc>, value: &Value, style: Use, parent: &Node) -> Result<Node> {
        if self.write_depth >= MAX_WRITE_DEPTH {
            return Err(fail("Encoding: Nesting level too deep"));
        }
        self.interp.check_stack()?;
        self.write_depth += 1;
        let node = self.write_xml(encoder, value, style, parent);
        self.write_depth -= 1;
        node
    }

    fn write_xml(&mut self, encoder: Option<Enc>, value: &Value, style: Use, parent: &Node) -> Result<Node> {
        if let Value::Object(object) = value
            && self.interp.instance_of_name(object.class_id(), b"SoapVar")
        {
            return self.soap_var(encoder, object, style, parent);
        }
        let mut encoder = encoder;
        let mut add_type = false;
        if let Some(class_map) = self.class_map.clone()
            && let Value::Object(object) = value
        {
            let class = object.class_name();
            let type_name = class_map.iter().find_map(|(key, slot)| match (key.to_value(), slot.get()) {
                (Value::String(name), Value::String(mapped)) => {
                    mapped.eq_ignore_ascii_case(class.as_ref()).then_some(name)
                }
                _ => None,
            });
            if let Some(type_name) = type_name
                && let Some(found) = self.encoder_for_class(&type_name)
            {
                add_type = style == Use::Literal && encoder.as_ref().is_none_or(|e| !Rc::ptr_eq(e, &found));
                encoder = Some(found);
            }
        }
        let encoder = match encoder {
            Some(encoder) => encoder,
            None => self.default_encoder(UNKNOWN)?,
        };
        let (node, encoder) = self.to_xml_as(encoder, value, style, parent)?;
        if add_type {
            self.set_type_of(&node, &encoder)?;
        }
        Ok(node)
    }

    /// Writes a value as `encoder` or what the type map puts in its place,
    /// whatever its class is mapped to. Gives the encoder used too.
    fn to_xml_as(&mut self, encoder: Enc, value: &Value, style: Use, parent: &Node) -> Result<(Node, Enc)> {
        let encoder = self.mapped(&encoder).unwrap_or(encoder);
        let node = self.encode(&encoder, value, style, parent)?;
        Ok((node, encoder))
    }

    fn encoder_for_class(&self, type_name: &[u8]) -> Option<Enc> {
        if !self.sdl.has_wsdl() {
            return None;
        }
        let target = self.sdl.target_ns.clone().unwrap_or_default();
        if let Some(found) = encoder_of(&self.sdl, &target, type_name) {
            return Some(found);
        }
        self.sdl.named.values().map(|&index| &self.sdl.encoders[index]).find_map(|encoder| {
            let name = encoder.name.as_deref()?;
            let matches = if type_name.first() == Some(&b'{') {
                encoder.ns.as_deref().is_some_and(|ns| [b"{", ns, b"}", name].concat() == type_name)
            } else {
                name == type_name
            };
            matches.then(|| encoder.clone())
        })
    }

    /// Writes a value as its encoder does.
    fn encode(&mut self, encoder: &Enc, value: &Value, style: Use, parent: &Node) -> Result<Node> {
        if let Some(user) = &encoder.user
            && let Some(callback) = user.to_xml.clone()
        {
            return self.user_to_xml(encoder, &callback, value, style, parent);
        }
        match encoder.codec {
            Codec::Guess => self.guess_to_xml(encoder, value, style, parent),
            Codec::Null => {
                let node = xml::append_element(parent, b"BOGUS");
                if style == Use::Encoded {
                    self.set_nil(&node)?;
                }
                Ok(node)
            }
            Codec::Object => self.object_to_xml(encoder, value, style, parent),
            Codec::Array => self.array_to_xml(encoder, value, style, parent),
            Codec::Map => self.map_to_xml(encoder, value, style, parent),
            Codec::PhpArray => self.php_array_to_xml(value, style, parent),
            Codec::Any => self.any_to_xml(value, style, parent),
            Codec::Schema => self.schema_to_xml(encoder, value, style, parent),
            _ => self.scalar_to_xml(encoder, value, style, parent),
        }
    }

    /// Reads an element, whose `xsi:type` may say more than the schema does.
    pub fn to_value(&mut self, encoder: Option<Enc>, node: &Node) -> Result<Value> {
        let node = self.resolve_reference(node)?;
        let mut encoder = match encoder {
            None => self.default_encoder(UNKNOWN)?,
            Some(encoder) => {
                let said = xml::attribute_in(&node, "type", ns::XSI)
                    .and_then(|qname| encoder_of_qname(&self.sdl, &node, &qname))
                    .filter(|said| !Rc::ptr_eq(said, &encoder) && !self.loops_back(said));
                said.unwrap_or(encoder)
            }
        };
        if self.typemap.is_some() {
            if encoder.name.is_some() {
                if let Some(mapped) = self.mapped(&encoder) {
                    encoder = mapped;
                }
            } else if let Some(qname) = xml::attribute_in(&node, "type", ns::XSI) {
                let (prefix, local) = xml::split_qname(&qname);
                let key = map_key(node.lookup_ns(prefix).map(|ns| ns.href).as_deref(), local);
                if let Some(mapped) = self.typemap.as_ref().and_then(|map| map.get(&key)) {
                    encoder = mapped.clone();
                }
            }
        }
        self.decode(&encoder, &node)
    }

    /// Whether the chain of simple types below `said` comes back on itself,
    /// so that an `xsi:type` naming it cannot be followed.
    fn loops_back(&self, said: &Enc) -> bool {
        let mut current = said.clone();
        let mut steps = 0;
        while let Some(id) = current.schema_type
            && self.sdl.types[id].kind != TypeKind::Complex
            && steps < MAX_DEPTH
        {
            let Some(base) = self.sdl.types[id].encoder.map(|index| self.sdl.encoders[index].clone()) else {
                break;
            };
            if Rc::ptr_eq(&base, said) || Rc::ptr_eq(&base, &current) {
                return true;
            }
            current = base;
            steps += 1;
        }
        false
    }

    /// Reads an element as its encoder does.
    pub fn decode(&mut self, encoder: &Enc, node: &Node) -> Result<Value> {
        if self.depth >= MAX_DEPTH {
            return Err(fail("Encoding: Nesting level too deep"));
        }
        // A fiber's stack is smaller than the bound above needs.
        self.interp.check_stack()?;
        self.depth += 1;
        let value = self.decode_as(encoder, node);
        self.depth -= 1;
        value
    }

    fn decode_as(&mut self, encoder: &Enc, node: &Node) -> Result<Value> {
        if let Some(user) = &encoder.user
            && let Some(callback) = user.from_xml.clone()
        {
            return self.user_to_value(&callback, node);
        }
        match encoder.codec {
            Codec::Guess => self.guess_to_value(encoder, node),
            Codec::Null => Ok(Value::Null),
            Codec::Object => self.object_to_value(encoder, node, None),
            Codec::Array | Codec::PhpArray => self.array_to_value(encoder, node),
            Codec::Map => self.map_to_value(encoder, node),
            Codec::Any => self.any_to_value(node),
            Codec::Schema => self.schema_to_value(encoder, node),
            _ => self.scalar_to_value(encoder, node),
        }
    }

    fn resolve_reference(&self, node: &Node) -> Result<Node> {
        let root = || node.document().first_child();
        if let Some(href) = xml::attribute(node, "href") {
            let shown = String::from_utf8_lossy(&href).into_owned();
            let Some(id) = href.strip_prefix(b"#") else {
                return Err(fail(format!("Encoding: External reference '{shown}'")));
            };
            return root()
                .and_then(|root| find_by_id(&root, None, id))
                .ok_or_else(|| fail(format!("Encoding: Unresolved reference '{shown}'")));
        }
        if let Some(href) = xml::attribute_in(node, "ref", ns::SOAP_1_2_ENCODING) {
            let shown = String::from_utf8_lossy(&href).into_owned();
            let id = href.strip_prefix(b"#").unwrap_or(&href);
            let found = root()
                .and_then(|root| find_by_id(&root, Some(ns::SOAP_1_2_ENCODING), id))
                .ok_or_else(|| fail(format!("Encoding: Unresolved reference '{shown}'")))?;
            if found == *node {
                return Err(fail(format!("Encoding: Violation of id and ref information items '{shown}'")));
            }
            return Ok(found);
        }
        Ok(node.clone())
    }

    /// The value already read from this element.
    fn known_value(&self, node: &Node) -> Option<Value> {
        self.read.get(&node.address()).cloned()
    }

    fn remember_value(&mut self, node: &Node, value: &Value) {
        self.read.insert(node.address(), value.clone());
    }

    /// Writes a reference in place of an object that was written already.
    fn refer_to_written(&mut self, value: &Value, node: &Node) -> Result<bool> {
        let Value::Object(object) = value else { return Ok(false) };
        let Some(first) = self.written.get(&object.id()).cloned() else {
            self.written.insert(object.id(), node.clone());
            return Ok(false);
        };
        if first == *node {
            return Ok(false);
        }
        if self.version == 1 {
            let id = match xml::attribute(&first, "id") {
                Some(id) => id,
                None => {
                    self.next_ref += 1;
                    let id = format!("ref{}", self.next_ref).into_bytes();
                    xml::set_attribute(&first, "id", &id);
                    id
                }
            };
            xml::set_attribute(node, "href", &[b"#".as_slice(), &id].concat());
        } else {
            let id = match xml::attribute_in(&first, "id", ns::SOAP_1_2_ENCODING) {
                Some(id) => id,
                None => {
                    self.next_ref += 1;
                    let id = format!("ref{}", self.next_ref).into_bytes();
                    self.set_ns_prop(&first, ns::SOAP_1_2_ENCODING, "id", &id)?;
                    id
                }
            };
            self.set_ns_prop(node, ns::SOAP_1_2_ENCODING, "ref", &[b"#".as_slice(), &id].concat())?;
        }
        Ok(true)
    }

    /// The declaration to write a namespace with: one in scope that has a
    /// prefix, or a new one on the root element.
    pub fn add_ns(&mut self, node: &Node, href: &[u8]) -> Ns {
        if let Some(found) = node.lookup_prefix(href) {
            if found.prefix.is_some() {
                return found;
            }
            let mut scope = Some(node.clone());
            while let Some(element) = scope {
                if let Some(ns) = element.declarations().into_iter().find(|n| n.prefix.is_some() && n.href == href) {
                    return ns;
                }
                scope = element.parent().filter(|p| !p.is_document());
            }
        }
        let prefix = match ns::usual_prefix(href) {
            Some(prefix) => prefix.to_vec(),
            None => loop {
                self.next_ns += 1;
                let prefix = format!("ns{}", self.next_ns).into_bytes();
                if node.lookup_ns(Some(&prefix)).is_none() {
                    break prefix;
                }
            },
        };
        let declared = Ns { prefix: Some(prefix), href: href.to_vec() };
        let root = node.document().first_child().unwrap_or_else(|| node.clone());
        root.declare_ns(&declared);
        declared
    }

    pub fn set_ns_prop(&mut self, node: &Node, href: &[u8], name: &str, value: &[u8]) -> Result<()> {
        let ns = self.add_ns(node, href);
        xml::set_attribute_ns(node, &ns, name, value);
        Ok(())
    }

    pub fn set_nil(&mut self, node: &Node) -> Result<()> {
        self.set_ns_prop(node, ns::XSI, "nil", b"true")
    }

    pub fn set_xsi_type(&mut self, node: &Node, value: &[u8]) -> Result<()> {
        self.set_ns_prop(node, ns::XSI, "type", value)
    }

    /// `prefix:name` for a type, declaring the namespace.
    pub fn type_name(&mut self, node: &Node, href: Option<&[u8]>, name: &[u8]) -> Vec<u8> {
        let Some(mut href) = href else { return name.to_vec() };
        if self.version == 2 && href == ns::SOAP_1_1_ENCODING {
            href = ns::SOAP_1_2_ENCODING;
        } else if self.version == 1 && href == ns::SOAP_1_2_ENCODING {
            href = ns::SOAP_1_1_ENCODING;
        }
        let ns = self.add_ns(node, href);
        [ns.prefix.as_deref().unwrap_or_default(), b":", name].concat()
    }

    pub fn set_type(&mut self, node: &Node, href: Option<&[u8]>, name: &[u8]) -> Result<()> {
        let value = self.type_name(node, href, name);
        self.set_xsi_type(node, &value)
    }

    pub fn set_type_of(&mut self, node: &Node, encoder: &Encoder) -> Result<()> {
        self.set_type(node, encoder.ns.as_deref(), encoder.name.as_deref().unwrap_or_default())
    }

    /// A `SoapVar`: a value that brings its own type and element name.
    fn soap_var(
        &mut self,
        encoder: Option<Enc>,
        var: &blitz_runtime::Object,
        style: Use,
        parent: &Node,
    ) -> Result<Node> {
        let property = |name: &str| var.props.borrow().get_str(name).unwrap_or_default();
        let text = |name: &str| match property(name) {
            Value::String(s) => Some(s),
            _ => None,
        };
        let Value::Int(code) = property("enc_type") else {
            return Err(fail("Encoding: SoapVar has no 'enc_type' property"));
        };
        let (stype, type_ns) = (text("enc_stype"), text("enc_ns"));
        let mut found = None;
        if let Some(stype) = &stype {
            found = match &type_ns {
                Some(ns) => encoder_of(&self.sdl, ns, stype),
                None => encoder_by_key(&self.sdl, stype),
            };
            if found.is_none() {
                let key = map_key(type_ns.as_ref().map(|n| n.as_slice()), stype);
                found = self.typemap.as_ref().and_then(|map| map.get(&key).cloned());
            }
        }
        let found = Some(match found {
            Some(found) => found,
            None => self.default_encoder(code)?,
        });
        let node = self.to_xml(found.clone(), &property("enc_value"), style, parent)?;
        let differs = match (&encoder, &found) {
            (Some(a), Some(b)) => !Rc::ptr_eq(a, b),
            (None, None) => false,
            _ => true,
        };
        if (style == Use::Encoded || (self.sdl.has_wsdl() && differs))
            && let Some(stype) = &stype
        {
            self.set_type(&node, type_ns.as_ref().map(|n| n.as_slice()), stype)?;
        }
        if let Some(name) = text("enc_name") {
            node.set_name(&name);
        }
        if let Some(namens) = text("enc_namens") {
            let ns = self.add_ns(&node, &namens);
            node.use_ns(ns.prefix.as_deref(), &ns.href);
        }
        Ok(node)
    }

    fn user_to_xml(
        &mut self,
        encoder: &Enc,
        callback: &Value,
        value: &Value,
        style: Use,
        parent: &Node,
    ) -> Result<Node> {
        let returned = self.interp.call_value(callback, vec![value.clone()])?;
        let mut node = None;
        if let Value::String(text) = returned
            && let Some(document) = xml::parse(&text, None)
            && let Some(root) = xml::elements(&document).into_iter().next()
        {
            node = root.copy_to(&parent.document(), true);
        }
        let node = node.unwrap_or_else(|| parent.document().new_element(b"BOGUS"));
        parent.insert(&node, None);
        if style == Use::Encoded {
            self.set_type_of(&node, encoder)?;
        }
        Ok(node)
    }

    fn user_to_value(&mut self, callback: &Value, node: &Node) -> Result<Value> {
        let text = node
            .copy_to(&Node::new_document(b"1.0"), true)
            .and_then(|copy| blitz_libxml::dump_xml(&copy, None, 0))
            .unwrap_or_default();
        Ok(self.interp.call_value(callback, vec![Value::str(text)])?)
    }
}

/// The first element below `node` with this `id`, in document order.
fn find_by_id(node: &Node, href: Option<&[u8]>, id: &[u8]) -> Option<Node> {
    let mut pending = vec![node.clone()];
    while let Some(node) = pending.pop() {
        if xml::attribute_node(&node, "id", href).is_some_and(|a| a.content() == id) {
            return Some(node);
        }
        pending.extend(xml::elements(&node).into_iter().rev());
    }
    None
}
