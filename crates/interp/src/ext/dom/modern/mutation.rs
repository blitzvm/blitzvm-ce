//! Changing the tree as the DOM standard orders it, after php-src
//! ext/dom/parentnode/tree.c (BSD-3-Clause): every insertion is checked
//! first, nothing is adopted or merged by itself, and copies keep their
//! namespaces.

use super::{is_modern, raise};
use crate::builtin::Args;
use crate::control::Result;
use crate::ext::dom::{
    arg_node, attach, exception, optional_node, settings, this_node, this_object, wrap, DomError, Methods, NodeObject,
    Settings,
};
use crate::interp::Interp;
use blitz_libxml::{Node, NodeType};
use blitz_runtime::Value;
use std::rc::Rc;

pub(super) fn methods(table: &mut Methods) {
    let node: &[&str] = &["Dom\\Node"];
    table.add(node, "appendChild", append_child);
    table.add(node, "insertBefore", insert_before);
    table.add(node, "removeChild", remove_child);
    table.add(node, "replaceChild", replace_child);
    table.add(node, "cloneNode", clone_node);
    table.add(node, "__clone", clone_object);
    table.add(node, "lookupNamespaceURI", lookup_namespace_uri);
    table.add(node, "lookupPrefix", lookup_prefix);
    table.add(node, "isDefaultNamespace", is_default_namespace);
    let parents: &[&str] = &["Dom\\Element", "Dom\\Document", "Dom\\DocumentFragment"];
    table.add(parents, "append", append);
    table.add(parents, "prepend", prepend);
    table.add(parents, "replaceChildren", replace_children);
    let children: &[&str] = &["Dom\\Element", "Dom\\CharacterData", "Dom\\DocumentType"];
    table.add(children, "remove", remove);
    table.add(children, "before", before);
    table.add(children, "after", after);
    table.add(children, "replaceWith", replace_with);
}

fn is_document(node: &Node) -> bool {
    matches!(node.kind(), NodeType::Document | NodeType::HtmlDocument)
}

fn is_doctype(node: &Node) -> bool {
    matches!(node.kind(), NodeType::Dtd | NodeType::DocumentType)
}

fn is_text(node: &Node) -> bool {
    matches!(node.kind(), NodeType::Text | NodeType::CData)
}

fn following(node: &Node) -> impl Iterator<Item = Node> {
    std::iter::successors(node.next_sibling(), Node::next_sibling)
}

fn preceding(node: &Node) -> impl Iterator<Item = Node> {
    std::iter::successors(node.previous_sibling(), Node::previous_sibling)
}

const ONE_ELEMENT: &str = "Cannot have more than one element child in a document";
const DOCTYPE_FIRST: &str = "Document types must be the first child in a document";
const TEXT_IN_DOCUMENT: &str = "Cannot insert text as a child of a document";

fn refuse(interp: &Interp, message: &str) -> Result<()> {
    Err(raise(interp, DomError::HierarchyRequest, message))
}

