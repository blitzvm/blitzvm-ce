//! The methods of character data, and of an element that place nodes beside
//! it, list its namespaces or rename it.
//!
//! Follows `ext/dom/characterdata.c` and `ext/dom/element.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{is_html_element, namespace_of, raise, validate_and_extract, HTML_NAMESPACE};
use crate::builtin::Args;
use crate::control::Result;
use crate::ext::dom::{
    arg_node, exception, this_node, wrap, DomError, Methods, XMLNS_NAMESPACE, XML_NAMESPACE,
};
use crate::interp::Interp;
use blitz_libxml::{Node, NodeType};
use blitz_runtime::{Array, Value};

pub(super) fn methods(table: &mut Methods) {
    let data: &[&str] = &["Dom\\CharacterData"];
    table.add(data, "substringData", substring_data);
    table.add(data, "appendData", append_data);
    table.add(data, "insertData", insert_data);
    table.add(data, "deleteData", delete_data);
    table.add(data, "replaceData", replace_data);
    table.add(&["Dom\\Text"], "splitText", split_text);
    table.add(&["Dom\\Attr"], "isId", is_id);
    let element: &[&str] = &["Dom\\Element"];
    table.add(element, "insertAdjacentElement", insert_adjacent_element);
    table.add(element, "insertAdjacentText", insert_adjacent_text);
    table.add(element, "insertAdjacentHTML", insert_adjacent_markup);
    table.add(element, "getInScopeNamespaces", in_scope_namespaces);
    table.add(element, "getDescendantNamespaces", descendant_namespaces);
    table.add(&["Dom\\Element", "Dom\\Attr"], "rename", rename);
}

/// Where the character `count` starts, or the end.
fn byte_offset(text: &[u8], count: usize) -> usize {
    text.iter().enumerate().filter(|(_, b)| *b & 0xC0 != 0x80).nth(count).map_or(text.len(), |(i, _)| i)
}

/// The bytes of the range of characters that starts at `offset`. Both numbers
/// are taken as unsigned 32 bit ones.
fn range(interp: &Interp, text: &[u8], offset: i64, count: i64) -> Result<(usize, usize)> {
    let offset = offset as u32 as usize;
    if offset > crate::ext::dom::properties::length_in_characters(text) {
        return Err(exception(interp, DomError::IndexSize));
    }
    let start = byte_offset(text, offset);
    Ok((start, start + byte_offset(&text[start..], count as u32 as usize)))
}

fn substring_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = this_node(interp, args)?.content();
    let (offset, count) = (args.int(0), args.int(1));
    // Numbers beyond 32 bits are refused, not wrapped around.
    if offset > i64::from(i32::MAX) || count > i64::from(i32::MAX) {
        return Err(exception(interp, DomError::IndexSize));
    }
    let (start, end) = range(interp, &text, offset, count)?;
    Ok(Value::str(text[start..end].to_vec()))
}

/// Puts `data` in place of a range of characters.
fn splice(interp: &Interp, node: &Node, offset: i64, count: i64, data: &[u8]) -> Result<Value> {
    let text = node.content();
    let (start, end) = range(interp, &text, offset, count)?;
    node.set_text(&[&text[..start], data, &text[end..]].concat());
    Ok(Value::Null)
}

fn append_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    node.set_text(&[&node.content()[..], &args.str(0)].concat());
    Ok(Value::Null)
}

fn insert_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    splice(interp, &node, args.int(0), 0, &args.str(1))
}

fn delete_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    splice(interp, &node, args.int(0), args.int(1), b"")
}

fn replace_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    splice(interp, &node, args.int(0), args.int(1), &args.str(2))
}

fn split_text(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let offset = args.int(0);
    if offset < 0 {
        return Err(interp.value_error(format!(
            "{}(): Argument #1 ($offset) must be greater than or equal to 0",
            args.function.name
        )));
    }
    let text = node.content();
    if offset > crate::ext::dom::properties::length_in_characters(&text) as i64 {
        return Err(exception(interp, DomError::IndexSize));
    }
    let at = byte_offset(&text, offset as usize);
    node.set_text(&text[..at]);
    let rest = if node.kind() == NodeType::CData {
        node.document().new_cdata(&text[at..])
    } else {
        node.document().new_text(&text[at..])
    };
    if let Some(parent) = node.parent() {
        parent.insert(&rest, node.next_sibling().as_ref());
    }
    wrap(interp, &rest)
}

fn is_id(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(this_node(interp, args)?.is_id()))
}

/// The value of an `AdjacentPosition` case.
fn position(args: &Args) -> Vec<u8> {
    let case = args.object(0).and_then(|o| o.props.borrow().get_str("value"));
    match case {
        Some(Value::String(value)) => value.to_vec(),
        _ => Vec::new(),
    }
}

/// The parent and the next sibling of the place, if there is one.
fn adjacent(element: &Node, position: &[u8]) -> Option<(Node, Option<Node>)> {
    match position {
        b"beforebegin" => element.parent().map(|p| (p, Some(element.clone()))),
        b"afterbegin" => Some((element.clone(), element.first_child())),
        b"beforeend" => Some((element.clone(), None)),
        _ => element.parent().map(|p| (p, element.next_sibling())),
    }
}

