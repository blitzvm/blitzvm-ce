//! Reading and writing the virtual properties.
//!
//! Follows `ext/dom/node.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{
    collections::List, qualified_name, settings, this_object, wrap, wrap_option, Methods, NodeObject, NsObject,
};
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_libxml::{Node, NodeType};
use blitz_runtime::{Object, Value};

pub(super) fn methods(table: &mut Methods) {
    let classes =
        [
            "DOMNode",
            "DOMNameSpaceNode",
            "DOMNodeList",
            "DOMNamedNodeMap",
            "DOMXPath",
            "Dom\\NodeList",
            "Dom\\NamedNodeMap",
            "Dom\\DtdNamedNodeMap",
            "Dom\\HTMLCollection",
            "Dom\\XPath",
        ];
    table.add(&classes, "__read", read_method);
    table.add(&["DOMNode"], "__write", write_method);
}

fn read_method(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this_object(interp, args)?;
    let name = String::from_utf8_lossy(&args.str(0)).into_owned();
    warn_deprecated(interp, &object, &name)?;
    read(interp, &object, &name)
}

/// The properties that are deprecated, told when a script reads one (not
/// when the object is dumped).
fn warn_deprecated(interp: &Interp, object: &Object, name: &str) -> Result<()> {
    let Some(state) = object.internal::<NodeObject>() else { return Ok(()) };
    let kind = state.0.borrow().kind();
    let class = match (kind, name) {
        (NodeType::Document | NodeType::HtmlDocument, "config" | "actualEncoding") => "DOMDocument",
        (NodeType::Entity | NodeType::EntityDecl, "actualEncoding" | "encoding" | "version") => "DOMEntity",
        _ => return Ok(()),
    };
    if super::modern::is_modern(&state.0.borrow()) {
        return Ok(());
    }
    interp.deprecated(format!("Property {class}::${name} is deprecated"))
}

pub fn read(interp: &Interp, object: &Object, name: &str) -> Result<Value> {
    if let Some(state) = object.internal::<NodeObject>() {
        let node = state.0.borrow().clone();
        if super::modern::is_modern(&node) {
            return super::modern::read(interp, object, &node, name);
        }
        return read_node(interp, &node, name);
    }
    if let Some(list) = object.internal::<super::modern::Tokens>() {
        return Ok(super::modern::tokens_read(&list, name));
    }
    if let Some(state) = object.internal::<NsObject>() {
        return read_namespace(interp, &state, name);
    }
    if let Some(list) = object.internal::<List>() {
        return Ok(Value::Int(list.len() as i64));
    }
    if let Some(state) = object.internal::<super::xpath::XPathObject>() {
        return Ok(match name {
            "document" => state.document.clone(),
            _ => Value::Bool(state.register_node_namespaces.get()),
        });
    }
    // An object whose constructor has not run.
    Err(super::exception(interp, super::DomError::InvalidState))
}

fn text(value: impl Into<Vec<u8>>) -> Value {
    Value::str(value)
}

fn optional(value: Option<Vec<u8>>) -> Value {
    super::string_or_null(value)
}

/// The number of characters of UTF-8 text.
pub fn length_in_characters(text: &[u8]) -> usize {
    text.iter().filter(|&&b| b & 0xC0 != 0x80).count()
}

/// The document of a node, unless the node was made without one.
fn owner_document(node: &Node) -> Option<Node> {
    if node.is_document() || settings(node).hidden.get() {
        return None;
    }
    Some(node.document())
}

fn connected(node: &Node) -> bool {
    !settings(node).hidden.get() && node.document().contains(node)
}

fn element_children(node: &Node) -> Vec<Node> {
    node.children().into_iter().filter(|n| n.kind() == NodeType::Element).collect()
}

fn element_sibling(node: &Node, forward: bool) -> Option<Node> {
    let step = |n: &Node| if forward { n.next_sibling() } else { n.previous_sibling() };
    let mut next = step(node);
    while let Some(found) = next {
        if found.kind() == NodeType::Element {
            return Some(found);
        }
        next = step(&found);
    }
    None
}

pub fn node_name(node: &Node) -> Vec<u8> {
    match node.kind() {
        NodeType::Element | NodeType::Attribute => qualified_name(node),
        NodeType::Text => b"#text".to_vec(),
        NodeType::CData => b"#cdata-section".to_vec(),
        NodeType::Comment => b"#comment".to_vec(),
        NodeType::Document | NodeType::HtmlDocument => b"#document".to_vec(),
        NodeType::Fragment => b"#document-fragment".to_vec(),
        _ => node.name(),
    }
}