/// The checks of the standard before `node` goes into `parent` before `child`,
/// or (`replacing`) in the place of `child`.
fn ensure_validity(
    interp: &Interp,
    parent: &Node,
    node: &Node,
    child: Option<&Node>,
    replacing: bool,
) -> Result<()> {
    use NodeType::*;
    if !matches!(parent.kind(), Element | Document | HtmlDocument | Fragment) {
        return Err(exception(interp, DomError::HierarchyRequest));
    }
    // `replaceChild` alone takes a node that has no document yet, as a
    // doctype of the implementation (`dom_node_replace_child`).
    if !node.same_document(parent) && !(replacing && settings(node).hidden.get()) {
        return Err(exception(interp, DomError::WrongDocument));
    }
    if child.is_some_and(|c| c.parent().as_ref() != Some(parent) || c.kind() == Attribute) {
        return Err(exception(interp, DomError::NotFound));
    }
    let insertable = matches!(node.kind(), Fragment | Dtd | DocumentType | Element | Text | CData | Comment | Pi);
    if !insertable || node.contains(parent) {
        return Err(exception(interp, DomError::HierarchyRequest));
    }
    let document = is_document(parent);
    if document && is_text(node) {
        return refuse(interp, TEXT_IN_DOCUMENT);
    }
    if !document && is_doctype(node) {
        return refuse(interp, "Cannot insert a document type into anything other than a document");
    }
    if !document {
        return Ok(());
    }
    // The child that does not count, as it is being replaced.
    let gone = child.filter(|_| replacing);
    let other_element = parent.children().into_iter().any(|c| c.kind() == Element && Some(&c) != gone);
    let doctype_after =
        child.is_some_and(|c| (!replacing && is_doctype(c)) || following(c).any(|n| is_doctype(&n)));
    let one_element = |element: bool| {
        if element && other_element {
            refuse(interp, ONE_ELEMENT)
        } else if element && doctype_after {
            refuse(interp, DOCTYPE_FIRST)
        } else {
            Ok(())
        }
    };
    match node.kind() {
        Fragment => {
            let children = node.children();
            let elements = children.iter().filter(|c| c.kind() == Element).count();
            if elements > 1 {
                return refuse(interp, ONE_ELEMENT);
            }
            if children.iter().any(is_text) {
                return refuse(interp, TEXT_IN_DOCUMENT);
            }
            one_element(elements == 1)?;
        }
        Element => one_element(true)?,
        // `dom_replace_node_validity`: only the doctype itself makes way.
        Dtd | DocumentType if replacing => {
            if !child.is_some_and(|c| is_doctype(c) && !preceding(c).any(|n| n.kind() == Element)) {
                return refuse(interp, DOCTYPE_FIRST);
            }
        }
        Dtd | DocumentType => {
            if parent.children().into_iter().any(|c| is_doctype(&c)) {
                return refuse(interp, "Cannot have more than one document type");
            }
            let element_before = match child {
                Some(child) => preceding(child).any(|n| n.kind() == Element),
                None => other_element,
            };
            if element_before {
                return refuse(interp, DOCTYPE_FIRST);
            }
        }
        _ => {}
    }
    Ok(())
}

/// Inserts a node that passed the checks; a fragment gives its children.
pub fn insert(parent: &Node, node: &Node, before: Option<&Node>) {
    if node.kind() == NodeType::Fragment {
        for child in node.children() {
            parent.insert(&child, before);
        }
    } else {
        parent.insert(node, before);
    }
}

pub fn pre_insert(interp: &Interp, parent: &Node, node: &Node, child: Option<&Node>) -> Result<()> {
    ensure_validity(interp, parent, node, child, false)?;
    let before = if child == Some(node) { node.next_sibling() } else { child.cloned() };
    insert(parent, node, before.as_ref());
    Ok(())
}

fn append_child(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parent = this_node(interp, args)?;
    let node = arg_node(interp, args, 0)?;
    pre_insert(interp, &parent, &node, None)?;
    wrap(interp, &node)
}

fn insert_before(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parent = this_node(interp, args)?;
    let node = arg_node(interp, args, 0)?;
    let child = optional_node(interp, args, 1)?;
    pre_insert(interp, &parent, &node, child.as_ref())?;
    wrap(interp, &node)
}

fn remove_child(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parent = this_node(interp, args)?;
    let child = arg_node(interp, args, 0)?;
    if child.parent().as_ref() != Some(&parent) || child.kind() == NodeType::Attribute {
        return Err(exception(interp, DomError::NotFound));
    }
    child.unlink();
    wrap(interp, &child)
}

/// Puts `node` where `child` is.
fn replace(interp: &Interp, parent: &Node, node: &Node, child: &Node) -> Result<()> {
    ensure_validity(interp, parent, node, Some(child), true)?;
    if node != child {
        let mut before = child.next_sibling();
        if before.as_ref() == Some(node) {
            before = node.next_sibling();
        }
        child.unlink();
        crate::ext::dom::mutation::join(node, &parent.document());
        insert(parent, node, before.as_ref());
    }
    Ok(())
}

