//! Reading XML Schema into the types of an `Sdl`.
//!
//! A close port of php-src ext/soap/php_schema.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::encoding::encoder_of;
use super::fail::{fail, Result};
use super::ns;
use super::sdl::{
    Attribute, Codec, Encoder, EncoderId, Form, Model, ModelKind, Occurrence, SchemaType, TypeId, TypeKind,
};
use super::types::XSD_ANYXML;
use super::wsdl::Reader;
use super::xml;
use blitz_libxml::{Node, Ns};
use indexmap::IndexMap;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

const MAX_DEPTH: u32 = 2048;

fn unexpected(node: &Node, inside: &str) -> super::fail::Fail {
    fail(format!("Parsing Schema: unexpected <{}> in {inside}", String::from_utf8_lossy(&node.name())))
}

fn error(message: &str) -> super::fail::Fail {
    fail(format!("Parsing Schema: {message}"))
}

/// The element children after an optional `annotation`.
fn content(node: &Node) -> impl Iterator<Item = Node> + use<> {
    let children = node.children();
    let skip = children.first().is_some_and(|c| xml::is_schema_element(c, "annotation"));
    children.into_iter().skip(usize::from(skip))
}

fn parse_int(value: &[u8], name: &str, allow_negative: bool) -> Result<i64> {
    let text = String::from_utf8_lossy(value);
    let text = text.trim_start();
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let length = text.len() - digits.len() + digits.chars().take_while(char::is_ascii_digit).count();
    let number = match text[..length].parse::<i64>() {
        Ok(number) => Some(number),
        Err(_) if digits.starts_with(|c: char| c.is_ascii_digit()) => None,
        Err(_) => Some(0),
    };
    match number {
        Some(n) if i32::try_from(n).is_ok() && (allow_negative || n >= 0) => Ok(n),
        _ => Err(fail(format!("Parsing Schema: {name} value is out of range"))),
    }
}

/// The namespace and local name of a `prefix:name` at an element.
fn resolve(node: &Node, qname: &[u8]) -> (Option<Ns>, Vec<u8>) {
    let (prefix, local) = xml::split_qname(qname);
    (node.lookup_ns(prefix), local.to_vec())
}

fn min_max(node: &Node, model: &mut Model) -> Result<()> {
    model.min = match xml::attribute(node, "minOccurs") {
        Some(value) => parse_int(&value, "minOccurs", false)?,
        None => 1,
    };
    model.max = match xml::attribute(node, "maxOccurs") {
        Some(value) if value == b"unbounded" => -1,
        Some(value) => parse_int(&value, "maxOccurs", false)?,
        None => 1,
    };
    Ok(())
}

/// The `form` an element or attribute takes from its own words or its schema.
fn form_of(node: &Node, declared: Option<Vec<u8>>, default: &str) -> Form {
    match declared.as_deref() {
        Some(b"qualified") => return Form::Qualified,
        Some(b"unqualified") => return Form::Unqualified,
        _ => {}
    }
    let mut parent = node.parent();
    while let Some(element) = parent {
        if xml::is_schema_element(&element, "schema") {
            return match xml::attribute(&element, default) {
                Some(value) if value == b"qualified" => Form::Qualified,
                _ => Form::Unqualified,
            };
        }
        parent = element.parent();
    }
    Form::Unqualified
}

/// The namespace a named component goes into.
fn target(node: &Node, tns: &[u8]) -> Vec<u8> {
    xml::attribute(node, "targetNamespace").unwrap_or_else(|| tns.to_vec())
}

fn key(ns: &[u8], name: &[u8]) -> Vec<u8> {
    [ns, b":", name].concat()
}

/// Pushes under a name, or under none when the name is taken.
fn add_named<T>(list: &mut Vec<(Option<Vec<u8>>, T)>, name: Vec<u8>, value: T) {
    let taken = list.iter().any(|(k, _)| k.as_deref() == Some(name.as_slice()));
    list.push(((!taken).then_some(name), value));
}

