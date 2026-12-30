//! `DOMElement`: its attributes, its construction and that of `DOMAttr`.
//!
//! Follows `ext/dom/element.c` and `php_dom.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::collections::{List, NsFilter};
use super::{
    arg_node, attach, fail, qualified_name, split_name, this_node, this_object, wrap, DomError, Methods,
    NsObject, XMLNS_NAMESPACE, XML_NAMESPACE,
};
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_libxml::{valid_name, valid_qname, Node, NodeType, Ns};
use blitz_runtime::{Array, Value};
use std::rc::Rc;

pub(super) fn methods(table: &mut Methods) {
    let element: &[&str] = &["DOMElement"];
    table.add(element, "__construct", construct);
    table.add(element, "getAttribute", get_attribute);
    table.add(element, "getAttributeNames", get_attribute_names);
    table.add(element, "getAttributeNS", get_attribute_ns);
    table.add(element, "getAttributeNode", get_attribute_node);
    table.add(element, "getAttributeNodeNS", get_attribute_node_ns);
    table.add(element, "getElementsByTagName", get_elements_by_tag_name);
    table.add(element, "getElementsByTagNameNS", get_elements_by_tag_name_ns);
    table.add(element, "hasAttribute", has_attribute);
    table.add(element, "hasAttributeNS", has_attribute_ns);
    table.add(element, "removeAttribute", remove_attribute);
    table.add(element, "removeAttributeNS", remove_attribute_ns);
    table.add(element, "removeAttributeNode", remove_attribute_node);
    table.add(element, "setAttribute", set_attribute);
    table.add(element, "setAttributeNS", set_attribute_ns);
    table.add(element, "setAttributeNode", set_attribute_node);
    table.add(element, "setAttributeNodeNS", set_attribute_node_ns);
    table.add(element, "setIdAttribute", set_id_attribute);
    table.add(element, "setIdAttributeNS", set_id_attribute_ns);
    table.add(element, "setIdAttributeNode", set_id_attribute_node);
    let modern: &[&str] = &["Dom\\Element"];
    table.add(modern, "setIdAttribute", set_id_attribute);
    table.add(modern, "setIdAttributeNS", set_id_attribute_ns);
    table.add(modern, "setIdAttributeNode", set_id_attribute_node);
    table.add(element, "toggleAttribute", toggle_attribute);
    table.add(element, "insertAdjacentElement", insert_adjacent_element);
    table.add(element, "insertAdjacentText", insert_adjacent_text);
}

/// The `xml` prefix is always declared.
fn xml_ns() -> Ns {
    Ns { prefix: Some(b"xml".to_vec()), href: XML_NAMESPACE.to_vec() }
}

/// Puts an element or attribute in the namespace `href`, declaring it on
/// `element` if no declaration in scope serves. False when the prefix is
/// taken by another namespace.
pub fn put_in_namespace(node: &Node, element: &Node, prefix: Option<&[u8]>, href: &[u8]) -> bool {
    if href == XML_NAMESPACE {
        return node.use_ns_of(element, Some(b"xml"), href) || element.lookup_ns(Some(b"xml")) == Some(xml_ns());
    }
    // An attribute without a prefix is in no namespace, so it needs one.
    let attribute = node.kind() == NodeType::Attribute;
    let wanted = prefix.filter(|p| !p.is_empty());
    if (wanted.is_some() || !attribute) && node.use_ns_of(element, wanted, href) {
        return true;
    }
    if attribute && wanted.is_none() {
        if let Some(found) = element.lookup_prefix(href)
            && found.prefix.is_some()
        {
            return node.use_ns_of(element, found.prefix.as_deref(), href);
        }
    }
    let declare = |prefix: Option<Vec<u8>>| {
        let ns = Ns { prefix, href: href.to_vec() };
        element.declare_ns(&ns).is_some() && node.use_ns_of(element, ns.prefix.as_deref(), href)
    };
    if wanted.is_some() || !attribute {
        if declare(wanted.map(<[u8]>::to_vec)) {
            return true;
        }
        if !attribute {
            return false;
        }
    }
    // Another prefix for an attribute whose own is taken or missing.
    if let Some(found) = element.lookup_prefix(href)
        && found.prefix.is_some()
    {
        return node.use_ns_of(element, found.prefix.as_deref(), href);
    }
    let mut name = b"default".to_vec();
    let mut number = 0;
    while element.lookup_ns(Some(&name)).is_some() {
        number += 1;
        name = format!("default{number}").into_bytes();
    }
    declare(Some(name))
}