fn replace_child(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parent = this_node(interp, args)?;
    let node = arg_node(interp, args, 0)?;
    let child = arg_node(interp, args, 1)?;
    replace(interp, &parent, &node, &child)?;
    wrap(interp, &child)
}

/// The nodes and strings given to `append` and the like, as nodes of the
/// document of `context`.
fn nodes_given(interp: &Interp, args: &Args, context: &Node) -> Result<Vec<Node>> {
    let mut nodes = Vec::new();
    for (index, value) in args.rest(0).into_iter().enumerate() {
        nodes.push(match &value {
            Value::String(text) => context.document().new_text(text),
            Value::Object(object) if object.internal::<NodeObject>().is_some_and(|s| is_modern(&s.0.borrow())) => {
                crate::ext::dom::node_of(interp, object)?
            }
            _ => {
                let given = match &value {
                    Value::Object(object) => String::from_utf8_lossy(&object.class_name()).into_owned(),
                    other => other.type_name(),
                };
                return Err(interp.type_error(format!(
                    "{}(): Argument #{} must be of type Dom\\Node|string, {given} given",
                    args.function.name,
                    index + 1
                )));
            }
        });
    }
    Ok(nodes)
}

/// Several nodes become one fragment, each checked as it goes in.
fn one_node(interp: &Interp, context: &Node, nodes: Vec<Node>) -> Result<Node> {
    if let [node] = &nodes[..] {
        return Ok(node.clone());
    }
    let fragment = context.document().new_fragment();
    for node in nodes {
        ensure_validity(interp, &fragment, &node, None, false)?;
        insert(&fragment, &node, None);
    }
    Ok(fragment)
}

fn append(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parent = this_node(interp, args)?;
    let nodes = nodes_given(interp, args, &parent)?;
    let node = one_node(interp, &parent, nodes)?;
    pre_insert(interp, &parent, &node, None)?;
    Ok(Value::Null)
}

fn prepend(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parent = this_node(interp, args)?;
    let nodes = nodes_given(interp, args, &parent)?;
    let node = one_node(interp, &parent, nodes)?;
    let first = parent.first_child();
    pre_insert(interp, &parent, &node, first.as_ref())?;
    Ok(Value::Null)
}

fn replace_children(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parent = this_node(interp, args)?;
    let nodes = nodes_given(interp, args, &parent)?;
    let node = one_node(interp, &parent, nodes)?;
    if !node.same_document(&parent) {
        return Err(exception(interp, DomError::WrongDocument));
    }
    // The check is against the parent without the children that leave.
    if is_document(&parent) {
        let trial = Node::new_document(b"1.0");
        let copied = copy(&node, &trial, true);
        ensure_validity(interp, &trial, &copied, None, false)?;
    } else {
        ensure_validity(interp, &parent, &node, None, false)?;
    }
    for child in parent.children() {
        child.unlink();
    }
    insert(&parent, &node, None);
    Ok(Value::Null)
}

fn remove(interp: &Interp, args: &mut Args) -> Result<Value> {
    this_node(interp, args)?.unlink();
    Ok(Value::Null)
}

fn before(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let Some(parent) = node.parent() else { return Ok(Value::Null) };
    let nodes = nodes_given(interp, args, &node)?;
    // The nearest sibling before that is not itself being inserted.
    let viable = preceding(&node).find(|n| !nodes.contains(n));
    let new = one_node(interp, &node, nodes)?;
    let child = match viable {
        Some(previous) => previous.next_sibling(),
        None => parent.first_child(),
    };
    pre_insert(interp, &parent, &new, child.as_ref())?;
    Ok(Value::Null)
}

