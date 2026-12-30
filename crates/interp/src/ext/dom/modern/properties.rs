//! The virtual properties of the `Dom` classes.
//!
//! Follows `ext/dom/html_document.c` and `ext/dom/node.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{folds_case, is_html_element, namespace_of, HTML_NAMESPACE};
use crate::builtin::Args;
use crate::control::Result;
use crate::ext::dom::collections::{List, NsFilter};
use crate::ext::dom::properties::{length_in_characters, node_name, node_type};
use crate::ext::dom::{
    qualified_name, settings, this_object, wrap, wrap_option, DomError, Methods, NodeObject,
};
use crate::interp::Interp;
use blitz_libxml::{Node, NodeType};
use blitz_runtime::{Object, Value};

pub(super) fn methods(table: &mut Methods) {
    table.add(&["Dom\\Node"], "__read", read_method);
    table.add(&["Dom\\Node"], "__write", write_method);
}

fn read_method(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this_object(interp, args)?;
    let name = String::from_utf8_lossy(&args.str(0)).into_owned();
    crate::ext::dom::properties::read(interp, &object, &name)
}

fn write_method(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this_object(interp, args)?;
    let node = crate::ext::dom::node_of(interp, &object)?;
    let name = String::from_utf8_lossy(&args.str(0)).into_owned();
    write(interp, &node, &name, &args.get(1))?;
    Ok(Value::Null)
}

fn text(value: impl Into<Vec<u8>>) -> Value {
    Value::str(value)
}

fn optional(value: Option<Vec<u8>>) -> Value {
    crate::ext::dom::string_or_null(value)
}

/// `nodeName` and `tagName`: upper case for HTML in an HTML document.
pub fn name_of(node: &Node) -> Vec<u8> {
    match node.kind() {
        NodeType::Element if folds_case(node) => qualified_name(node).to_ascii_uppercase(),
        _ => node_name(node),
    }
}

/// The URL of a document, `about:blank` for one without.
pub fn url_of(document: &Node) -> Vec<u8> {
    document.url().unwrap_or_else(|| b"about:blank".to_vec())
}

fn base_uri(node: &Node) -> Vec<u8> {
    match node.base_uri() {
        Some(base) if !base.is_empty() => base,
        _ => url_of(&node.document()),
    }
}

/// The text below a node, as `textContent` gives it.
pub fn descendant_text(node: &Node, out: &mut Vec<u8>) {
    for child in node.children() {
        match child.kind() {
            NodeType::Text | NodeType::CData => out.extend(child.content()),
            NodeType::EntityRef => out.extend(child.content()),
            _ => descendant_text(&child, out),
        }
    }
}

pub fn element_children(node: &Node) -> Vec<Node> {
    node.children().into_iter().filter(|n| n.kind() == NodeType::Element).collect()
}

fn element_sibling(node: &Node, forward: bool) -> Option<Node> {
    let step = |n: &Node| if forward { n.next_sibling() } else { n.previous_sibling() };
    std::iter::successors(step(node), step).find(|n| n.kind() == NodeType::Element)
}

pub fn document_element(document: &Node) -> Option<Node> {
    document.children().into_iter().find(|n| n.kind() == NodeType::Element)
}

/// The `body` or `frameset` of an HTML document.
pub fn body_element(document: &Node) -> Option<Node> {
    let root = document_element(document).filter(|r| is_html_element(r) && r.name() == b"html")?;
    element_children(&root)
        .into_iter()
        .find(|c| is_html_element(c) && matches!(&c.name()[..], b"body" | b"frameset"))
}

pub fn head_element(document: &Node) -> Option<Node> {
    let root = document_element(document).filter(|r| is_html_element(r) && r.name() == b"html")?;
    element_children(&root).into_iter().find(|c| is_html_element(c) && c.name() == b"head")
}

fn first_below(node: &Node, wanted: &dyn Fn(&Node) -> bool) -> Option<Node> {
    for child in element_children(node) {
        if wanted(&child) {
            return Some(child);
        }
        if let Some(found) = first_below(&child, wanted) {
            return Some(found);
        }
    }
    None
}

const SVG_NAMESPACE: &[u8] = b"http://www.w3.org/2000/svg";

/// The element the `title` of a document is in.
pub fn title_element(document: &Node) -> Option<Node> {
    let root = document_element(document)?;
    if root.name() == b"svg" && namespace_of(&root) == SVG_NAMESPACE {
        return element_children(&root)
            .into_iter()
            .find(|c| c.name() == b"title" && namespace_of(c) == SVG_NAMESPACE);
    }
    let title = |n: &Node| is_html_element(n) && n.name() == b"title";
    if title(&root) {
        return Some(root);
    }
    first_below(&root, &title)
}