pub fn node_type(node: &Node) -> i64 {
    match node.kind() {
        NodeType::Element => 1,
        NodeType::Attribute => 2,
        NodeType::Text => 3,
        NodeType::CData => 4,
        NodeType::EntityRef => 5,
        NodeType::Entity => 6,
        NodeType::Pi => 7,
        NodeType::Comment => 8,
        NodeType::Document => 9,
        NodeType::DocumentType | NodeType::Dtd => 10,
        NodeType::Fragment => 11,
        NodeType::Notation => 12,
        NodeType::HtmlDocument => 13,
        NodeType::ElementDecl => 15,
        NodeType::AttributeDecl => 16,
        NodeType::EntityDecl => 17,
        NodeType::NamespaceDecl => 18,
        NodeType::XInclude => 19,
    }
}

fn node_value(node: &Node) -> Value {
    use NodeType::*;
    match node.kind() {
        Attribute | Text | Element | Comment | CData | Pi => text(node.content()),
        _ => Value::Null,
    }
}

fn text_content(node: &Node) -> Vec<u8> {
    match node.kind() {
        NodeType::DocumentType | NodeType::Dtd | NodeType::Notation => Vec::new(),
        _ => node.content(),
    }
}

/// The value of an attribute that must be in no namespace, "" if absent.
fn plain_attribute(node: &Node, name: &[u8]) -> Vec<u8> {
    let found = node.attributes().into_iter().find(|a| a.ns().is_none() && a.name() == name);
    found.map_or_else(Vec::new, |a| a.content())
}

pub fn read_node(interp: &Interp, node: &Node, name: &str) -> Result<Value> {
    use NodeType::*;
    let kind = node.kind();
    let named = matches!(kind, Element | Attribute);
    Ok(match name {
        "nodeName" | "tagName" => text(node_name(node)),
        "name" if kind == DocumentType || kind == Dtd => text(node.name()),
        // Before the `Dom` classes an attribute's name is its local one.
        "name" if kind == Attribute => text(node.name()),
        "name" => text(node_name(node)),
        "target" => text(node.name()),
        "nodeValue" => node_value(node),
        "nodeType" => Value::Int(node_type(node)),
        "textContent" => text(text_content(node)),
        "parentNode" => wrap_option(interp, node.parent())?,
        "parentElement" => wrap_option(interp, node.parent().filter(|p| p.kind() == Element))?,
        "childNodes" => List::object(interp, List::children(node))?,
        "firstChild" => wrap_option(interp, node.first_child())?,
        "lastChild" => wrap_option(interp, node.last_child())?,
        "previousSibling" => wrap_option(interp, node.previous_sibling())?,
        "nextSibling" => wrap_option(interp, node.next_sibling())?,
        "attributes" if kind == Element => List::object(interp, List::Attributes(node.clone()))?,
        "attributes" => Value::Null,
        "isConnected" => Value::Bool(connected(node)),
        "ownerDocument" => wrap_option(interp, owner_document(node))?,
        "namespaceURI" => optional(node.ns().map(|ns| ns.href).filter(|_| named)),
        "prefix" => text(node.ns().and_then(|ns| ns.prefix).filter(|_| named).unwrap_or_default()),
        "localName" => optional(named.then(|| node.name())),
        "baseURI" => optional(node.base_uri()),
        "data" => text(node.content()),
        "length" => Value::Int(length_in_characters(&node.content()) as i64),
        "previousElementSibling" => wrap_option(interp, element_sibling(node, false))?,
        "nextElementSibling" => wrap_option(interp, element_sibling(node, true))?,
        "specified" => Value::Bool(true),
        "value" => text(node.content()),
        "ownerElement" => wrap_option(interp, node.parent())?,
        "schemaTypeInfo" | "config" | "actualEncoding" if !node.is_document() => Value::Null,
        "config" => Value::Null,
        "className" => text(plain_attribute(node, b"class")),
        "id" => text(plain_attribute(node, b"id")),
        "firstElementChild" => wrap_option(interp, element_children(node).into_iter().next())?,
        "lastElementChild" => wrap_option(interp, element_children(node).pop())?,
        "childElementCount" => Value::Int(element_children(node).len() as i64),
        "wholeText" => {
            let mut first = node.clone();
            while let Some(before) = first.previous_sibling().filter(|n| matches!(n.kind(), Text | CData)) {
                first = before;
            }
            let mut whole = Vec::new();
            let mut next = Some(first);
            while let Some(part) = next.filter(|n| matches!(n.kind(), Text | CData)) {
                whole.extend(part.content());
                next = part.next_sibling();
            }
            text(whole)
        }
        "doctype" => wrap_option(interp, node.doctype())?,
        "implementation" => Value::Object(interp.new_internal_object(b"DOMImplementation")?),
        "documentElement" => wrap_option(interp, element_children(node).into_iter().next())?,
        "encoding" | "xmlEncoding" | "actualEncoding" if node.is_document() => optional(node.encoding()),
        "version" | "xmlVersion" if !node.is_document() => Value::Null,
        "encoding" => Value::Null,
        "xmlEncoding" => optional(node.encoding()),
        "standalone" | "xmlStandalone" => Value::Bool(node.standalone()),
        "version" | "xmlVersion" => optional(node.version()),
        "documentURI" => optional(node.url()),
        "strictErrorChecking" => Value::Bool(settings(node).strict_error_checking.get()),
        "formatOutput" => Value::Bool(settings(node).format_output.get()),
        "validateOnParse" => Value::Bool(settings(node).validate_on_parse.get()),
        "resolveExternals" => Value::Bool(settings(node).resolve_externals.get()),
        "preserveWhiteSpace" => Value::Bool(settings(node).preserve_white_space.get()),
        "recover" => Value::Bool(settings(node).recover.get()),
        "substituteEntities" => Value::Bool(settings(node).substitute_entities.get()),
        "publicId" | "systemId" => {
            let (public, system) = node.external_ids();
            let id = if name == "publicId" { public } else { system };
            match kind {
                // An entity has them only when it is an unparsed one.
                EntityDecl | Entity => optional(id.filter(|_| node.entity_notation().is_some())),
                _ => text(id.unwrap_or_default()),
            }
        }
        "notationName" => optional(node.entity_notation()),
        "internalSubset" => optional(internal_subset(node)),
        "entities" => List::object(interp, List::Declarations(node.clone(), false))?,
        "notations" => List::object(interp, List::Declarations(node.clone(), true))?,
        _ => Value::Null,
    })
}