fn after(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let Some(parent) = node.parent() else { return Ok(Value::Null) };
    let nodes = nodes_given(interp, args, &node)?;
    let viable = following(&node).find(|n| !nodes.contains(n));
    let new = one_node(interp, &node, nodes)?;
    pre_insert(interp, &parent, &new, viable.as_ref())?;
    Ok(Value::Null)
}

fn replace_with(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let Some(parent) = node.parent() else { return Ok(Value::Null) };
    let nodes = nodes_given(interp, args, &node)?;
    let viable = following(&node).find(|n| !nodes.contains(n));
    let new = one_node(interp, &node, nodes)?;
    if node.parent().as_ref() == Some(&parent) {
        replace(interp, &parent, &new, &node)?;
    } else {
        pre_insert(interp, &parent, &new, viable.as_ref())?;
    }
    Ok(Value::Null)
}

/// Gives `copy` the namespace of `node`.
fn same_namespace(node: &Node, copy: &Node) {
    if let Some(ns) = node.ns() {
        copy.set_ns_kept(ns.prefix.as_deref(), &ns.href);
    }
}

fn copy_attribute(attribute: &Node, document: &Node) -> Node {
    let children = attribute.children();
    let references = children.iter().any(|c| c.kind() == NodeType::EntityRef);
    let value = if references { Vec::new() } else { attribute.content() };
    let copied = document.new_attribute(&attribute.name(), &value);
    // A value with entity references keeps them.
    if references {
        for child in &children {
            copied.insert(&copy(child, document, true), None);
        }
    }
    same_namespace(attribute, &copied);
    copied
}

/// A copy of a node, in no tree, for the document of `document`.
pub fn copy(node: &Node, document: &Node, deep: bool) -> Node {
    use NodeType::*;
    let target = document.document();
    let made = match node.kind() {
        Element => {
            let element = target.new_element(&node.name());
            same_namespace(node, &element);
            // The declarations of a `DOMDocument` node become attributes.
            for declared in node.declarations() {
                let name = declared.prefix.clone().unwrap_or_else(|| b"xmlns".to_vec());
                let attribute = target.new_attribute(&name, &declared.href);
                let prefix = declared.prefix.as_ref().map(|_| &b"xmlns"[..]);
                attribute.set_ns_kept(prefix, crate::ext::dom::XMLNS_NAMESPACE);
                element.add_attribute(&attribute);
            }
            for attribute in node.attributes() {
                let copied = copy_attribute(&attribute, &target);
                element.add_attribute(&copied);
                if attribute.is_id() {
                    copied.set_id(true);
                }
            }
            element
        }
        Attribute => return copy_attribute(node, &target),
        Text => return target.new_text(&node.content()),
        CData => return target.new_cdata(&node.content()),
        Comment => return target.new_comment(&node.content()),
        Pi => return target.new_pi(&node.name(), &node.content()),
        Fragment => target.new_fragment(),
        _ => return node.copy_to(&target, deep).unwrap_or_else(|| target.new_fragment()),
    };
    if deep {
        for child in node.children() {
            let copied = copy(&child, &target, true);
            made.insert(&copied, None);
        }
        if let Some(contents) = node.template_contents() {
            let inside = made.ensure_template_contents();
            for child in contents.children() {
                inside.insert(&copy(&child, &target, true), None);
            }
        }
    }
    made
}

/// A copy of a whole document.
pub fn copy_document(document: &Node, deep: bool) -> Node {
    let made = if document.kind() == NodeType::HtmlDocument {
        Node::new_html_document()
    } else {
        Node::new_document(&document.version().unwrap_or_else(|| b"1.0".to_vec()))
    };
    made.set_encoding(document.encoding().as_deref());
    made.set_url(document.url().as_deref());
    made.copy_standalone(document);
    let copied = Settings::clone(&settings(document));
    *copied.implementation.borrow_mut() = None;
    made.set_document_data(Rc::new(copied));
    if deep {
        for child in document.children() {
            if is_doctype(&child) {
                if let Some(doctype) = child.copy_to(&made, true) {
                    made.insert(&doctype, None);
                }
                continue;
            }
            let child = copy(&child, &made, true);
            made.insert(&child, None);
        }
    }
    made
}