fn child_text(node: &Node) -> Vec<u8> {
    let texts = node.children().into_iter().filter(|c| matches!(c.kind(), NodeType::Text | NodeType::CData));
    texts.flat_map(|c| c.content()).collect()
}

/// Runs of ASCII white space become one space, and the ends are trimmed.
fn collapse(text: &[u8]) -> Vec<u8> {
    let words: Vec<&[u8]> = text.split(|b| b.is_ascii_whitespace()).filter(|w| !w.is_empty()).collect();
    words.join(&b' ')
}

/// The value of an attribute in no namespace.
pub fn plain_attribute(element: &Node, name: &[u8]) -> Option<Vec<u8>> {
    let found = element.attributes().into_iter().find(|a| a.ns().is_none() && a.name() == name);
    found.map(|a| a.content())
}

fn title_of(document: &Node) -> Vec<u8> {
    let Some(element) = title_element(document) else { return Vec::new() };
    collapse(&child_text(&element))
}

/// The same object each time.
fn implementation(interp: &Interp, document: &Node) -> Result<Value> {
    let settings = settings(document);
    if let Some(object) = settings.implementation.borrow().as_ref() {
        return Ok(Value::Object(object.clone()));
    }
    let object = interp.new_internal_object(b"Dom\\Implementation")?;
    *settings.implementation.borrow_mut() = Some(object.clone());
    Ok(Value::Object(object))
}

/// The elements among a node's children; the same object each time.
fn children(interp: &Interp, object: &Object, node: &Node) -> Result<Value> {
    let state = object.internal::<NodeObject>();
    if let Some(list) = state.as_ref().and_then(|state| state.2.borrow().clone()) {
        return Ok(Value::Object(list));
    }
    let list = List::tagged(interp, node, NsFilter::ChildElements, Vec::new())?;
    let list = List::object_as(interp, list, b"Dom\\HTMLCollection")?;
    if let (Some(state), Value::Object(made)) = (state, &list) {
        *state.2.borrow_mut() = Some(made.clone());
    }
    Ok(list)
}

/// The `TokenList` of an element's classes; the same object each time.
fn class_list(interp: &Interp, object: &Object) -> Result<Value> {
    let Some(state) = object.internal::<NodeObject>() else { return Ok(Value::Null) };
    if let Some(list) = state.1.borrow().as_ref() {
        return Ok(Value::Object(list.clone()));
    }
    let list = interp.new_internal_object(b"Dom\\TokenList")?;
    list.set_internal(std::rc::Rc::new(super::element::Tokens(state.0.borrow().clone())));
    *state.1.borrow_mut() = Some(list.clone());
    Ok(Value::Object(list))
}