/// `dom_get_ns_unchecked`: declares `href` on the element, under another
/// prefix (`default`, `default1`, ...) when `prefix` is taken there.
pub fn declare_or_default(element: &Node, prefix: Option<&[u8]>, href: &[u8]) -> Option<Ns> {
    let mut ns = Ns { prefix: prefix.map(<[u8]>::to_vec), href: href.to_vec() };
    if element.declare_ns(&ns).is_some() {
        return Some(ns);
    }
    let mut name = b"default".to_vec();
    let mut number = 1;
    while element.lookup_ns(Some(&name)).is_some() {
        name = format!("default{number}").into_bytes();
        number += 1;
    }
    ns.prefix = Some(name);
    element.declare_ns(&ns).map(|()| ns)
}

/// Checks a name given with a namespace, as `createElementNS` does.
pub fn check_qualified<'a>(uri: &[u8], name: &'a [u8]) -> std::result::Result<(Option<&'a [u8]>, &'a [u8]), DomError> {
    if !valid_qname(name) {
        // `dom_check_qname`: only a plain name without a namespace gets as far
        // as having its characters looked at.
        let plain = uri.is_empty() && !name.is_empty() && !name.contains(&b':') && !valid_name(name);
        return Err(if plain { DomError::InvalidCharacter } else { DomError::Namespace });
    }
    let (prefix, local) = split_name(name);
    let xml = prefix == Some(b"xml");
    let xmlns = prefix == Some(b"xmlns") || name == b"xmlns";
    if prefix.is_some() && uri.is_empty()
        || xml && uri != XML_NAMESPACE
        || xmlns != (uri == XMLNS_NAMESPACE)
    {
        return Err(DomError::Namespace);
    }
    Ok((prefix, local))
}

/// An attribute by the name it is written with.
pub fn find_attribute(element: &Node, name: &[u8]) -> Option<Node> {
    let (prefix, local) = split_name(name);
    let wanted = prefix.and_then(|p| if p == b"xml" { Some(xml_ns()) } else { element.lookup_ns(Some(p)) });
    let mut attributes = element.attributes();
    // A name written whole may also be that of an attribute in no namespace,
    // as the `Dom` classes make them.
    let found = attributes
        .iter()
        .position(|a| match &wanted {
            Some(ns) => a.name() == local && a.ns().is_some_and(|n| n.href == ns.href),
            None => a.name() == name && a.ns().is_none(),
        })
        .or_else(|| attributes.iter().position(|a| a.name() == name && a.ns().is_none()))?;
    Some(attributes.swap_remove(found))
}

/// What the DTD gives an attribute of this name that the element does not have.
fn default_value(element: &Node, name: &[u8]) -> Option<Vec<u8>> {
    let (prefix, local) = split_name(name);
    match prefix.and_then(|p| element.lookup_ns(Some(p))) {
        Some(ns) => element.attribute_or_default(local, Some(&ns.href)),
        None => element.attribute_or_default(name, None),
    }
}

fn find_attribute_ns(element: &Node, uri: &[u8], local: &[u8]) -> Option<Node> {
    element.attributes().into_iter().find(|a| {
        a.name() == local && a.ns().map(|n| n.href).unwrap_or_default() == uri
    })
}

/// The prefix a name such as `xmlns` or `xmlns:a` declares.
fn declared_prefix(name: &[u8]) -> Option<Option<&[u8]>> {
    if name == b"xmlns" {
        return Some(None);
    }
    name.strip_prefix(b"xmlns:").map(Some)
}