/// The declarations between the brackets of a doctype.
fn internal_subset(node: &Node) -> Option<Vec<u8>> {
    let declarations = node.children();
    if declarations.is_empty() || node.document().doctype().as_ref() != Some(node) {
        return None;
    }
    let mut out = Vec::new();
    for declaration in declarations {
        out.extend(blitz_libxml::dump_xml(&declaration, None, 0).unwrap_or_default());
        if !out.ends_with(b"\n") {
            out.push(b'\n');
        }
    }
    Some(out)
}

fn read_namespace(interp: &Interp, state: &NsObject, name: &str) -> Result<Value> {
    let prefix = state.ns.prefix.clone();
    Ok(match name {
        "nodeName" => {
            let mut full = b"xmlns".to_vec();
            if let Some(prefix) = prefix {
                full.push(b':');
                full.extend(prefix);
            }
            text(full)
        }
        "nodeValue" | "namespaceURI" => text(state.ns.href.clone()),
        "nodeType" => Value::Int(18),
        "prefix" => text(prefix.unwrap_or_default()),
        "localName" => text(prefix.unwrap_or_else(|| b"xmlns".to_vec())),
        "isConnected" => Value::Bool(connected(&state.parent)),
        "ownerDocument" => wrap(interp, &state.parent.document())?,
        "parentNode" | "parentElement" => wrap(interp, &state.parent)?,
        _ => Value::Null,
    })
}

fn write_method(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this_object(interp, args)?;
    if object.internal::<NodeObject>().is_none() {
        return Err(super::exception(interp, super::DomError::InvalidState));
    }
    let node = super::node_of(interp, &object)?;
    let name = String::from_utf8_lossy(&args.str(0)).into_owned();
    write(interp, args, &node, &name, args.get(1))?;
    Ok(Value::Null)
}

/// `nodeValue` of an element reads entity references in the text, as
/// `createElement` does.
pub(super) fn set_parsed_content(interp: &Interp, node: &Node, value: &[u8]) -> Result<()> {
    let holder = crate::ext::libxml::quietly(interp, "DOMNode::nodeValue", || {
        node.document().new_element_with(b"content", value)
    })?;
    for child in node.children() {
        child.unlink();
    }
    for child in holder.children() {
        node.insert(&child, None);
    }
    Ok(())
}