fn insert_adjacent(interp: &Interp, element: &Node, position: &[u8], node: &Node) -> Result<bool> {
    let Some((parent, before)) = adjacent(element, position) else { return Ok(false) };
    super::mutation::pre_insert(interp, &parent, node, before.as_ref())?;
    Ok(true)
}

fn insert_adjacent_element(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let other = arg_node(interp, args, 1)?;
    let done = insert_adjacent(interp, &element, &position(args), &other)?;
    Ok(if done { wrap(interp, &other)? } else { Value::Null })
}

fn insert_adjacent_text(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let text = element.document().new_text(&args.str(1));
    insert_adjacent(interp, &element, &position(args), &text)?;
    Ok(Value::Null)
}

fn insert_adjacent_markup(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let position = position(args);
    let context = match &position[..] {
        b"beforebegin" | b"afterend" => {
            let parent = element.parent().filter(|p| !p.is_document());
            let Some(parent) = parent else {
                return Err(exception(interp, DomError::NoModificationAllowed));
            };
            parent
        }
        _ => element.clone(),
    };
    // A fragment and the root of HTML give the context of a `body`.
    let html_root = is_html_element(&context) && context.name() == b"html" && super::in_html_document(&context);
    let context = if context.kind() != NodeType::Element || html_root {
        let body = element.document().new_element(b"body");
        body.set_ns_kept(None, HTML_NAMESPACE);
        body
    } else {
        context
    };
    let nodes = super::serialize::parse_markup(interp, &context, &args.str(1))?;
    let Some((parent, before)) = adjacent(&element, &position) else { return Ok(Value::Null) };
    for node in nodes {
        parent.insert(&node, before.as_ref());
    }
    Ok(Value::Null)
}

/// The namespaces in scope on an element: prefix and URI, in the order they
/// are declared from the root down.
pub fn namespaces_in_scope(element: &Node) -> Vec<(Option<Vec<u8>>, Vec<u8>)> {
    let mut chain: Vec<Node> =
        std::iter::successors(Some(element.clone()), |n| n.parent().filter(|p| p.kind() == NodeType::Element))
            .collect();
    chain.reverse();
    let mut found: Vec<(Option<Vec<u8>>, Vec<u8>)> = vec![(Some(b"xml".to_vec()), XML_NAMESPACE.to_vec())];
    for node in chain {
        for attribute in node.attributes() {
            if namespace_of(&attribute) != XMLNS_NAMESPACE {
                continue;
            }
            let prefix = attribute.ns().and_then(|ns| ns.prefix).map(|_| attribute.name());
            found.retain(|(p, _)| *p != prefix);
            let value = attribute.content();
            if !value.is_empty() {
                found.push((prefix, value));
            }
        }
    }
    found
}

fn info(interp: &Interp, element: &Node, prefix: Option<Vec<u8>>, namespace: Vec<u8>) -> Result<Value> {
    let object = interp.new_internal_object(b"Dom\\NamespaceInfo")?;
    let element = wrap(interp, element)?;
    {
        let mut props = object.props.borrow_mut();
        props.set_str("prefix", crate::ext::dom::string_or_null(prefix));
        props.set_str("namespaceURI", Value::str(namespace));
        props.set_str("element", element);
    }
    Ok(Value::Object(object))
}

fn infos(interp: &Interp, element: &Node) -> Result<Vec<Value>> {
    namespaces_in_scope(element).into_iter().filter(|(_, ns)| ns != XML_NAMESPACE).map(|(prefix, ns)| info(interp, element, prefix, ns)).collect()
}

fn in_scope_namespaces(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    Ok(Value::array(Array::from_values(infos(interp, &element)?)))
}

fn descendants(interp: &Interp, element: &Node, out: &mut Vec<Value>) -> Result<()> {
    out.extend(infos(interp, element)?);
    for child in super::properties::element_children(element) {
        descendants(interp, &child, out)?;
    }
    Ok(())
}

fn descendant_namespaces(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let mut out = Vec::new();
    descendants(interp, &element, &mut out)?;
    Ok(Value::array(Array::from_values(out)))
}

fn rename(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let namespace = args.non_null(0).map_or_else(Vec::new, |_| args.str(0).to_vec());
    let name = args.str(1);
    let (prefix, local) = validate_and_extract(interp, &namespace, &name)?;
    if node.kind() == NodeType::Element {
        if (namespace == HTML_NAMESPACE) != is_html_element(&node) {
            let into = if namespace == HTML_NAMESPACE { "into" } else { "out of" };
            let message = format!(
                "It is not possible to move an element {into} the HTML namespace because the HTML namespace is tied to the HTMLElement class"
            );
            return Err(raise(interp, DomError::InvalidState, &message));
        }
        if is_html_element(&node) && node.name() == b"template" {
            let message = "It is not possible to rename the template element because it hosts a document fragment";
            return Err(raise(interp, DomError::InvalidState, message));
        }
    } else if let Some(element) = node.parent() {
        let taken = super::element::attribute_by_ns(&element, &namespace, local);
        if taken.is_some_and(|a| a != node) {
            let message = "An attribute with the given name in the given namespace already exists";
            return Err(raise(interp, DomError::InvalidState, message));
        }
    }
    node.set_name(local);
    if namespace.is_empty() {
        node.clear_ns();
    } else {
        node.set_ns_kept(prefix, &namespace);
    }
    Ok(Value::Null)
}