fn declaration(element: &Node, prefix: Option<&[u8]>) -> Option<Ns> {
    element.declarations().into_iter().find(|d| d.prefix.as_deref() == prefix)
}

fn namespace_object(interp: &Interp, element: &Node, ns: Ns) -> Result<Value> {
    let object = interp.new_internal_object(b"DOMNameSpaceNode")?;
    object.set_internal(Rc::new(NsObject { ns, parent: element.clone() }));
    Ok(Value::Object(object))
}

fn optional_uri(args: &Args) -> Vec<u8> {
    args.non_null(0).map_or_else(Vec::new, |_| args.str(0).to_vec())
}

fn get_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let name = args.str(0);
    if let Some(prefix) = declared_prefix(&name)
        && let Some(ns) = declaration(&element, prefix)
    {
        return Ok(Value::str(ns.href));
    }
    let value = find_attribute(&element, &name).map(|a| a.content()).or_else(|| default_value(&element, &name));
    Ok(Value::str(value.unwrap_or_default()))
}

fn get_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let (uri, local) = (optional_uri(args), args.str(1));
    if uri == XMLNS_NAMESPACE {
        let prefix = (&local[..] != b"xmlns").then_some(&local[..]);
        return Ok(Value::str(declaration(&element, prefix).map_or_else(Vec::new, |d| d.href)));
    }
    let value = find_attribute_ns(&element, &uri, &local)
        .map(|a| a.content())
        .or_else(|| element.attribute_or_default(&local, (!uri.is_empty()).then_some(&uri[..])));
    Ok(Value::str(value.unwrap_or_default()))
}

fn get_attribute_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let name = args.str(0);
    if let Some(prefix) = declared_prefix(&name)
        && let Some(ns) = declaration(&element, prefix)
    {
        return namespace_object(interp, &element, ns);
    }
    match find_attribute(&element, &name) {
        Some(attribute) => wrap(interp, &attribute),
        None => Ok(Value::Bool(false)),
    }
}

fn get_attribute_node_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let (uri, local) = (optional_uri(args), args.str(1));
    // An attribute comes before a declaration that answers to the name.
    let attribute = find_attribute_ns(&element, &uri, &local);
    if attribute.is_none()
        && uri == XMLNS_NAMESPACE
        && let Some(ns) = declaration(&element, (&local[..] != b"xmlns").then_some(&local[..]))
    {
        return namespace_object(interp, &element, ns);
    }
    super::wrap_option(interp, attribute)
}

fn has_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let name = args.str(0);
    let found = declared_prefix(&name).is_some_and(|p| declaration(&element, p).is_some())
        || find_attribute(&element, &name).is_some()
        || default_value(&element, &name).is_some();
    Ok(Value::Bool(found))
}

fn has_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let (uri, local) = (optional_uri(args), args.str(1));
    let found = if uri == XMLNS_NAMESPACE {
        declaration(&element, (&local[..] != b"xmlns").then_some(&local[..])).is_some()
    } else {
        find_attribute_ns(&element, &uri, &local).is_some()
            || element.attribute_or_default(&local, (!uri.is_empty()).then_some(&uri[..])).is_some()
    };
    Ok(Value::Bool(found))
}

fn get_attribute_names(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let mut names = Array::new();
    for ns in element.declarations() {
        let name = match ns.prefix {
            Some(prefix) => [b"xmlns:".as_slice(), &prefix].concat(),
            None => b"xmlns".to_vec(),
        };
        names.push(Value::str(name));
    }
    for attribute in element.attributes() {
        names.push(Value::str(qualified_name(&attribute)));
    }
    Ok(Value::array(names))
}