pub fn read(interp: &Interp, object: &Object, node: &Node, name: &str) -> Result<Value> {
    let kind = node.kind();
    let is_element = kind == NodeType::Element;
    let named = is_element || kind == NodeType::Attribute;
    Ok(match name {
        "nodeType" => Value::Int(node_type(node)),
        "nodeName" | "tagName" => text(name_of(node)),
        "name" => text(node_name(node)),
        "baseURI" => text(base_uri(node)),
        // A notation hangs off its doctype without being among its children.
        "isConnected" if kind == NodeType::Notation => {
            Value::Bool(node.parent().is_some_and(|doctype| node.document().contains(&doctype)))
        }
        "isConnected" => Value::Bool(node.document().contains(node)),
        // A doctype of an `Implementation` is in no document yet.
        "ownerDocument" if node.is_document() || super::settings(node).hidden.get() => Value::Null,
        "ownerDocument" => wrap(interp, &node.document())?,
        "parentNode" => wrap_option(interp, node.parent().filter(|_| kind != NodeType::Attribute))?,
        "parentElement" => {
            let parent = node.parent().filter(|p| p.kind() == NodeType::Element && kind != NodeType::Attribute);
            wrap_option(interp, parent)?
        }
        "childNodes" => List::object(interp, List::children(node))?,
        // `dom_node_children_valid`: a doctype shows no children.
        "firstChild" | "lastChild" if matches!(kind, NodeType::Dtd | NodeType::DocumentType) => Value::Null,
        "firstChild" => wrap_option(interp, node.first_child())?,
        "lastChild" => wrap_option(interp, node.last_child())?,
        "previousSibling" if kind == NodeType::Attribute => Value::Null,
        "nextSibling" if kind == NodeType::Attribute => Value::Null,
        "previousSibling" => wrap_option(interp, node.previous_sibling())?,
        "nextSibling" => wrap_option(interp, node.next_sibling())?,
        "nodeValue" => match kind {
            NodeType::Attribute | NodeType::Text | NodeType::CData | NodeType::Comment | NodeType::Pi => {
                text(node.content())
            }
            _ => Value::Null,
        },
        "textContent" => match kind {
            NodeType::Element | NodeType::Fragment => {
                let mut out = Vec::new();
                descendant_text(node, &mut out);
                text(out)
            }
            // In no document, a doctype is not yet bound by the standard.
            NodeType::Dtd if super::settings(node).hidden.get() => text(node.content()),
            NodeType::Document | NodeType::HtmlDocument | NodeType::Dtd | NodeType::DocumentType => Value::Null,
            NodeType::Notation | NodeType::EntityDecl | NodeType::Entity => Value::Null,
            _ => text(node.content()),
        },
        "namespaceURI" => optional(node.ns().map(|ns| ns.href).filter(|h| !h.is_empty())),
        "prefix" => optional(node.ns().and_then(|ns| ns.prefix).filter(|p| named && !p.is_empty())),
        "localName" => text(node.name()),
        "attributes" => List::object(interp, List::Attributes(node.clone()))?,
        "children" => children(interp, object, node)?,
        "firstElementChild" => wrap_option(interp, element_children(node).into_iter().next())?,
        "lastElementChild" => wrap_option(interp, element_children(node).pop())?,
        "childElementCount" => Value::Int(element_children(node).len() as i64),
        "previousElementSibling" => wrap_option(interp, element_sibling(node, false))?,
        "nextElementSibling" => wrap_option(interp, element_sibling(node, true))?,
        "id" => text(plain_attribute(node, b"id").unwrap_or_default()),
        "className" => text(plain_attribute(node, b"class").unwrap_or_default()),
        "classList" => class_list(interp, object)?,
        "value" => text(node.content()),
        "ownerElement" => wrap_option(interp, node.parent())?,
        "specified" => Value::Bool(true),
        "data" => text(node.content()),
        "length" => Value::Int(length_in_characters(&node.content()) as i64),
        "wholeText" => {
            let is_text = |n: &Node| matches!(n.kind(), NodeType::Text | NodeType::CData);
            let mut first = node.clone();
            while let Some(previous) = first.previous_sibling().filter(is_text) {
                first = previous;
            }
            let mut whole = Vec::new();
            let mut next = Some(first);
            while let Some(current) = next.filter(is_text) {
                whole.extend(current.content());
                next = current.next_sibling();
            }
            text(whole)
        }
        "target" => text(node.name()),
        "publicId" | "systemId" | "notationName" if matches!(node.kind(), NodeType::EntityDecl | NodeType::Entity) => {
            crate::ext::dom::properties::read_node(interp, node, name)?
        }
        "publicId" => text(node.external_ids().0.unwrap_or_default()),
        "systemId" => text(node.external_ids().1.unwrap_or_default()),
        "internalSubset" => crate::ext::dom::properties::read_node(interp, node, name)?,
        "entities" => List::object_as(interp, List::Declarations(node.clone(), false), b"Dom\\DtdNamedNodeMap")?,
        "notations" => List::object_as(interp, List::Declarations(node.clone(), true), b"Dom\\DtdNamedNodeMap")?,
        "implementation" => implementation(interp, node)?,
        "URL" | "documentURI" => text(url_of(node)),
        "characterSet" | "charset" | "inputEncoding" | "xmlEncoding" => {
            text(node.encoding().unwrap_or_else(|| b"UTF-8".to_vec()))
        }
        "doctype" => wrap_option(interp, node.doctype())?,
        "documentElement" => wrap_option(interp, document_element(node))?,
        "body" => wrap_option(interp, body_element(node))?,
        "head" => wrap_option(interp, head_element(node))?,
        "title" => text(title_of(node)),
        "xmlStandalone" => Value::Bool(node.standalone()),
        "xmlVersion" => text(node.version().unwrap_or_else(|| b"1.0".to_vec())),
        "formatOutput" => Value::Bool(settings(node).format_output.get()),
        "innerHTML" => text(super::serialize::inner_markup(interp, node)?),
        "outerHTML" => text(super::serialize::outer_markup(interp, node)?),
        "substitutedNodeValue" => text(node.content()),
        _ => return Err(crate::ext::dom::exception(interp, DomError::InvalidState)),
    })
}

/// Replaces the children of an element or fragment with one text node.
fn replace_all_text(node: &Node, value: &[u8]) {
    for child in node.children() {
        child.unlink();
    }
    if !value.is_empty() {
        let child = node.document().new_text(value);
        node.insert(&child, None);
    }
}

fn set_plain_attribute(element: &Node, name: &[u8], value: &[u8]) {
    match element.attributes().into_iter().find(|a| a.ns().is_none() && a.name() == name) {
        Some(attribute) => attribute.set_children_text(value),
        None => {
            let attribute = element.document().new_attribute(name, value);
            element.add_attribute(&attribute);
            super::register_id(element, &attribute);
        }
    }
}