fn clone_of(node: &Node, deep: bool) -> Node {
    if is_document(node) {
        copy_document(node, deep)
    } else {
        copy(node, node, deep)
    }
}

fn clone_object(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this_object(interp, args)?;
    let node = crate::ext::dom::node_of(interp, &object)?;
    check_cloneable(interp, &node)?;
    attach(&object, &clone_of(&node, true));
    Ok(Value::Null)
}

fn clone_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    check_cloneable(interp, &node)?;
    let copied = clone_of(&node, args.bool(0));
    wrap(interp, &copied)
}

/// The declarations of a DTD cannot be copied.
fn check_cloneable(interp: &Interp, node: &Node) -> Result<()> {
    match node.kind() {
        NodeType::ElementDecl | NodeType::AttributeDecl | NodeType::EntityDecl => {
            Err(exception(interp, DomError::InvalidState))
        }
        _ => Ok(()),
    }
}

/// The element lookups start at.
fn lookup_start(node: &Node) -> Option<Node> {
    match node.kind() {
        NodeType::Element => Some(node.clone()),
        NodeType::Document | NodeType::HtmlDocument => super::properties::document_element(node),
        NodeType::Dtd | NodeType::DocumentType | NodeType::Fragment => None,
        _ => node.parent().filter(|p| p.kind() == NodeType::Element),
    }
}

fn parent_element(element: &Node) -> Option<Node> {
    element.parent().filter(|p| p.kind() == NodeType::Element)
}

/// "Locate a namespace" of the standard.
pub fn locate_namespace(node: &Node, prefix: Option<&[u8]>) -> Option<Vec<u8>> {
    match prefix {
        Some(b"xml") => return Some(crate::ext::dom::XML_NAMESPACE.to_vec()),
        Some(b"xmlns") => return Some(crate::ext::dom::XMLNS_NAMESPACE.to_vec()),
        _ => {}
    }
    let mut element = lookup_start(node);
    while let Some(current) = element {
        if let Some(ns) = current.ns()
            && ns.prefix.as_deref() == prefix
            && !ns.href.is_empty()
        {
            return Some(ns.href);
        }
        for attribute in current.attributes() {
            if !super::element::is_namespace_declaration(&attribute) {
                continue;
            }
            let declares = match attribute.ns().and_then(|ns| ns.prefix) {
                Some(_) => prefix == Some(&attribute.name()[..]),
                None => prefix.is_none() && attribute.name() == b"xmlns",
            };
            if declares {
                return Some(attribute.content()).filter(|v| !v.is_empty());
            }
        }
        element = parent_element(&current);
    }
    None
}

fn nonempty(args: &Args, index: usize) -> Option<Vec<u8>> {
    args.non_null(index).map(|_| args.str(index).to_vec()).filter(|s| !s.is_empty())
}

fn lookup_namespace_uri(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let prefix = nonempty(args, 0);
    Ok(crate::ext::dom::string_or_null(locate_namespace(&node, prefix.as_deref())))
}

fn is_default_namespace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    Ok(Value::Bool(locate_namespace(&node, None) == nonempty(args, 0)))
}

fn lookup_prefix(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let Some(namespace) = nonempty(args, 0) else { return Ok(Value::Null) };
    let mut element = lookup_start(&node);
    while let Some(current) = element {
        if let Some(ns) = current.ns()
            && ns.href == namespace
            && ns.prefix.is_some()
        {
            return Ok(crate::ext::dom::string_or_null(ns.prefix));
        }
        for attribute in current.attributes() {
            if super::element::is_namespace_declaration(&attribute)
                && attribute.ns().and_then(|ns| ns.prefix).is_some()
                && attribute.content() == namespace
            {
                return Ok(Value::str(attribute.name()));
            }
        }
        element = parent_element(&current);
    }
    Ok(Value::Null)
}