/// Sets an attribute by its written name; `None` for a namespace declaration.
fn set_by_name(element: &Node, name: &[u8], value: &[u8]) -> Option<Node> {
    if let Some(prefix) = declared_prefix(name) {
        if declaration(element, prefix).is_none() {
            element.declare_ns(&Ns { prefix: prefix.map(<[u8]>::to_vec), href: value.to_vec() });
        }
        return None;
    }
    if let Some(attribute) = find_attribute(element, name) {
        attribute.set_children_text(value);
        return Some(attribute);
    }
    let (prefix, local) = split_name(name);
    let ns = prefix.and_then(|p| if p == b"xml" { Some(xml_ns()) } else { element.lookup_ns(Some(p)) });
    let attribute = element.document().new_attribute(if ns.is_some() { local } else { name }, value);
    element.add_attribute(&attribute);
    if let Some(ns) = ns {
        put_in_namespace(&attribute, element, ns.prefix.as_deref(), &ns.href);
    }
    attribute.register_id(element);
    Some(attribute)
}

fn set_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let (name, value) = (args.str(0), args.str(1));
    if name.is_empty() {
        return Err(interp.value_error(format!("{}(): Argument #1 ($qualifiedName) must not be empty", args.function.name)));
    }
    if !valid_name(&name) {
        return fail(interp, &element, args, DomError::InvalidCharacter);
    }
    match set_by_name(&element, &name, &value) {
        Some(attribute) => wrap(interp, &attribute),
        None => Ok(Value::Bool(true)),
    }
}

fn set_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let (uri, name, value) = (optional_uri(args), args.str(1), args.str(2));
    if name.is_empty() {
        return Err(interp.value_error(format!("{}(): Argument #2 ($qualifiedName) must not be empty", args.function.name)));
    }
    let (prefix, local) = match check_qualified(&uri, &name) {
        Ok(parts) => parts,
        Err(error) => return fail(interp, &element, args, error),
    };
    if uri.is_empty() {
        match find_attribute_ns(&element, &uri, local) {
            Some(attribute) => attribute.set_children_text(&value),
            None => {
                element.add_attribute(&element.document().new_attribute(local, &value));
            }
        }
        return Ok(Value::Null);
    }
    if uri == XMLNS_NAMESPACE {
        let declared = (&name[..] != b"xmlns").then_some(local);
        let ns = Ns { prefix: declared.map(<[u8]>::to_vec), href: value.to_vec() };
        if !element.redeclare_ns(&ns) {
            element.declare_ns(&ns);
            element.reconcile_ns();
        }
        return Ok(Value::Null);
    }
    // A prefix that already stands for the namespace serves, whatever was
    // asked for; a default namespace does not, for an attribute.
    let ns = match element.lookup_prefix(&uri) {
        Some(found) if found.prefix.is_some() => Some(found),
        Some(_) => {
            let other = element.declarations().into_iter().find(|d| d.prefix.is_some() && d.href == uri);
            other.or_else(|| declare_or_default(&element, Some(b"default"), &uri))
        }
        None => {
            let made = declare_or_default(&element, prefix, &uri);
            element.reconcile_ns();
            made
        }
    };
    let Some(ns) = ns else { return fail(interp, &element, args, DomError::Namespace) };
    let attribute = match find_attribute_ns(&element, &uri, local) {
        Some(attribute) => {
            attribute.set_children_text(&value);
            attribute
        }
        None => {
            let attribute = element.document().new_attribute(local, &value);
            element.add_attribute(&attribute);
            attribute
        }
    };
    attribute.use_ns_of(&element, ns.prefix.as_deref(), &uri);
    attribute.register_id(&element);
    Ok(Value::Null)
}

fn remove_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let name = args.str(0);
    if let Some(prefix) = declared_prefix(&name)
        && element.remove_declaration_redeclaring(prefix)
    {
        return Ok(Value::Bool(true));
    }
    match find_attribute(&element, &name) {
        Some(attribute) => {
            super::drop_attribute(&attribute);
            Ok(Value::Bool(true))
        }
        None => Ok(Value::Bool(false)),
    }
}