fn set_title(document: &Node, value: &[u8]) {
    let existing = title_element(document);
    let title = match existing {
        Some(title) => title,
        None => {
            let Some(root) = document_element(document) else { return };
            let namespace = namespace_of(&root);
            let parent = if namespace == SVG_NAMESPACE && root.name() == b"svg" {
                root.clone()
            } else if namespace == HTML_NAMESPACE {
                let Some(head) = head_element(document) else { return };
                head
            } else {
                return;
            };
            let title = document.new_element(b"title");
            title.set_ns_kept(None, &namespace);
            let first = parent.first_child().filter(|_| namespace == SVG_NAMESPACE);
            parent.insert(&title, first.as_ref());
            title
        }
    };
    for child in title.children() {
        child.unlink();
    }
    // PHP puts in a text node even when it is empty.
    title.insert(&document.new_text(value), None);
}

fn set_body(interp: &Interp, document: &Node, value: &Value) -> Result<()> {
    let new = match value {
        Value::Object(object) => Some(crate::ext::dom::node_of(interp, object)?),
        _ => None,
    };
    let fits = |n: &Node| is_html_element(n) && matches!(&n.name()[..], b"body" | b"frameset");
    let Some(new) = new.filter(fits) else {
        let message = "The new body must either be a body or a frameset tag";
        return Err(super::raise(interp, DomError::HierarchyRequest, message));
    };
    let old = body_element(document);
    if old.as_ref() == Some(&new) {
        return Ok(());
    }
    if !new.same_document(document) {
        new.move_to(document);
    }
    if let Some(old) = old {
        if let Some(parent) = old.parent() {
            parent.insert(&new, Some(&old));
            old.unlink();
        }
        return Ok(());
    }
    let Some(root) = document_element(document) else {
        let message = "A body can only be set if there is a document element";
        return Err(super::raise(interp, DomError::HierarchyRequest, message));
    };
    root.insert(&new, None);
    Ok(())
}

pub fn write(interp: &Interp, node: &Node, name: &str, value: &Value) -> Result<()> {
    let kind = node.kind();
    match name {
        "body" => return set_body(interp, node, value),
        "xmlStandalone" => {
            node.set_standalone(interp.truthy(value)?);
            return Ok(());
        }
        "formatOutput" => {
            settings(node).format_output.set(interp.truthy(value)?);
            return Ok(());
        }
        _ => {}
    }
    let value = interp.to_string(value)?;
    let value: &[u8] = &value;
    match name {
        "textContent" if matches!(kind, NodeType::Document | NodeType::HtmlDocument) => {
            let class = super::class_name(node);
            return Err(interp.error(format!("Cannot modify readonly property {class}::$textContent")));
        }
        "nodeValue" | "textContent" => match kind {
            NodeType::Element | NodeType::Fragment if name == "textContent" => {
                replace_all_text(node, value);
                // `dom_node_text_content_write` adds a text node even for none.
                if value.is_empty() {
                    node.insert(&node.document().new_text(b""), None);
                }
            }
            NodeType::Attribute => node.set_children_text(value),
            NodeType::Text | NodeType::CData | NodeType::Comment | NodeType::Pi => node.set_text(value),
            _ => {}
        },
        "data" => node.set_text(value),
        "value" => node.set_children_text(value),
        // Written this way it is an ID in any document.
        "id" => {
            set_plain_attribute(node, b"id", value);
            if let Some(id) = node.attributes().into_iter().find(|a| a.ns().is_none() && a.name() == b"id") {
                id.set_id(true);
            }
        }
        "className" => set_plain_attribute(node, b"class", value),
        // The entity references in it are read, as in markup.
        "substitutedNodeValue" => crate::ext::dom::properties::set_parsed_content(interp, node, value)?,
        "title" => set_title(node, value),
        "URL" | "documentURI" => node.set_url(Some(value)),
        "characterSet" | "charset" | "inputEncoding" => {
            // The name is kept as the encoding standard spells it.
            let Some(encoding) = encoding_rs::Encoding::for_label(value) else {
                return Err(interp.value_error("Invalid document encoding"));
            };
            node.set_encoding(Some(encoding.name().as_bytes()));
        }
        "xmlVersion" => {
            if value != b"1.0" && value != b"1.1" {
                return Err(interp.value_error("Invalid XML version"));
            }
            node.set_version(Some(value));
        }
        "innerHTML" => super::serialize::set_inner_markup(interp, node, value)?,
        "outerHTML" => super::serialize::set_outer_markup(interp, node, value)?,
        _ => return Err(crate::ext::dom::exception(interp, DomError::InvalidState)),
    }
    Ok(())
}