fn set_plain_attribute(node: &Node, name: &[u8], value: &[u8]) {
    match node.attributes().into_iter().find(|a| a.ns().is_none() && a.name() == name) {
        Some(attribute) => attribute.set_children_text(value),
        None => {
            let attribute = node.document().new_attribute(name, value);
            node.add_attribute(&attribute);
        }
    }
}

fn write(interp: &Interp, args: &Args, node: &Node, name: &str, value: Value) -> Result<()> {
    use NodeType::*;
    let text = match &value {
        Value::Null => Vec::new(),
        Value::Bool(_) => Vec::new(),
        other => interp.to_string(other)?.to_vec(),
    };
    let flag = blitz_runtime::convert::to_bool(&value);
    let kind = node.kind();
    match name {
        "nodeValue" => match kind {
            Element | Attribute => set_parsed_content(interp, node, &text)?,
            _ => node.set_text(&text),
        },
        "textContent" => match kind {
            // `dom_node_text_content_write`: there is a text node even for
            // empty text.
            Element | Attribute | Fragment if text.is_empty() => {
                node.set_children_text(&text);
                node.insert(&node.document().new_text(b""), None);
            }
            Element | Attribute | Fragment => node.set_children_text(&text),
            _ => node.set_text(&text),
        },
        // Outside the modern DOM a written value is read for entity references.
        "value" if super::modern::is_modern(node) => node.set_children_text(&text),
        "value" => set_parsed_content(interp, node, &text)?,
        "data" => node.set_text(&text),
        "className" => set_plain_attribute(node, b"class", &text),
        "id" => {
            set_plain_attribute(node, b"id", &text);
            // The element can be found by it from now on.
            if let Some(attribute) = node.attributes().into_iter().find(|a| a.ns().is_none() && a.name() == b"id") {
                attribute.set_id(true);
            }
        }
        "prefix" => set_prefix(interp, args, node, &text)?,
        "encoding" => {
            if value.is_null() || !blitz_libxml::known_encoding(&text) {
                return Err(interp.value_error("Invalid document encoding"));
            }
            node.set_encoding(Some(&text));
        }
        "standalone" | "xmlStandalone" => node.set_standalone(flag),
        "version" | "xmlVersion" => node.set_version((!value.is_null()).then_some(&text[..])),
        "documentURI" => node.set_url((!value.is_null()).then_some(&text[..])),
        "strictErrorChecking" => settings(node).strict_error_checking.set(flag),
        "formatOutput" => settings(node).format_output.set(flag),
        "validateOnParse" => settings(node).validate_on_parse.set(flag),
        "resolveExternals" => settings(node).resolve_externals.set(flag),
        "preserveWhiteSpace" => settings(node).preserve_white_space.set(flag),
        "recover" => settings(node).recover.set(flag),
        "substituteEntities" => settings(node).substitute_entities.set(flag),
        _ => {}
    }
    Ok(())
}

fn set_prefix(interp: &Interp, args: &Args, node: &Node, prefix: &[u8]) -> Result<()> {
    if !matches!(node.kind(), NodeType::Element | NodeType::Attribute) {
        return Ok(());
    }
    let Some(ns) = node.ns() else { return Ok(()) };
    // Read, like any name, up to a NUL byte.
    let prefix = prefix.split(|&b| b == 0).next().filter(|p| !p.is_empty());
    if ns.prefix.as_deref() == prefix {
        return Ok(());
    }
    let refused = prefix == Some(b"xml") && ns.href != super::XML_NAMESPACE
        || node.kind() == NodeType::Attribute
            && (prefix == Some(b"xmlns") && ns.href != super::XMLNS_NAMESPACE || node.name() == b"xmlns");
    let element = if node.kind() == NodeType::Element { Some(node.clone()) } else { node.parent() };
    let declared = !refused
        && element.is_some_and(|element| {
            let same = element.declarations().iter().any(|d| d.prefix.as_deref() == prefix && d.href == ns.href);
            let new = blitz_libxml::Ns { prefix: prefix.map(<[u8]>::to_vec), href: ns.href.clone() };
            (same || element.declare_ns(&new).is_some()) && node.use_ns(prefix, &ns.href)
        });
    if !declared {
        super::fail(interp, node, args, super::DomError::Namespace)?;
    }
    Ok(())
}
