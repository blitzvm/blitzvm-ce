//! Changing the tree: the methods of `DOMNode`, `DOMParentNode` and
//! `DOMChildNode` that insert and remove nodes.
//!
//! Follows `ext/dom/node.c` and `ext/dom/parentnode/tree.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{
    arg_node, fail, optional_node, settings, this_node, wrap, DomError, Methods, NodeObject,
};
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_libxml::{Node, NodeType};
use blitz_runtime::Value;

pub(super) fn methods(table: &mut Methods) {
    table.add(&["DOMNode"], "appendChild", append_child);
    table.add(&["DOMNode"], "insertBefore", insert_before);
    table.add(&["DOMNode"], "removeChild", remove_child);
    table.add(&["DOMNode"], "replaceChild", replace_child);
    let parents = ["DOMElement", "DOMDocument", "DOMDocumentFragment"];
    table.add(&parents, "append", append);
    table.add(&parents, "prepend", prepend);
    table.add(&parents, "replaceChildren", replace_children);
    let children = ["DOMElement", "DOMCharacterData"];
    table.add(&children, "remove", remove);
    table.add(&children, "before", before);
    table.add(&children, "after", after);
    table.add(&children, "replaceWith", replace_with);
}

/// A node made with `new` joins the document it is first put into.
pub fn join(node: &Node, document: &Node) -> bool {
    if node.same_document(document) {
        return true;
    }
    if !settings(node).hidden.get() {
        return false;
    }
    move_to(node, document)
}

/// Moves a node to another document; its object follows.
pub fn move_to(node: &Node, document: &Node) -> bool {
    node.move_to(&document.document())
}

/// Takes off the declarations whose namespace `above` already has: under the
/// same prefix, or under any prefix for a default namespace.
fn drop_redundant_declarations(element: &Node, above: &Node) {
    for declared in element.declarations() {
        if let Some(found) = above.lookup_prefix(&declared.href)
            && (declared.prefix.is_none() || declared.prefix == found.prefix)
        {
            element.remove_declaration(declared.prefix.as_deref());
        }
    }
}

/// `dom_reconcile_ns`, for an element that has just been put into the tree.
/// What used a declaration that is taken off gets one found by its URI.
pub fn tidy_namespaces(node: &Node) {
    if node.kind() != NodeType::Element {
        return;
    }
    if let Some(parent) = node.parent() {
        drop_redundant_declarations(node, &parent);
    }
    node.reconcile_ns();
}

/// `dom_reconcile_ns_list`, for the children a fragment gave to `parent`.
fn tidy_namespaces_of_list(parent: &Node, nodes: &[Node]) {
    let mut below = nodes.to_vec();
    while let Some(node) = below.pop() {
        if node.kind() == NodeType::Element {
            drop_redundant_declarations(&node, parent);
            below.extend(node.children());
        }
    }
    for node in nodes {
        node.reconcile_ns();
    }
}

/// Why `child` cannot go into `parent`. `old` is for the methods of
/// `DOMNode`, which differ from the newer ones of `DOMParentNode`.
fn refusal(parent: &Node, child: &Node, old: bool) -> Option<DomError> {
    use NodeType::*;
    let holds = matches!(parent.kind(), Element | Document | HtmlDocument | Fragment | Attribute);
    if !holds || child.is_document() || child.contains(parent) {
        return Some(DomError::HierarchyRequest);
    }
    if child.kind() == Attribute && (!old || parent.kind() != Element) {
        return Some(DomError::HierarchyRequest);
    }
    if parent.kind() == Attribute && !matches!(child.kind(), Text | EntityRef) {
        return Some(DomError::HierarchyRequest);
    }
    if !child.same_document(parent) && !settings(child).hidden.get() {
        return Some(DomError::WrongDocument);
    }
    None
}

/// Puts an attribute node on an element in place of the one of its name.
/// `setAttributeNode` looks at the local name alone for an attribute that is
/// in a namespace; the others look at the namespace too.
pub fn set_attribute_node(element: &Node, attribute: &Node, by_namespace: bool) -> Option<Node> {
    let href = attribute.ns().map(|n| n.href);
    let replaced = element.attributes().into_iter().find(|a| {
        a != attribute
            && a.name() == attribute.name()
            && (!by_namespace && href.is_some() || a.ns().map(|n| n.href) == href)
    });
    if let Some(replaced) = &replaced {
        replaced.unlink();
    }
    element.add_attribute(attribute);
    // `php_dom_reconcile_attribute_namespace_after_insertion`.
    if let Some(ns) = attribute.ns()
        && !attribute.use_ns(ns.prefix.as_deref(), &ns.href)
        && ns.prefix.is_some()
    {
        element.reconcile_ns();
    }
    replaced
}