fn remove_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let (uri, local) = (optional_uri(args), args.str(1));
    // A declaration of the prefix `$localName` goes if it is for the given
    // URI, and nothing happens if it is for another one.
    let prefix = (!local.is_empty()).then_some(&local[..]);
    if let Some(declared) = element.declarations().into_iter().find(|d| d.prefix.as_deref() == prefix) {
        if declared.href != *uri {
            return Ok(Value::Null);
        }
        element.eliminate_declaration(prefix);
    }
    if let Some(attribute) = find_attribute_ns(&element, &uri, &local) {
        super::drop_attribute(&attribute);
    }
    Ok(Value::Null)
}

fn remove_attribute_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let attribute = arg_node(interp, args, 0)?;
    if attribute.parent().as_ref() != Some(&element) {
        return fail(interp, &element, args, DomError::NotFound);
    }
    attribute.unlink();
    wrap(interp, &attribute)
}

fn set_attribute_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    attach_attribute_node(interp, args, false)
}

fn set_attribute_node_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    attach_attribute_node(interp, args, true)
}

fn attach_attribute_node(interp: &Interp, args: &mut Args, by_namespace: bool) -> Result<Value> {
    let element = this_node(interp, args)?;
    let attribute = arg_node(interp, args, 0)?;
    if !super::mutation::join(&attribute, &element) {
        return fail(interp, &element, args, DomError::WrongDocument);
    }
    if attribute.parent().is_some_and(|p| p == element) {
        return Ok(Value::Null);
    }
    super::wrap_option(interp, super::mutation::set_attribute_node(&element, &attribute, by_namespace))
}

fn set_id(interp: &Interp, args: &mut Args, element: &Node, attribute: Option<Node>, is_id: bool) -> Result<Value> {
    match attribute {
        Some(attribute) => {
            attribute.set_id(is_id);
            Ok(Value::Null)
        }
        None => fail(interp, element, args, DomError::NotFound),
    }
}

fn set_id_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let attribute = find_attribute(&element, &args.str(0));
    let is_id = args.bool(1);
    set_id(interp, args, &element, attribute, is_id)
}

fn set_id_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let attribute = find_attribute_ns(&element, &optional_uri(args), &args.str(1));
    let is_id = args.bool(2);
    set_id(interp, args, &element, attribute, is_id)
}

fn set_id_attribute_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let attribute = arg_node(interp, args, 0)?;
    let attribute = (attribute.parent().as_ref() == Some(&element)).then_some(attribute);
    let is_id = args.bool(1);
    set_id(interp, args, &element, attribute, is_id)
}

fn toggle_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let mut name = args.str(0).to_vec();
    if !valid_name(&name) {
        return fail(interp, &element, args, DomError::InvalidCharacter);
    }
    // An HTML element of an HTML document knows its attributes in lower case.
    if element.document().kind() == NodeType::HtmlDocument
        && element.ns().is_none_or(|ns| ns.href == b"http://www.w3.org/1999/xhtml")
    {
        name.make_ascii_lowercase();
    }
    let force = args.non_null(1).map(|_| args.bool(1));
    let attribute = find_attribute(&element, &name);
    let declared = declared_prefix(&name).filter(|p| declaration(&element, *p).is_some());
    // A default of the DTD cannot be taken away.
    if attribute.is_none() && declared.is_none() && default_value(&element, &name).is_some() {
        return Ok(Value::Bool(true));
    }
    if attribute.is_none() && declared.is_none() {
        if force != Some(false) {
            set_by_name(&element, &name, b"");
        }
        return Ok(Value::Bool(force != Some(false)));
    }
    if force != Some(true) {
        if let Some(attribute) = attribute {
            attribute.unlink();
        } else if let Some(prefix) = declared {
            element.remove_declaration_redeclaring(prefix);
        }
    }
    Ok(Value::Bool(force == Some(true)))
}

fn tag_list(interp: &Interp, root: Node, uri: NsFilter, local: Vec<u8>) -> Result<Value> {
    let list = List::tagged(interp, &root, uri, local)?;
    List::object(interp, list)
}

pub fn get_elements_by_tag_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let root = this_node(interp, args)?;
    let name = args.str(0).to_vec();
    refuse_nul(interp, args, &name, 1, "qualifiedName")?;
    tag_list(interp, root, NsFilter::Written, name)
}

