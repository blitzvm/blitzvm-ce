//! The `Dom` namespace (PHP 8.4): the DOM of the web standard on the same
//! libxml2 tree as the `DOM` classes, after php-src ext/dom (BSD-3-Clause).
//! A document of this kind is marked in its settings; its nodes get the
//! `Dom` classes, `xmlns` declarations are attributes, and errors are always
//! thrown.

mod chardata;
mod document;
mod element;
mod html;
mod mutation;
mod properties;
mod selectors;
pub use document::import_simplexml;
pub(crate) use document::xml_bytes;
mod serialize;

pub use chardata::namespaces_in_scope;
pub use element::{attribute_by_name, find_named, has_class, tokens_read, token_at, Tokens};
pub use properties::read;

use super::{settings, DomError, Methods};

use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_libxml::{Node, NodeType};

pub const PRELUDE: &str = include_str!("modern.php");

pub const HTML_NAMESPACE: &[u8] = b"http://www.w3.org/1999/xhtml";

pub fn class_name(node: &Node) -> &'static str {
    match node.kind() {
        NodeType::Element if is_html_element(node) => "Dom\\HTMLElement",
        NodeType::Element => "Dom\\Element",
        NodeType::Attribute => "Dom\\Attr",
        NodeType::Text => "Dom\\Text",
        NodeType::CData => "Dom\\CDATASection",
        NodeType::EntityRef => "Dom\\EntityReference",
        NodeType::Entity | NodeType::EntityDecl => "Dom\\Entity",
        NodeType::Pi => "Dom\\ProcessingInstruction",
        NodeType::Comment => "Dom\\Comment",
        NodeType::Document => "Dom\\XMLDocument",
        NodeType::HtmlDocument => "Dom\\HTMLDocument",
        NodeType::DocumentType | NodeType::Dtd => "Dom\\DocumentType",
        NodeType::Fragment => "Dom\\DocumentFragment",
        NodeType::Notation => "Dom\\Notation",
        _ => "Dom\\Node",
    }
}

pub fn is_modern(node: &Node) -> bool {
    settings(node).modern.get()
}

pub fn namespace_of(node: &Node) -> Vec<u8> {
    node.ns().map(|ns| ns.href).unwrap_or_default()
}

pub fn is_html_element(node: &Node) -> bool {
    node.kind() == NodeType::Element && namespace_of(node) == HTML_NAMESPACE
}

pub fn in_html_document(node: &Node) -> bool {
    node.document().kind() == NodeType::HtmlDocument
}

/// Names of an HTML element in an HTML document are without regard to case.
pub fn folds_case(element: &Node) -> bool {
    is_html_element(element) && in_html_document(element)
}

pub fn raise(interp: &Interp, error: DomError, message: &str) -> Unwind {
    crate::ext::libxml::exception_with_code(interp, "DOMException", message, error as i64)
}

/// The names and namespaces of the DOM standard's "validate and extract".
pub fn validate_and_extract<'a>(
    interp: &Interp,
    namespace: &[u8],
    name: &'a [u8],
) -> Result<(Option<&'a [u8]>, &'a [u8])> {
    // A name that is no qualified name is a matter of its characters here.
    if !blitz_libxml::valid_qname(name) {
        return Err(super::exception(interp, DomError::InvalidCharacter));
    }
    super::element::check_qualified(namespace, name).map_err(|error| super::exception(interp, error))
}

pub(super) fn methods(table: &mut Methods) {
    chardata::methods(table);
    document::methods(table);
    element::methods(table);
    mutation::methods(table);
    properties::methods(table);
    selectors::methods(table);
}

/// As `dom_check_register_attribute_id`: in an HTML document, a new `id`
/// attribute is an ID.
fn register_id(element: &Node, attribute: &Node) {
    let is_html = element.document().kind() == NodeType::HtmlDocument;
    if is_html && attribute.ns().is_none() && attribute.name() == b"id" {
        attribute.set_id(true);
    }
}