/// Inserts a node that `refusal` let pass; a fragment gives its children.
/// Returns what was inserted.
fn insert(parent: &Node, child: &Node, before: Option<&Node>) -> Node {
    join(child, parent);
    if child.kind() == NodeType::Attribute {
        set_attribute_node(parent, child, true);
        return child.clone();
    }
    if child.kind() == NodeType::Fragment {
        let moved = child.children();
        for node in &moved {
            parent.insert(node, before);
        }
        tidy_namespaces_of_list(parent, &moved);
        return moved.into_iter().next().unwrap_or_else(|| child.clone());
    }
    parent.insert(child, before);
    tidy_namespaces(child);
    child.clone()
}

/// `dom_node_children_valid`: what cannot have children takes none, quietly.
fn takes_children(node: &Node) -> bool {
    use NodeType::*;
    !matches!(node.kind(), DocumentType | Dtd | Pi | Comment | Text | CData | Notation)
}

/// `dom_node_is_read_only`. A node made with `new` is in no document and
/// cannot be changed.
fn read_only(node: &Node) -> bool {
    use NodeType::*;
    matches!(node.kind(), EntityRef | Entity | DocumentType | Dtd | Notation | EntityDecl | NamespaceDecl)
        || settings(node).hidden.get() && !node.is_document()
}

fn add(interp: &Interp, args: &Args, parent: &Node, child: &Node, before: Option<&Node>) -> Result<Value> {
    if !takes_children(parent) {
        return Ok(Value::Bool(false));
    }
    if read_only(parent) || child.parent().is_some_and(|p| read_only(&p)) {
        return fail(interp, parent, args, DomError::NoModificationAllowed);
    }
    if let Some(error) = refusal(parent, child, true) {
        return fail(interp, parent, args, error);
    }
    if child.kind() == NodeType::Fragment && child.first_child().is_none() {
        interp.warning(format!("{}(): Document Fragment is empty", args.function.name))?;
        return Ok(Value::Bool(false));
    }
    if before.is_some_and(|b| b.parent().as_ref() != Some(parent)) {
        return fail(interp, parent, args, DomError::NotFound);
    }
    if before == Some(child) {
        return wrap(interp, child);
    }
    if child.kind() == NodeType::Dtd && parent.document().doctype().is_some_and(|doctype| doctype != *child) {
        const ONE: &str = "A document may only contain one document type";
        return super::fail_with(interp, parent, args, DomError::HierarchyRequest, ONE);
    }
    let inserted = insert(parent, child, before);
    wrap(interp, &inserted)
}

fn append_child(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parent = this_node(interp, args)?;
    let child = arg_node(interp, args, 0)?;
    add(interp, args, &parent, &child, None)
}

fn insert_before(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parent = this_node(interp, args)?;
    let child = arg_node(interp, args, 0)?;
    let before = optional_node(interp, args, 1)?;
    add(interp, args, &parent, &child, before.as_ref())
}

fn remove_child(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parent = this_node(interp, args)?;
    let child = arg_node(interp, args, 0)?;
    if !takes_children(&parent) {
        return Ok(Value::Bool(false));
    }
    if read_only(&parent) || child.parent().is_some_and(|p| read_only(&p)) {
        return fail(interp, &parent, args, DomError::NoModificationAllowed);
    }
    if child.parent().as_ref() != Some(&parent) || child.kind() == NodeType::Attribute {
        return fail(interp, &parent, args, DomError::NotFound);
    }
    child.unlink();
    wrap(interp, &child)
}

fn replace_child(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parent = this_node(interp, args)?;
    let new = arg_node(interp, args, 0)?;
    let old = arg_node(interp, args, 1)?;
    if !takes_children(&parent) {
        return Ok(Value::Bool(false));
    }
    if read_only(&parent) || new.parent().is_some_and(|p| read_only(&p)) {
        return fail(interp, &parent, args, DomError::NoModificationAllowed);
    }
    if let Some(error) = refusal(&parent, &new, true) {
        return fail(interp, &parent, args, error);
    }
    if (old.kind() == NodeType::Attribute) != (new.kind() == NodeType::Attribute) {
        return fail(interp, &parent, args, DomError::HierarchyRequest);
    }
    if old.parent().as_ref() != Some(&parent) || old.kind() == NodeType::Attribute {
        return fail(interp, &parent, args, DomError::NotFound);
    }
    if new != old {
        let mut before = old.next_sibling();
        if before.as_ref() == Some(&new) {
            before = new.next_sibling();
        }
        old.unlink();
        insert(&parent, &new, before.as_ref());
    }
    wrap(interp, &old)
}

