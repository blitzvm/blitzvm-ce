//! Walking and building XML documents as the protocol code wants to.
//!
//! A close port of php-src ext/soap/php_xml.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::ns;
use blitz_libxml::{options, parse_xml, Input, Node, NodeType, Ns, Resource};

/// The deepest nesting a document may have.
const MAX_DEPTH: usize = 2048;

fn is_blank(text: &[u8]) -> bool {
    text.iter().all(|b| matches!(b, b' ' | 9 | 10 | 13))
}

/// Parses a document that came over the wire. It is not read from anywhere
/// else, comments are dropped and the texts around them joined.
pub fn parse(data: &[u8], url: Option<&[u8]>) -> Option<Node> {
    let mut refuse = |_: blitz_libxml::Request<'_>| Resource::Refuse;
    let document = blitz_libxml::capture(|| {
        let settings = options::HUGE | options::NOBLANKS | options::NOERROR | options::NOWARNING;
        parse_xml(Input::Text { data, url }, None, settings, &mut refuse)
    })
    .0?;
    drop_comments(&document)?;
    Some(document)
}

/// Takes out the comments, and fails on a document nested too deeply.
fn drop_comments(document: &Node) -> Option<()> {
    let mut pending = vec![(document.clone(), 0)];
    while let Some((node, depth)) = pending.pop() {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut previous: Option<Node> = None;
        for child in node.children() {
            match child.kind() {
                NodeType::Comment => child.unlink(),
                NodeType::Text => match &previous {
                    Some(text) if text.kind() == NodeType::Text => {
                        text.set_text(&[text.content(), child.content()].concat());
                        child.unlink();
                    }
                    _ => previous = Some(child),
                },
                NodeType::Element => {
                    pending.push((child.clone(), depth + 1));
                    previous = Some(child);
                }
                _ => previous = Some(child),
            }
        }
    }
    Some(())
}

/// Parses a WSDL or schema document: only elements and character data stay.
pub fn parse_description(data: &[u8], url: &[u8]) -> Option<Node> {
    let document = parse(data, Some(url))?;
    let mut pending = vec![document.clone()];
    while let Some(node) = pending.pop() {
        for child in node.children() {
            match child.kind() {
                NodeType::Text if is_blank(&child.content()) => child.unlink(),
                // Attribute values can share content with the DTD.
                NodeType::Dtd | NodeType::DocumentType => {}
                NodeType::Element => pending.push(child),
                NodeType::CData => {}
                _ => child.unlink(),
            }
        }
    }
    Some(document)
}

/// The namespace of an element, or the default one in scope there.
pub fn namespace_of(node: &Node) -> Option<Ns> {
    node.ns().or_else(|| node.lookup_ns(None))
}

/// Whether this is the element `name`, in the namespace `href` if one is given.
pub fn is_element(node: &Node, name: &str, href: Option<&[u8]>) -> bool {
    node.kind() == NodeType::Element
        && node.name() == name.as_bytes()
        && href.is_none_or(|href| namespace_of(node).is_some_and(|ns| ns.href == href))
}

/// Whether this is an element of XML Schema of this name.
pub fn is_schema_element(node: &Node, name: &str) -> bool {
    node.kind() == NodeType::Element
        && node.name() == name.as_bytes()
        && namespace_of(node).is_some_and(|ns| [ns::XSD, ns::XSD_DRAFT_2000, ns::XSD_1999].contains(&ns.href.as_slice()))
}

/// The first element among `nodes` of this name and namespace.
pub fn find<'a>(nodes: impl IntoIterator<Item = &'a Node>, name: &str, href: Option<&[u8]>) -> Option<Node> {
    nodes.into_iter().find(|node| is_element(node, name, href)).cloned()
}

pub fn child(node: &Node, name: &str, href: Option<&[u8]>) -> Option<Node> {
    find(&node.children(), name, href)
}

/// The element children of a node, with whatever else is between them.
pub fn elements(node: &Node) -> Vec<Node> {
    node.children().into_iter().filter(|child| child.kind() == NodeType::Element).collect()
}

/// The attribute of this name in the namespace `href`, or in none.
pub fn attribute_node(node: &Node, name: &str, href: Option<&[u8]>) -> Option<Node> {
    node.attributes().into_iter().find(|attribute| {
        attribute.name() == name.as_bytes() && attribute.ns().as_ref().map(|ns| ns.href.as_slice()) == href
    })
}

/// The value of an attribute that is in no namespace.
pub fn attribute(node: &Node, name: &str) -> Option<Vec<u8>> {
    attribute_node(node, name, None).map(|a| a.content())
}

pub fn attribute_in(node: &Node, name: &str, href: &[u8]) -> Option<Vec<u8>> {
    attribute_node(node, name, Some(href)).map(|a| a.content())
}

/// Sets an attribute that is in no namespace.
pub fn set_attribute(node: &Node, name: &str, value: &[u8]) {
    match attribute_node(node, name, None) {
        Some(attribute) => attribute.set_children_text(value),
        None => {
            node.add_attribute(&node.document().new_attribute(name.as_bytes(), value));
        }
    }
}

/// Sets an attribute in a namespace declared by `ns`, which is in scope.
pub fn set_attribute_ns(node: &Node, ns: &Ns, name: &str, value: &[u8]) {
    let attribute = match attribute_node(node, name, Some(&ns.href)) {
        Some(attribute) => {
            attribute.set_children_text(value);
            return;
        }
        None => node.document().new_attribute(name.as_bytes(), value),
    };
    node.add_attribute(&attribute);
    if !attribute.use_ns(ns.prefix.as_deref(), &ns.href) {
        attribute.set_ns_kept(ns.prefix.as_deref(), &ns.href);
    }
}

/// Splits `prefix:local` at its last colon.
pub fn split_qname(name: &[u8]) -> (Option<&[u8]>, &[u8]) {
    match name.iter().rposition(|&b| b == b':') {
        Some(colon) if colon > 0 => (Some(&name[..colon]), &name[colon + 1..]),
        _ => (None, name),
    }
}

/// Appends a new element to `parent`.
pub fn append_element(parent: &Node, name: &[u8]) -> Node {
    let element = parent.document().new_element(name);
    parent.insert(&element, None);
    element
}

/// Appends a text node, even an empty one.
pub fn append_text(parent: &Node, text: &[u8]) {
    parent.insert(&parent.document().new_text(text), None);
}