pub fn get_elements_by_tag_name_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let root = this_node(interp, args)?;
    let uri = optional_uri(args);
    let local = args.str(1).to_vec();
    refuse_nul(interp, args, &local, 2, "localName")?;
    refuse_nul(interp, args, &uri, 1, "namespace")?;
    let filter = if uri == b"*" { NsFilter::Any } else { NsFilter::Uri(uri) };
    tag_list(interp, root, filter, local)
}

fn refuse_nul(interp: &Interp, args: &Args, text: &[u8], position: usize, name: &str) -> Result<()> {
    if !text.contains(&0) {
        return Ok(());
    }
    let function = &args.function.name;
    Err(interp.value_error(format!("{function}(): Argument #{position} (${name}) must not contain any null bytes")))
}

/// Where `insertAdjacent*` puts a node: the parent and the node before which.
fn adjacent(interp: &Interp, args: &mut Args, element: &Node) -> Result<Option<Option<(Node, Option<Node>)>>> {
    let place = args.str(0).to_ascii_lowercase();
    Ok(match &place[..] {
        b"beforebegin" => Some(element.parent().map(|p| (p, Some(element.clone())))),
        b"afterbegin" => Some(Some((element.clone(), element.first_child()))),
        b"beforeend" => Some(Some((element.clone(), None))),
        b"afterend" => Some(element.parent().map(|p| (p, element.next_sibling()))),
        _ => {
            fail(interp, element, args, DomError::Syntax)?;
            None
        }
    })
}

fn insert_adjacent_element(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let other = arg_node(interp, args, 1)?;
    let Some(place) = adjacent(interp, args, &element)? else { return Ok(Value::Bool(false)) };
    let Some((parent, before)) = place else { return Ok(Value::Null) };
    // `dom_insert_adjacent`: the node is adopted, then inserted if the place
    // can hold it.
    if other.contains(&parent) || parent.kind() == NodeType::Attribute {
        return fail(interp, &element, args, DomError::HierarchyRequest);
    }
    let before = match before {
        Some(before) if before == other => other.next_sibling(),
        before => before,
    };
    other.unlink();
    super::mutation::move_to(&other, &parent);
    if !parent.insert(&other, before.as_ref()) {
        return fail(interp, &element, args, DomError::HierarchyRequest);
    }
    super::mutation::tidy_namespaces(&other);
    wrap(interp, &other)
}

fn insert_adjacent_text(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let data = args.str(1);
    let Some(Some((parent, before))) = adjacent(interp, args, &element)? else { return Ok(Value::Null) };
    let text = parent.document().new_text(&data);
    if !parent.insert(&text, before.as_ref()) {
        fail(interp, &element, args, DomError::HierarchyRequest)?;
    }
    Ok(Value::Null)
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this_object(interp, args)?;
    let name = args.str(0).to_vec();
    let value = args.non_null(1).map(|_| args.str(1));
    let uri = args.non_null(2).map_or_else(Vec::new, |_| args.str(2).to_vec());
    let document = super::document::without_document();
    if !valid_name(&name) {
        return Err(super::exception(interp, DomError::InvalidCharacter));
    }
    let (prefix, local) = if uri.is_empty() {
        let (prefix, _) = split_name(&name);
        if prefix.is_some() {
            return Err(super::exception(interp, DomError::Namespace));
        }
        (None, &name[..])
    } else {
        check_qualified(&uri, &name).map_err(|e| super::exception(interp, e))?
    };
    let element = match value {
        Some(value) if !value.is_empty() => crate::ext::libxml::quietly(interp, "DOMElement::__construct", || {
            document.new_element_with(local, &value)
        })?,
        _ => document.new_element(local),
    };
    if !uri.is_empty() && !put_in_namespace(&element, &element, prefix, &uri) {
        return Err(super::exception(interp, DomError::Namespace));
    }
    attach(&object, &element);
    Ok(Value::Null)
}