/// The nodes and strings given to `append` and the like, as nodes. All are
/// checked before the tree changes.
fn nodes_given(interp: &Interp, args: &Args, parent: &Node) -> Result<Vec<Node>> {
    let mut nodes = Vec::new();
    for (index, value) in args.rest(0).into_iter().enumerate() {
        let node = match &value {
            Value::String(text) => parent.document().new_text(text),
            Value::Object(object) if object.internal::<NodeObject>().is_some() => super::node_of(interp, object)?,
            // A node that no constructor gave one.
            Value::Object(object) if interp.instance_of_name(interp.class_of(object).id, b"DOMNode") => {
                return Err(super::exception(interp, DomError::InvalidState));
            }
            _ => {
                let given = match &value {
                    Value::Object(object) => String::from_utf8_lossy(&object.class_name()).into_owned(),
                    Value::Bool(_) => "bool".into(),
                    other => other.type_name(),
                };
                return Err(interp.type_error(format!(
                    "{}(): Argument #{} must be of type DOMNode|string, {given} given",
                    args.function.name,
                    index + 1
                )));
            }
        };
        nodes.push(node);
    }
    // Several nodes are first gathered, which takes them from where they are
    // even when they are then refused.
    if nodes.len() > 1 {
        for node in &nodes {
            if node.same_document(parent) || settings(node).hidden.get() {
                node.unlink();
            }
        }
    }
    for node in &nodes {
        if let Some(error) = refusal(parent, node, false) {
            fail(interp, parent, args, error)?;
            return Ok(Vec::new());
        }
    }
    Ok(nodes)
}

fn append(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parent = this_node(interp, args)?;
    let nodes = nodes_given(interp, args, &parent)?;
    for node in nodes {
        insert(&parent, &node, None);
    }
    Ok(Value::Null)
}

fn prepend(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parent = this_node(interp, args)?;
    let nodes = nodes_given(interp, args, &parent)?;
    let first = parent.children().into_iter().find(|c| !nodes.contains(c));
    for node in nodes {
        insert(&parent, &node, first.as_ref());
    }
    Ok(Value::Null)
}

fn replace_children(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parent = this_node(interp, args)?;
    let nodes = nodes_given(interp, args, &parent)?;
    for child in parent.children() {
        child.unlink();
    }
    for node in nodes {
        insert(&parent, &node, None);
    }
    Ok(Value::Null)
}

fn remove(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    if node.parent().is_none() {
        return fail(interp, &node, args, DomError::NotFound).map(|_| Value::Null);
    }
    node.unlink();
    Ok(Value::Null)
}

/// `before`, `after` and `replaceWith`.
fn around(interp: &Interp, args: &mut Args, after: bool, replace: bool) -> Result<Value> {
    let node = this_node(interp, args)?;
    let Some(parent) = node.parent() else { return Ok(Value::Null) };
    // The nearest sibling that is not among what is given, found before the
    // given nodes are moved.
    let given: Vec<Node> = args
        .rest(0)
        .into_iter()
        .filter_map(|value| match value {
            Value::Object(object) => object.internal::<NodeObject>().map(|state| state.0.borrow().clone()),
            _ => None,
        })
        .collect();
    let step = |n: &Node| if after || replace { n.next_sibling() } else { n.previous_sibling() };
    let mut beside = step(&node);
    while beside.as_ref().is_some_and(|b| given.contains(b)) {
        beside = beside.and_then(|b| step(&b));
    }
    let nodes = nodes_given(interp, args, &parent)?;
    let mut before = match (after || replace, beside) {
        (true, beside) => beside,
        (false, Some(beside)) => beside.next_sibling(),
        (false, None) => parent.first_child(),
    };
    if replace && !nodes.contains(&node) {
        node.unlink();
    }
    for new in nodes {
        if before.as_ref() == Some(&new) {
            before = new.next_sibling();
        }
        insert(&parent, &new, before.as_ref());
    }
    Ok(Value::Null)
}

fn before(interp: &Interp, args: &mut Args) -> Result<Value> {
    around(interp, args, false, false)
}

fn after(interp: &Interp, args: &mut Args) -> Result<Value> {
    around(interp, args, true, false)
}

fn replace_with(interp: &Interp, args: &mut Args) -> Result<Value> {
    around(interp, args, true, true)
}