impl Reader<'_> {
    fn new_type(&mut self, kind: TypeKind, name: Vec<u8>, namens: Vec<u8>) -> TypeId {
        self.sdl.add_type(SchemaType { kind, name, namens: Some(namens), ..SchemaType::default() })
    }

    /// The encoder of `namespace:name`, declaring one for a type not seen yet.
    pub(super) fn declared_encoder(&mut self, namespace: &[u8], name: &[u8]) -> Option<EncoderId> {
        let full = key(namespace, name);
        if let Some(index) = super::defaults::by_key(&full).or_else(|| self.sdl.named.get(&full).copied()) {
            return Some(index);
        }
        let copy = encoder_of(&self.sdl, namespace, name)?;
        let index = self.sdl.add_encoder((*copy).clone());
        self.sdl.named.insert(full, index);
        Some(index)
    }

    fn create_encoder(&mut self, schema_type: Option<TypeId>, namespace: &[u8], name: &[u8]) -> EncoderId {
        let encoder = Encoder {
            code: 0,
            name: Some(name.to_vec()),
            ns: Some(namespace.to_vec()),
            schema_type,
            codec: Codec::Schema,
            user: None,
        };
        let full = key(namespace, name);
        match self.sdl.named.get(&full) {
            Some(&index) => {
                self.sdl.encoders[index] = Rc::new(encoder);
                index
            }
            None => {
                let index = self.sdl.add_encoder(encoder);
                self.sdl.named.insert(full, index);
                index
            }
        }
    }

    fn encoder_for(&mut self, schema_type: Option<TypeId>, namespace: &[u8], name: &[u8]) -> EncoderId {
        match self.declared_encoder(namespace, name) {
            Some(index) => index,
            None => self.create_encoder(schema_type, namespace, name),
        }
    }

    /// The encoder a `base` or `type` attribute names, if its prefix is known.
    fn referred_encoder(&mut self, node: &Node, qname: &[u8], schema_type: Option<TypeId>) -> Option<EncoderId> {
        let (namespace, local) = resolve(node, qname);
        namespace.map(|namespace| self.encoder_for(schema_type, &namespace.href, &local))
    }

    fn load_file(&mut self, namespace: Option<&[u8]>, location: Option<Vec<u8>>, tns: &[u8], import: bool) -> Result<()> {
        let Some(location) = location else { return Ok(()) };
        if self.documents.contains_key(&location) {
            return Ok(());
        }
        let shown = String::from_utf8_lossy(&location).into_owned();
        let cannot = || fail(format!("Parsing Schema: can't import schema from '{shown}'"));
        let Some(document) = self.read_document(&location)? else { return Err(cannot()) };
        let Some(schema) = xml::find(&document.children(), "schema", None) else { return Err(cannot()) };
        let own = xml::attribute(&schema, "targetNamespace");
        let text = |ns: &[u8]| String::from_utf8_lossy(ns).into_owned();
        if import {
            match (namespace, &own) {
                (Some(expected), None) => {
                    return Err(fail(format!(
                        "Parsing Schema: can't import schema from '{shown}', missing 'targetNamespace', expected '{}'",
                        text(expected)
                    )));
                }
                (Some(expected), Some(own)) if expected != own.as_slice() => {
                    return Err(fail(format!(
                        "Parsing Schema: can't import schema from '{shown}', unexpected 'targetNamespace'='{}', expected '{}'",
                        text(own),
                        text(expected)
                    )));
                }
                (None, Some(own)) => {
                    return Err(fail(format!(
                        "Parsing Schema: can't import schema from '{shown}', unexpected 'targetNamespace'='{}', expected no 'targetNamespace'",
                        text(own)
                    )));
                }
                _ => {}
            }
        } else {
            match own {
                None => xml::set_attribute(&schema, "targetNamespace", tns),
                Some(own) if own != tns => {
                    return Err(fail(format!(
                        "Parsing Schema: can't include schema from '{shown}', different 'targetNamespace'"
                    )));
                }
                Some(_) => {}
            }
        }
        self.documents.insert(location, document);
        self.schema(&schema)
    }

    pub(super) fn location(&self, node: &Node, reference: &[u8]) -> Vec<u8> {
        let base = node.base_uri();
        blitz_libxml::resolve_uri(reference, base.as_deref()).unwrap_or_else(|| reference.to_vec())
    }

    pub(super) fn schema(&mut self, schema: &Node) -> Result<()> {
        let tns = match xml::attribute(schema, "targetNamespace") {
            Some(tns) => tns,
            None => {
                xml::set_attribute(schema, "targetNamespace", b"");
                schema.declare_ns(&Ns { prefix: None, href: Vec::new() });
                Vec::new()
            }
        };
        let mut in_head = true;
        for node in schema.children() {
            let is = |name| xml::is_schema_element(&node, name);
            if in_head {
                if is("include") || is("redefine") {
                    let Some(location) = xml::attribute(&node, "schemaLocation") else {
                        let which = if is("include") { "include" } else { "redefine" };
                        return Err(fail(format!("Parsing Schema: {which} has no 'schemaLocation' attribute")));
                    };
                    let location = self.location(&node, &location);
                    self.load_file(None, Some(location), &tns, false)?;
                    continue;
                }
                if is("import") {
                    let namespace = xml::attribute(&node, "namespace");
                    let location = xml::attribute(&node, "schemaLocation");
                    if namespace.as_deref() == Some(tns.as_slice()) {
                        return Err(match location {
                            Some(location) => fail(format!(
                                "Parsing Schema: can't import schema from '{}', namespace must not match the enclosing schema 'targetNamespace'",
                                String::from_utf8_lossy(&location)
                            )),
                            None => error("can't import schema. Namespace must not match the enclosing schema 'targetNamespace'"),
                        });
                    }
                    let location = location.map(|l| self.location(&node, &l));
                    self.load_file(namespace.as_deref(), location, &tns, true)?;
                    continue;
                }
                if is("annotation") {
                    continue;
                }
                in_head = false;
            }
            if is("simpleType") {
                self.simple_type(&tns, &node, None)?;
            } else if is("complexType") {
                self.complex_type(&tns, &node, None)?;
            } else if is("group") {
                self.group(&tns, &node, None)?;
            } else if is("attributeGroup") {
                self.attribute_group(&tns, &node, None)?;
            } else if is("element") {
                self.element(&tns, &node, None, None)?;
            } else if is("attribute") {
                self.attribute(&tns, &node, None)?;
            } else if !is("notation") && !is("annotation") {
                return Err(unexpected(&node, "schema"));
            }
        }
        Ok(())
    }

    /// The type an element's or type's inline definition makes: `cur` gets an
    /// encoder that leads to it.
    fn anonymous(&mut self, kind: TypeKind, tns: &[u8], node: &Node, cur: TypeId) -> TypeId {
        let (name, namens) = match xml::attribute(node, "name") {
            Some(name) => (name, target(node, tns)),
            None => (self.sdl.types[cur].name.clone(), self.sdl.types[cur].namens.clone().unwrap_or_default()),
        };
        let new = self.new_type(kind, name.clone(), namens.clone());
        self.sdl.listed.push(new);
        let encoder = self.sdl.add_encoder(Encoder {
            code: 0,
            name: Some(name),
            ns: Some(namens),
            schema_type: Some(new),
            codec: Codec::Schema,
            user: None,
        });
        self.sdl.types[cur].encoder = Some(encoder);
        new
    }

    /// A type with a name of its own.
    fn named_type(&mut self, kind: TypeKind, tns: &[u8], node: &Node, what: &str) -> Result<TypeId> {
        let Some(name) = xml::attribute(node, "name") else {
            return Err(fail(format!("Parsing Schema: {what} has no 'name' attribute")));
        };
        let namens = target(node, tns);
        let new = self.new_type(kind, name.clone(), namens.clone());
        self.sdl.listed.push(new);
        self.create_encoder(Some(new), &namens, &name);
        Ok(new)
    }

    fn simple_type(&mut self, tns: &[u8], node: &Node, cur: Option<TypeId>) -> Result<()> {
        let cur = match cur {
            Some(cur) => self.anonymous(TypeKind::Simple, tns, node, cur),
            None => self.named_type(TypeKind::Simple, tns, node, "simpleType")?,
        };
        let mut children = content(node);
        let Some(first) = children.next() else {
            return Err(error("expected <restriction>, <list> or <union> in simpleType"));
        };
        if xml::is_schema_element(&first, "restriction") {
            self.simple_restriction(tns, &first, cur, true)?;
        } else if xml::is_schema_element(&first, "list") {
            self.sdl.types[cur].kind = TypeKind::List;
            self.list(tns, &first, cur)?;
        } else if xml::is_schema_element(&first, "union") {
            self.sdl.types[cur].kind = TypeKind::Union;
            self.union(tns, &first, cur)?;
        } else {
            return Err(unexpected(&first, "simpleType"));
        }
        match children.next() {
            Some(extra) => Err(unexpected(&extra, "simpleType")),
            None => Ok(()),
        }
    }

    /// An item or member type given by name.
    fn member(&mut self, node: &Node, qname: &[u8], cur: TypeId) {
        let (Some(namespace), local) = resolve(node, qname) else { return };
        let new = self.new_type(TypeKind::Simple, local.clone(), namespace.href.clone());
        let encoder = self.encoder_for(Some(new), &namespace.href, &local);
        self.sdl.types[new].encoder = Some(encoder);
        self.sdl.types[cur].elements.push((None, new));
    }

    fn inline_member(&mut self, tns: &[u8], node: &Node, cur: TypeId) -> Result<()> {
        let name = format!("anonymous{}", self.sdl.listed.len()).into_bytes();
        let new = self.new_type(TypeKind::Simple, name, tns.to_vec());
        self.sdl.types[cur].elements.push((None, new));
        self.simple_type(tns, node, Some(new))
    }

    fn list(&mut self, tns: &[u8], node: &Node, cur: TypeId) -> Result<()> {
        let item = xml::attribute(node, "itemType");
        if let Some(item) = &item {
            self.member(node, item, cur);
        }
        let mut children = content(node).peekable();
        if children.peek().is_some_and(|c| xml::is_schema_element(c, "simpleType")) {
            if item.is_some() {
                return Err(error("element has both 'itemType' attribute and subtype"));
            }
            if let Some(child) = children.next() {
                self.inline_member(tns, &child, cur)?;
            }
        }
        match children.next() {
            Some(extra) => Err(unexpected(&extra, "list")),
            None => Ok(()),
        }
    }

    fn union(&mut self, tns: &[u8], node: &Node, cur: TypeId) -> Result<()> {
        if let Some(members) = xml::attribute(node, "memberTypes") {
            for name in members.split(|b| b" \t\n\r".contains(b)).filter(|n| !n.is_empty()) {
                self.member(node, name, cur);
            }
        }
        for child in content(node) {
            if !xml::is_schema_element(&child, "simpleType") {
                return Err(unexpected(&child, "union"));
            }
            self.inline_member(tns, &child, cur)?;
        }
        Ok(())
    }

    fn simple_content(&mut self, tns: &[u8], node: &Node, cur: TypeId) -> Result<()> {
        let mut children = content(node);
        let Some(first) = children.next() else {
            return Err(error("expected <restriction> or <extension> in simpleContent"));
        };
        if xml::is_schema_element(&first, "restriction") {
            self.sdl.types[cur].kind = TypeKind::Restriction;
            self.simple_restriction(tns, &first, cur, false)?;
        } else if xml::is_schema_element(&first, "extension") {
            self.sdl.types[cur].kind = TypeKind::Extension;
            self.base(&first, cur, "extension")?;
            self.attributes(tns, &mut content(&first), cur, "extension")?;
        } else {
            return Err(unexpected(&first, "simpleContent"));
        }
        match children.next() {
            Some(extra) => Err(unexpected(&extra, "simpleContent")),
            None => Ok(()),
        }
    }

    /// The required `base` of a derivation.
    fn base(&mut self, node: &Node, cur: TypeId, what: &str) -> Result<()> {
        let Some(base) = xml::attribute(node, "base") else {
            return Err(fail(format!("Parsing Schema: {what} has no 'base' attribute")));
        };
        if let Some(encoder) = self.referred_encoder(node, &base, Some(cur)) {
            self.sdl.types[cur].encoder = Some(encoder);
        }
        Ok(())
    }

    /// The attributes that may end a type definition.
    fn attributes(&mut self, tns: &[u8], rest: &mut dyn Iterator<Item = Node>, cur: TypeId, inside: &str) -> Result<()> {
        for node in &mut *rest {
            if xml::is_schema_element(&node, "attribute") {
                self.attribute(tns, &node, Some(cur))?;
            } else if xml::is_schema_element(&node, "attributeGroup") {
                self.attribute_group(tns, &node, Some(cur))?;
            } else if xml::is_schema_element(&node, "anyAttribute") {
                break;
            } else {
                return Err(unexpected(&node, inside));
            }
        }
        match rest.next() {
            Some(extra) => Err(unexpected(&extra, inside)),
            None => Ok(()),
        }
    }

    fn simple_restriction(&mut self, tns: &[u8], node: &Node, cur: TypeId, simple: bool) -> Result<()> {
        if !simple {
            self.base(node, cur, "restriction")?;
        } else if let Some(base) = xml::attribute(node, "base")
            && let Some(encoder) = self.referred_encoder(node, &base, Some(cur))
        {
            self.sdl.types[cur].encoder = Some(encoder);
        }
        let mut children = content(node).peekable();
        if let Some(child) = children.next_if(|c| xml::is_schema_element(c, "simpleType")) {
            self.simple_type(tns, &child, Some(cur))?;
        }
        const NUMBERS: [&str; 9] = [
            "minExclusive", "minInclusive", "maxExclusive", "maxInclusive", "totalDigits", "fractionDigits",
            "length", "minLength", "maxLength",
        ];
        while let Some(facet) = children.next_if(|c| {
            NUMBERS.iter().chain(&["whiteSpace", "pattern", "enumeration"]).any(|name| xml::is_schema_element(c, name))
        }) {
            let Some(value) = xml::attribute(&facet, "value") else {
                return Err(error("missing restriction value"));
            };
            let name = String::from_utf8_lossy(&facet.name()).into_owned();
            if NUMBERS.contains(&name.as_str()) {
                parse_int(&value, &name, true)?;
            } else if name == "whiteSpace" {
                self.sdl.types[cur].white_space = Some(value);
            } else if name == "enumeration" && !self.sdl.types[cur].enumeration.contains(&value) {
                self.sdl.types[cur].enumeration.push(value);
            }
        }
        if !simple {
            return self.attributes(tns, &mut children, cur, "restriction");
        }
        match children.next() {
            Some(extra) => Err(unexpected(&extra, "restriction")),
            None => Ok(()),
        }
    }

    /// The content model at the start of `children`, if there is one.
    fn particle(&mut self, tns: &[u8], node: &Node, cur: TypeId) -> Result<bool> {
        let model = if xml::is_schema_element(node, "group") {
            self.group(tns, node, Some(cur))?
        } else if xml::is_schema_element(node, "all") {
            Some(self.all(tns, node, cur)?)
        } else if xml::is_schema_element(node, "choice") {
            Some(self.compositor(tns, node, cur, "choice")?)
        } else if xml::is_schema_element(node, "sequence") {
            Some(self.compositor(tns, node, cur, "sequence")?)
        } else {
            return Ok(false);
        };
        if model.is_some() {
            self.sdl.types[cur].model = model;
        }
        Ok(true)
    }

    fn complex_derivation(&mut self, tns: &[u8], node: &Node, cur: TypeId, what: &str) -> Result<()> {
        self.base(node, cur, what)?;
        let mut children = content(node).peekable();
        if let Some(first) = children.peek().cloned()
            && self.particle(tns, &first, cur)?
        {
            children.next();
        }
        self.attributes(tns, &mut children, cur, what)
    }

    fn complex_content(&mut self, tns: &[u8], node: &Node, cur: TypeId) -> Result<()> {
        let mut children = content(node);
        let Some(first) = children.next() else {
            return Err(error("<restriction> or <extension> expected in complexContent"));
        };
        if xml::is_schema_element(&first, "restriction") {
            self.sdl.types[cur].kind = TypeKind::Restriction;
            self.complex_derivation(tns, &first, cur, "restriction")?;
        } else if xml::is_schema_element(&first, "extension") {
            self.sdl.types[cur].kind = TypeKind::Extension;
            self.complex_derivation(tns, &first, cur, "extension")?;
        } else {
            return Err(unexpected(&first, "complexContent"));
        }
        match children.next() {
            Some(extra) => Err(unexpected(&extra, "complexContent")),
            None => Ok(()),
        }
    }

    fn complex_type(&mut self, tns: &[u8], node: &Node, cur: Option<TypeId>) -> Result<()> {
        let cur = match cur {
            Some(cur) => self.anonymous(TypeKind::Complex, tns, node, cur),
            None => self.named_type(TypeKind::Complex, tns, node, "complexType")?,
        };
        let mut children = content(node).peekable();
        if let Some(first) = children.peek().cloned() {
            if xml::is_schema_element(&first, "simpleContent") {
                self.simple_content(tns, &first, cur)?;
                children.next();
            } else if xml::is_schema_element(&first, "complexContent") {
                self.complex_content(tns, &first, cur)?;
                children.next();
            } else {
                if self.particle(tns, &first, cur)? {
                    children.next();
                }
                return self.attributes(tns, &mut children, cur, "complexType");
            }
        }
        match children.next() {
            Some(extra) => Err(unexpected(&extra, "complexType")),
            None => Ok(()),
        }
    }

    fn all(&mut self, tns: &[u8], node: &Node, cur: TypeId) -> Result<Model> {
        let mut model = Model::new(ModelKind::All(Vec::new()));
        min_max(node, &mut model)?;
        let mut parts = Vec::new();
        for child in content(node) {
            if !xml::is_schema_element(&child, "element") {
                return Err(unexpected(&child, "all"));
            }
            self.element(tns, &child, Some(cur), Some(&mut parts))?;
        }
        model.kind = ModelKind::All(parts);
        Ok(model)
    }

    /// A `choice` or a `sequence`.
    fn compositor(&mut self, tns: &[u8], node: &Node, cur: TypeId, what: &str) -> Result<Model> {
        let mut model = Model::new(ModelKind::Any);
        min_max(node, &mut model)?;
        let mut parts = Vec::new();
        for child in content(node) {
            let is = |name| xml::is_schema_element(&child, name);
            if is("element") {
                self.element(tns, &child, Some(cur), Some(&mut parts))?;
            } else if is("group") {
                parts.extend(self.group(tns, &child, Some(cur))?);
            } else if is("choice") {
                parts.push(self.compositor(tns, &child, cur, "choice")?);
            } else if is("sequence") {
                parts.push(self.compositor(tns, &child, cur, "sequence")?);
            } else if is("any") {
                let mut any = Model::new(ModelKind::Any);
                min_max(&child, &mut any)?;
                parts.push(any);
            } else {
                return Err(unexpected(&child, what));
            }
        }
        model.kind = if what == "choice" { ModelKind::Choice(parts) } else { ModelKind::Sequence(parts) };
        Ok(model)
    }

    /// A group definition, or a reference to one. Gives the model to put where
    /// the group stands, which a definition at the top level has nowhere for.
    fn group(&mut self, tns: &[u8], node: &Node, cur: Option<TypeId>) -> Result<Option<Model>> {
        let namens = target(node, tns);
        let name = xml::attribute(node, "name");
        let reference = if name.is_none() { xml::attribute(node, "ref") } else { None };
        let (mut model, group_key) = match (&name, &reference) {
            (Some(name), _) => (Model::new(ModelKind::Sequence(Vec::new())), key(&namens, name)),
            (None, Some(reference)) => {
                let (found, local) = resolve(node, reference);
                let namespace = found.map_or_else(|| namens.clone(), |ns| ns.href);
                let full = key(&namespace, &local);
                (Model::new(ModelKind::GroupRef(full.clone())), full)
            }
            (None, None) => return Err(error("group has no 'name' nor 'ref' attributes")),
        };
        let top = cur.is_none();
        let cur = match cur {
            Some(cur) => cur,
            None => {
                if self.sdl.groups.contains_key(&group_key) {
                    return Err(fail(format!(
                        "Parsing Schema: group '{}' already defined",
                        String::from_utf8_lossy(&group_key)
                    )));
                }
                let new = self.sdl.add_type(SchemaType::default());
                self.sdl.groups.insert(group_key, new);
                new
            }
        };
        min_max(node, &mut model)?;
        let mut children = content(node);
        if let Some(child) = children.next() {
            let kind = if xml::is_schema_element(&child, "choice") {
                "choice"
            } else if xml::is_schema_element(&child, "sequence") {
                "sequence"
            } else if xml::is_schema_element(&child, "all") {
                "all"
            } else {
                return Err(unexpected(&child, "group"));
            };
            if reference.is_some() {
                return Err(error("group has both 'ref' attribute and subcontent"));
            }
            let inner =
                if kind == "all" { self.all(tns, &child, cur)? } else { self.compositor(tns, &child, cur, kind)? };
            model.kind = match kind {
                "choice" => ModelKind::Choice(vec![inner]),
                "sequence" => ModelKind::Sequence(vec![inner]),
                _ => ModelKind::All(vec![inner]),
            };
        }
        if let Some(extra) = children.next() {
            return Err(unexpected(&extra, "group"));
        }
        if top {
            self.sdl.types[cur].model = Some(model);
            return Ok(None);
        }
        Ok(Some(model))
    }

    fn element(&mut self, tns: &[u8], node: &Node, cur: Option<TypeId>, parts: Option<&mut Vec<Model>>) -> Result<()> {
        let namens = target(node, tns);
        let name = xml::attribute(node, "name");
        let reference = if name.is_none() { xml::attribute(node, "ref") } else { None };
        let mut declared = SchemaType::default();
        match (name, &reference) {
            (Some(name), _) => {
                declared.name = name;
                declared.namens = Some(namens.clone());
            }
            (None, Some(reference)) => {
                let (found, local) = resolve(node, reference);
                let namespace = match found {
                    Some(ns) => {
                        declared.namens = Some(ns.href.clone());
                        ns.href
                    }
                    None => namens.clone(),
                };
                declared.reference = Some(key(&namespace, &local));
                declared.name = local;
            }
            (None, None) => return Err(error("element has no 'name' nor 'ref' attributes")),
        }
        let full = key(declared.namens.as_deref().unwrap_or_default(), &declared.name);
        let local = declared.name.clone();
        let id = self.sdl.add_type(declared);
        match cur {
            None => {
                if self.sdl.elements.contains_key(&full) {
                    return Err(fail(format!(
                        "Parsing Schema: element '{}' already defined",
                        String::from_utf8_lossy(&full)
                    )));
                }
                self.sdl.elements.insert(full, id);
            }
            Some(cur) => add_named(&mut self.sdl.types[cur].elements, local, id),
        }
        if let Some(parts) = parts {
            let mut model = Model::new(ModelKind::Element(id));
            min_max(node, &mut model)?;
            parts.push(model);
        }
        let both = |what: &str| fail(format!("Parsing Schema: element has both 'ref' and '{what}' attributes"));
        if let Some(value) = xml::attribute(node, "nillable") {
            if reference.is_some() {
                return Err(both("nillable"));
            }
            self.sdl.types[id].nillable = value.eq_ignore_ascii_case(b"true") || value == b"1";
        }
        if let Some(value) = xml::attribute(node, "fixed") {
            if reference.is_some() {
                return Err(both("fixed"));
            }
            self.sdl.types[id].fixed = Some(value);
        }
        if let Some(value) = xml::attribute(node, "default") {
            if reference.is_some() {
                return Err(error("element has both 'default' and 'fixed' attributes"));
            }
            self.sdl.types[id].default = Some(value);
        }
        self.sdl.types[id].form = form_of(node, xml::attribute(node, "form"), "elementFormDefault");
        let type_name = xml::attribute(node, "type");
        if let Some(type_name) = &type_name {
            if reference.is_some() {
                return Err(both("type"));
            }
            if let Some(encoder) = self.referred_encoder(node, type_name, Some(id)) {
                self.sdl.types[id].encoder = Some(encoder);
            }
        }
        let mut children = content(node).peekable();
        if let Some(child) =
            children.next_if(|c| xml::is_schema_element(c, "simpleType") || xml::is_schema_element(c, "complexType"))
        {
            if reference.is_some() {
                return Err(error("element has both 'ref' attribute and subtype"));
            }
            if type_name.is_some() {
                return Err(error("element has both 'type' attribute and subtype"));
            }
            if xml::is_schema_element(&child, "simpleType") {
                self.simple_type(tns, &child, Some(id))?;
            } else {
                self.complex_type(tns, &child, Some(id))?;
            }
        }
        for child in children {
            if !["unique", "key", "keyref"].iter().any(|name| xml::is_schema_element(&child, name)) {
                return Err(unexpected(&child, "element"));
            }
        }
        Ok(())
    }

    /// An attribute declaration, of a type or of the schema.
    fn attribute(&mut self, tns: &[u8], node: &Node, cur: Option<TypeId>) -> Result<()> {
        let namens = target(node, tns);
        let name = xml::attribute(node, "name");
        let reference = if name.is_none() { xml::attribute(node, "ref") } else { None };
        let mut declared = Attribute::default();
        let full = match (&name, &reference) {
            (Some(name), _) => {
                declared.namens = Some(namens.clone());
                key(&namens, name)
            }
            (None, Some(reference)) => {
                let (found, local) = resolve(node, reference);
                let namespace = match found {
                    Some(ns) => {
                        declared.namens = Some(ns.href.clone());
                        ns.href
                    }
                    None => namens.clone(),
                };
                let full = key(&namespace, &local);
                declared.reference = Some(full.clone());
                full
            }
            (None, None) => return Err(error("attribute has no 'name' nor 'ref' attributes")),
        };
        let taken = match cur {
            None => self.attributes.contains_key(&full),
            Some(cur) => self.sdl.types[cur].attribute(&full).is_some(),
        };
        if taken {
            return Err(fail(format!(
                "Parsing Schema: attribute '{}' already defined",
                String::from_utf8_lossy(&full)
            )));
        }
        let type_name = xml::attribute(node, "type");
        if let Some(type_name) = &type_name {
            if reference.is_some() {
                return Err(error("attribute has both 'ref' and 'type' attributes"));
            }
            declared.encoder = self.referred_encoder(node, type_name, cur);
        }
        for attribute in node.attributes() {
            let value = attribute.content();
            let namespace = attribute.ns().map(|ns| ns.href);
            match (attribute.name().as_slice(), &namespace) {
                (b"default", None) => declared.default = Some(value),
                (b"fixed", None) => declared.fixed = Some(value),
                (b"form", None) => {
                    declared.form = match value.as_slice() {
                        b"qualified" => Form::Qualified,
                        b"unqualified" => Form::Unqualified,
                        _ => Form::Default,
                    }
                }
                (b"name", None) => declared.name = Some(value),
                (b"id" | b"ref" | b"type", None) => {}
                (b"use", None) => {
                    declared.occurrence = match value.as_slice() {
                        b"prohibited" => Occurrence::Prohibited,
                        b"required" => Occurrence::Required,
                        b"optional" => Occurrence::Optional,
                        _ => Occurrence::Default,
                    }
                }
                (local, Some(namespace)) if namespace != ns::XSD => {
                    let (found, inner) = resolve(node, &value);
                    let extra = match found {
                        Some(ns) => (Some(ns.href), inner),
                        None => (None, value.clone()),
                    };
                    declared.extra.entry(key(namespace, local)).or_insert(extra);
                }
                _ => {}
            }
        }
        if declared.form == Form::Default {
            declared.form = form_of(node, None, "attributeFormDefault");
        }
        let mut children = content(node);
        if let Some(child) = children.next() {
            if !xml::is_schema_element(&child, "simpleType") {
                return Err(unexpected(&child, "attribute"));
            }
            if reference.is_some() {
                return Err(error("attribute has both 'ref' attribute and subtype"));
            }
            if type_name.is_some() {
                return Err(error("attribute has both 'type' attribute and subtype"));
            }
            let name = format!("anonymous{}", self.sdl.listed.len()).into_bytes();
            let holder = self.new_type(TypeKind::Simple, name, tns.to_vec());
            self.simple_type(tns, &child, Some(holder))?;
            declared.encoder = self.sdl.types[holder].encoder;
        }
        if let Some(extra) = children.next() {
            return Err(unexpected(&extra, "attribute"));
        }
        match cur {
            None => {
                self.attributes.insert(full, declared);
            }
            Some(cur) => self.sdl.types[cur].attributes.push((Some(full), declared)),
        }
        Ok(())
    }

    fn attribute_group(&mut self, tns: &[u8], node: &Node, cur: Option<TypeId>) -> Result<()> {
        let name = xml::attribute(node, "name");
        let reference = if name.is_none() { xml::attribute(node, "ref") } else { None };
        if name.is_none() && reference.is_none() {
            return Err(error("attributeGroup has no 'name' nor 'ref' attributes"));
        }
        let cur = match (cur, &reference) {
            (None, _) => {
                let local = name.or_else(|| reference.clone()).unwrap_or_default();
                let namens = target(node, tns);
                let full = key(&namens, &local);
                if self.attribute_groups.contains_key(&full) {
                    return Err(fail(format!(
                        "Parsing Schema: attributeGroup '{}' already defined",
                        String::from_utf8_lossy(&full)
                    )));
                }
                let new = self.new_type(TypeKind::Simple, local, namens);
                self.attribute_groups.insert(full, new);
                Some(new)
            }
            (Some(cur), Some(reference)) => {
                let (found, local) = resolve(node, reference);
                let full = key(&found.map(|ns| ns.href).unwrap_or_default(), &local);
                let placeholder = Attribute { reference: Some(full), ..Attribute::default() };
                self.sdl.types[cur].attributes.push((None, placeholder));
                None
            }
            (Some(cur), None) => Some(cur),
        };
        for child in content(node) {
            let is = |name| xml::is_schema_element(&child, name);
            if is("anyAttribute") {
                if reference.is_some() {
                    return Err(error("attributeGroup has both 'ref' attribute and subattribute"));
                }
                break;
            }
            if !is("attribute") && !is("attributeGroup") {
                return Err(unexpected(&child, "attributeGroup"));
            }
            if reference.is_some() {
                return Err(error("attributeGroup has both 'ref' attribute and subattribute"));
            }
            if is("attribute") {
                self.attribute(tns, &child, cur)?;
            } else {
                self.attribute_group(tns, &child, cur)?;
            }
        }
        Ok(())
    }

    /// Resolves the references, once every schema is read.
    pub(super) fn resolve_references(&mut self) -> Result<()> {
        let mut fixup = Fixup { busy_types: HashSet::new(), busy_attributes: HashSet::new(), depth: 0, depths: HashMap::new() };
        let attributes: Vec<Vec<u8>> = self.attributes.keys().cloned().collect();
        for name in attributes {
            let mut attribute = self.attributes[&name].clone();
            self.resolve_attribute(&mut fixup, &mut attribute)?;
            self.attributes.insert(name, attribute);
        }
        let groups: Vec<TypeId> = self.attribute_groups.values().copied().collect();
        let elements: Vec<TypeId> = self.sdl.elements.values().copied().collect();
        let model_groups: Vec<TypeId> = self.sdl.groups.values().copied().collect();
        let listed = self.sdl.listed.clone();
        for id in [groups, elements, model_groups, listed].concat() {
            self.resolve_type(&mut fixup, id)?;
        }
        Ok(())
    }

    fn resolve_attribute(&mut self, fixup: &mut Fixup, attribute: &mut Attribute) -> Result<()> {
        let Some(reference) = attribute.reference.take() else { return Ok(()) };
        if let Some(name) = find_by_reference(&self.attributes, &reference) {
            if !fixup.busy_attributes.insert(name.clone()) {
                return Err(fail(format!(
                    "Parsing Schema: recursive attribute 'ref' attribute '{}'",
                    String::from_utf8_lossy(&reference)
                )));
            }
            fixup.enter()?;
            let mut other = self.attributes[&name].clone();
            self.resolve_attribute(fixup, &mut other)?;
            self.attributes.insert(name.clone(), other.clone());
            fixup.depth -= 1;
            fixup.busy_attributes.remove(&name);
            attribute.name = attribute.name.take().or(other.name);
            attribute.namens = attribute.namens.take().or(other.namens);
            attribute.default = attribute.default.take().or(other.default);
            attribute.fixed = attribute.fixed.take().or(other.fixed);
            if attribute.form == Form::Default {
                attribute.form = other.form;
            }
            if attribute.occurrence == Occurrence::Default {
                attribute.occurrence = other.occurrence;
            }
            if !other.extra.is_empty() {
                attribute.extra = other.extra;
            }
            attribute.encoder = other.encoder;
        }
        if attribute.name.is_none() {
            let start = reference.iter().rposition(|&b| b == b':').map_or(0, |colon| colon + 1);
            attribute.name = Some(reference[start..].to_vec());
        }
        Ok(())
    }

    /// Puts the attributes of the group referred to into `into`.
    fn expand_group(
        &mut self,
        fixup: &mut Fixup,
        reference: &[u8],
        into: &mut Vec<(Option<Vec<u8>>, Attribute)>,
    ) -> Result<()> {
        let Some(name) = find_by_reference(&self.attribute_groups, reference) else { return Ok(()) };
        let group = self.attribute_groups[&name];
        if !fixup.busy_types.insert(group) {
            return Err(fail(format!(
                "Parsing Schema: recursive attributeGroup 'ref' attribute '{}'",
                String::from_utf8_lossy(reference)
            )));
        }
        fixup.enter()?;
        for (name, mut attribute) in self.sdl.types[group].attributes.clone() {
            match name {
                Some(name) => {
                    self.resolve_attribute(fixup, &mut attribute)?;
                    if !into.iter().any(|(k, _)| k.as_ref() == Some(&name)) {
                        into.push((Some(name), attribute));
                    }
                }
                None => {
                    if let Some(reference) = &attribute.reference {
                        self.expand_group(fixup, reference, into)?;
                        // As in PHP, a reference is followed once: the group it
                        // stood in does not get the attributes.
                        self.sdl.types[group]
                            .attributes
                            .retain(|(name, other)| name.is_some() || other.reference != attribute.reference);
                    }
                }
            }
        }
        fixup.depth -= 1;
        fixup.busy_types.remove(&group);
        Ok(())
    }

    fn resolve_model(&mut self, fixup: &mut Fixup, model: &mut Model) -> Result<u32> {
        fixup.enter()?;
        let mut depth = 0;
        if let ModelKind::GroupRef(reference) = &model.kind {
            let shown = String::from_utf8_lossy(reference).into_owned();
            let Some(&group) = self.sdl.groups.get(reference) else {
                return Err(fail(format!("Parsing Schema: unresolved group 'ref' attribute '{shown}'")));
            };
            if fixup.busy_types.contains(&group) {
                return Err(fail(format!("Parsing Schema: recursive group 'ref' attribute '{shown}'")));
            }
            self.resolve_type(fixup, group)?;
            model.kind = ModelKind::Group(group);
        }
        if model.max != 1
            && let ModelKind::Choice(parts) = &mut model.kind
        {
            let mut parts = std::mem::take(parts);
            for part in &mut parts {
                part.min = 0;
                part.max = model.max;
            }
            model.kind = ModelKind::All(parts);
            model.min = 1;
            model.max = 1;
        }
        match &mut model.kind {
            ModelKind::Group(group) => depth = fixup.depths.get(group).copied().unwrap_or(0),
            ModelKind::Sequence(parts) | ModelKind::All(parts) | ModelKind::Choice(parts) => {
                for part in parts {
                    depth = depth.max(self.resolve_model(fixup, part)?);
                }
            }
            _ => {}
        }
        fixup.depth -= 1;
        depth += 1;
        if depth > MAX_DEPTH {
            return Err(error("nesting level too deep"));
        }
        Ok(depth)
    }

    fn resolve_type(&mut self, fixup: &mut Fixup, id: TypeId) -> Result<()> {
        fixup.enter()?;
        fixup.busy_types.insert(id);
        if let Some(reference) = self.sdl.types[id].reference.take() {
            match find_by_reference(&self.sdl.elements, &reference) {
                Some(name) => {
                    let other = self.sdl.types[self.sdl.elements[&name]].clone();
                    let this = &mut self.sdl.types[id];
                    this.kind = other.kind;
                    this.encoder = other.encoder;
                    this.nillable |= other.nillable;
                    this.fixed = other.fixed.or(this.fixed.take());
                    this.default = other.default.or(this.default.take());
                    this.form = other.form;
                }
                None if reference == [ns::XSD, b":schema"].concat() => {
                    self.sdl.types[id].encoder = super::defaults::by_code(XSD_ANYXML);
                }
                None => {
                    return Err(fail(format!(
                        "Parsing Schema: unresolved element 'ref' attribute '{}'",
                        String::from_utf8_lossy(&reference)
                    )));
                }
            }
        }
        for (_, element) in self.sdl.types[id].elements.clone() {
            self.resolve_type(fixup, element)?;
        }
        if let Some(mut model) = self.sdl.types[id].model.take() {
            let depth = self.resolve_model(fixup, &mut model)?;
            self.sdl.types[id].model = Some(model);
            fixup.depths.insert(id, depth);
        }
        let attributes = std::mem::take(&mut self.sdl.types[id].attributes);
        if !attributes.is_empty() {
            let mut resolved = Vec::new();
            let mut groups = Vec::new();
            for (name, mut attribute) in attributes {
                match name {
                    Some(name) => {
                        self.resolve_attribute(fixup, &mut attribute)?;
                        resolved.push((Some(name), attribute));
                    }
                    None => groups.extend(attribute.reference),
                }
            }
            for reference in groups {
                self.expand_group(fixup, &reference, &mut resolved)?;
            }
            self.sdl.types[id].attributes = resolved;
        }
        fixup.busy_types.remove(&id);
        fixup.depth -= 1;
        Ok(())
    }
}

/// What is being resolved, to stop at a reference that comes back to itself.
struct Fixup {
    busy_types: HashSet<TypeId>,
    busy_attributes: HashSet<Vec<u8>>,
    depth: u32,
    /// How deeply the model of each type goes.
    depths: HashMap<TypeId, u32>,
}

impl Fixup {
    fn enter(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(error("nesting level too deep"));
        }
        Ok(())
    }
}

/// The key a `ref` means: itself, or its local name with no namespace.
fn find_by_reference<T>(map: &IndexMap<Vec<u8>, T>, reference: &[u8]) -> Option<Vec<u8>> {
    if map.contains_key(reference) {
        return Some(reference.to_vec());
    }
    let colon = reference.iter().rposition(|&b| b == b':')?;
    map.contains_key(&reference[colon..]).then(|| reference[colon..].to_vec())
}
