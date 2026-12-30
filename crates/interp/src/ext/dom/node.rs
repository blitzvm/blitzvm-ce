//! The methods of `DOMNode` that do not change the tree, and `__clone`.
//!
//! Follows `ext/dom/node.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::{
    arg_node, attach, optional_node, settings, this_node, this_object, wrap, DomError, Methods, Settings,
};
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_libxml::{Node, NodeType};
use blitz_runtime::Value;
use std::rc::Rc;

pub(super) fn methods(table: &mut Methods) {
    let node: &[&str] = &["DOMNode"];
    table.add(node, "__clone", clone_object);
    table.add(node, "cloneNode", clone_node);
    table.add(node, "hasChildNodes", has_child_nodes);
    table.add(node, "hasAttributes", has_attributes);
    table.add(node, "normalize", normalize);
    table.add(node, "isSameNode", is_same_node);
    table.add(node, "isEqualNode", is_equal_node);
    table.add(node, "isSupported", is_supported);
    table.add(&["DOMImplementation"], "hasFeature", is_supported);
    let modern: &[&str] = &["Dom\\Node"];
    table.add(modern, "hasChildNodes", has_child_nodes);
    table.add(modern, "normalize", normalize);
    table.add(modern, "isSameNode", is_same_node);
    table.add(modern, "isEqualNode", is_equal_node);
    table.add(modern, "contains", contains);
    table.add(modern, "getRootNode", get_root_node);
    table.add(modern, "compareDocumentPosition", compare_document_position);
    table.add(modern, "getLineNo", get_line_no);
    table.add(modern, "getNodePath", get_node_path);
    table.add(modern, "C14N", c14n);
    table.add(modern, "C14NFile", c14n_file);
    table.add(node, "lookupNamespaceURI", lookup_namespace_uri);
    table.add(node, "lookupPrefix", lookup_prefix);
    table.add(node, "isDefaultNamespace", is_default_namespace);
    table.add(node, "contains", contains);
    table.add(node, "getRootNode", get_root_node);
    table.add(node, "compareDocumentPosition", compare_document_position);
    table.add(node, "getLineNo", get_line_no);
    table.add(node, "getNodePath", get_node_path);
    table.add(node, "C14N", c14n);
    table.add(node, "C14NFile", c14n_file);
}

/// A copy of a node in the same document, or of a whole document.
fn copy(node: &Node, deep: bool) -> Option<Node> {
    let copy = node.copy_to(&node.document(), deep)?;
    copy.share_ns(node);
    if node.is_document() {
        copy.set_document_data(Rc::new(Settings::clone(&settings(node))));
    }
    Some(copy)
}

fn clone_object(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this_object(interp, args)?;
    let node = super::node_of(interp, &object)?;
    // The clone of a declaration stands for no node.
    if node.is_declaration() {
        object.set_internal(Rc::new(()));
    } else if let Some(copy) = copy(&node, true) {
        attach(&object, &copy);
    }
    Ok(Value::Null)
}

fn clone_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    if node.is_declaration() {
        return Err(super::exception(interp, DomError::InvalidState));
    }
    match copy(&node, args.bool(0)) {
        Some(copy) => wrap(interp, &copy),
        None => Ok(Value::Bool(false)),
    }
}

fn has_child_nodes(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(this_node(interp, args)?.first_child().is_some()))
}

fn has_attributes(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(!this_node(interp, args)?.attributes().is_empty()))
}

/// The walks here call themselves for each level of the tree, and give up
/// where PHP's run out of stack.
fn nested_too_deep(interp: &Interp, depth: usize) -> bool {
    interp.check_nesting(depth, 128).is_err()
}

fn normalize_below(interp: &Interp, node: &Node, depth: usize) -> Result<()> {
    if nested_too_deep(interp, depth) {
        return Err(interp.error("Maximum call stack size reached. Infinite recursion?"));
    }
    let mut children = node.children().into_iter().peekable();
    while let Some(child) = children.next() {
        if child.kind() != NodeType::Text {
            normalize_below(interp, &child, depth + 1)?;
            continue;
        }
        let mut text = child.content();
        while let Some(next) = children.next_if(|n| n.kind() == NodeType::Text) {
            text.extend(next.content());
            next.unlink();
        }
        if text.is_empty() {
            child.unlink();
        } else {
            child.set_text(&text);
        }
    }
    for attribute in node.attributes() {
        normalize_below(interp, &attribute, depth + 1)?;
    }
    Ok(())
}

fn normalize(interp: &Interp, args: &mut Args) -> Result<Value> {
    normalize_below(interp, &this_node(interp, args)?, 0)?;
    Ok(Value::Null)
}

fn is_same_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    Ok(Value::Bool(optional_node(interp, args, 0)? == Some(node)))
}

fn equal(interp: &Interp, a: &Node, b: &Node, depth: usize) -> Result<bool> {
    use NodeType::*;
    if nested_too_deep(interp, depth) {
        return Err(interp.error("Maximum call stack size reached."));
    }
    if a.kind() != b.kind() {
        return Ok(false);
    }
    // Declarations and references are not compared by what hangs below them.
    let leaf = matches!(a.kind(), DocumentType | Dtd | EntityRef | Pi | Text | CData | Comment);
    let same = match a.kind() {
        Element => a.name() == b.name() && a.ns() == b.ns(),
        Attribute => a.name() == b.name() && a.ns().map(|n| n.href) == b.ns().map(|n| n.href) && a.content() == b.content(),
        Pi => a.name() == b.name() && a.content() == b.content(),
        Text | CData | Comment => a.content() == b.content(),
        DocumentType | Dtd => a.name() == b.name() && a.external_ids() == b.external_ids(),
        _ => a.name() == b.name(),
    };
    if !same || leaf {
        return Ok(same);
    }
    let (attributes, others) = (a.attributes(), b.attributes());
    if attributes.len() != others.len() {
        return Ok(false);
    }
    for x in &attributes {
        let mut found = false;
        for y in &others {
            if equal(interp, x, y, depth + 1)? {
                found = true;
                break;
            }
        }
        if !found {
            return Ok(false);
        }
    }
    if a.kind() == Attribute {
        return Ok(true);
    }
    // The DOM of the web has its declarations among the attributes.
    if !super::modern::is_modern(a) {
        let (mine, theirs) = (a.declarations(), b.declarations());
        if mine.len() != theirs.len() || !mine.iter().all(|x| theirs.contains(x)) {
            return Ok(false);
        }
    }
    let (children, others) = (a.children(), b.children());
    if children.len() != others.len() {
        return Ok(false);
    }
    for (x, y) in children.iter().zip(&others) {
        if !equal(interp, x, y, depth + 1)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_equal_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let same = match optional_node(interp, args, 0)? {
        Some(other) => equal(interp, &node, &other, 0)?,
        None => false,
    };
    Ok(Value::Bool(same))
}

fn is_supported(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let (feature, version) = (args.str(0), args.str(1));
    let known_version = version.is_empty() || &version[..] == b"1.0" || &version[..] == b"2.0";
    let xml = feature.eq_ignore_ascii_case(b"XML") && known_version;
    let core = feature.eq_ignore_ascii_case(b"Core") && (version.is_empty() || &version[..] == b"1.0");
    Ok(Value::Bool(xml || core))
}

/// The element namespace lookups start from.
fn scope(node: &Node) -> Option<Node> {
    match node.kind() {
        NodeType::Element => Some(node.clone()),
        NodeType::Document | NodeType::HtmlDocument => {
            node.children().into_iter().find(|n| n.kind() == NodeType::Element)
        }
        _ => node.parent().filter(|p| p.kind() == NodeType::Element),
    }
}

fn namespace_uri(node: &Node, prefix: Option<&[u8]>) -> Option<Vec<u8>> {
    let ns = scope(node)?.lookup_ns(prefix)?;
    (!ns.href.is_empty()).then_some(ns.href)
}

fn lookup_namespace_uri(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let prefix = args.non_null(0).map(|_| args.str(0)).filter(|p| !p.is_empty());
    Ok(super::string_or_null(namespace_uri(&node, prefix.as_ref().map(|p| p.as_slice()))))
}

fn lookup_prefix(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let uri = args.str(0);
    if uri.is_empty() {
        return Ok(Value::Null);
    }
    let prefix = scope(&node).and_then(|element| element.lookup_prefix(&uri)).and_then(|ns| ns.prefix);
    Ok(super::string_or_null(prefix))
}

fn is_default_namespace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let uri = args.str(0);
    Ok(Value::Bool(!uri.is_empty() && namespace_uri(&node, None).as_deref() == Some(&uri[..])))
}

fn contains(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let other = match args.object(0) {
        Some(object) => match object.internal::<super::NsObject>() {
            Some(ns) => return Ok(Value::Bool(node.contains(&ns.parent))),
            None => Some(super::node_of(interp, &object)?),
        },
        None => None,
    };
    Ok(Value::Bool(other.is_some_and(|other| node.contains(&other))))
}

fn root_of(node: &Node) -> Node {
    let mut root = node.clone();
    while let Some(parent) = root.parent() {
        root = parent;
    }
    root
}

fn get_root_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    wrap(interp, &root_of(&node))
}

fn compare_document_position(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    let other = arg_node(interp, args, 0)?;
    if node == other {
        return Ok(Value::Int(0));
    }
    let line = |n: &Node| {
        let mut line = vec![n.clone()];
        while let Some(parent) = line[line.len() - 1].parent() {
            line.push(parent);
        }
        line.reverse();
        line
    };
    let (mine, theirs) = (line(&node), line(&other));
    if mine[0] != theirs[0] {
        // Disconnected and implementation specific, in some fixed order.
        let order = if mine[0].address() < theirs[0].address() { 4 } else { 2 };
        return Ok(Value::Int(1 | 32 | order));
    }
    let common = mine.iter().zip(&theirs).take_while(|(a, b)| a == b).count();
    let result = if common == mine.len() {
        // The other is below this one.
        16 | 4
    } else if common == theirs.len() {
        8 | 2
    } else {
        let (a, b) = (&mine[common], &theirs[common]);
        match (a.kind() == NodeType::Attribute, b.kind() == NodeType::Attribute) {
            (true, false) => 4,
            (false, true) => 2,
            _ => {
                let mut next = a.next_sibling();
                while next.as_ref().is_some_and(|n| n != b) {
                    next = next.and_then(|n| n.next_sibling());
                }
                let attribute = if a.kind() == NodeType::Attribute { 32 } else { 0 };
                attribute | if next.is_some() { 4 } else { 2 }
            }
        }
    };
    Ok(Value::Int(result))
}

fn get_line_no(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(this_node(interp, args)?.line().max(0)))
}

fn get_node_path(interp: &Interp, args: &mut Args) -> Result<Value> {
    let node = this_node(interp, args)?;
    Ok(super::string_or_null(node.path()))
}

/// The canonical form of `$this`, with the arguments from `first` on.
fn canonical(interp: &Interp, args: &mut Args, first: usize) -> Result<Option<Vec<u8>>> {
    let node = this_node(interp, args)?;
    if !node.is_document() && !node.document().contains(&node) {
        return Err(super::fail_with(
            interp,
            &node,
            args,
            DomError::HierarchyRequest,
            "Canonicalization can only happen on nodes attached to a document.",
        )
        .err()
        .unwrap_or(crate::control::Unwind::Exit));
    }
    let (exclusive, comments) = (args.bool(first), args.bool(first + 1));
    let mut query = None;
    let mut namespaces = Vec::new();
    if args.non_null(first + 2).is_some() {
        let xpath = args.array(first + 2);
        let Some(expression) = xpath.get(&"query".into()) else {
            return Err(interp.value_error(format!(
                "{}(): Argument #{} ($xpath) must have a \"query\" key",
                args.function.name,
                first + 3
            )));
        };
        let Value::String(expression) = expression else {
            return Err(interp.type_error(format!(
                "{}(): Argument #{} ($xpath) \"query\" option must be a string, {} given",
                args.function.name,
                first + 3,
                expression.type_name()
            )));
        };
        query = Some(expression);
        if let Some(Value::Array(list)) = xpath.get(&"namespaces".into()) {
            for (prefix, uri) in list.pairs() {
                if let blitz_runtime::Key::Str(prefix) = prefix {
                    namespaces.push((prefix.to_vec(), interp.to_string(&uri)?.to_vec()));
                }
            }
        }
    }
    let mut prefixes = None;
    if args.non_null(first + 3).is_some() && exclusive {
        let mut list = Vec::new();
        for value in args.array(first + 3).values() {
            list.push(interp.to_string(&value)?.to_vec());
        }
        prefixes = Some(list);
    }
    let selected = query.as_ref().map(|q| (q.as_slice(), namespaces.as_slice()));
    let written = crate::ext::libxml::quietly(interp, &args.function.name, || {
        let modern = super::modern::is_modern(&node);
        blitz_libxml::canonicalize(&node, selected, exclusive, comments, prefixes.as_deref(), modern)
    })?;
    written.map_err(|_| interp.error("XPath query did not return a nodeset"))
}

fn c14n(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(canonical(interp, args, 0)?.map_or(Value::Bool(false), Value::str))
}

fn c14n_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0);
    let Some(data) = canonical(interp, args, 1)? else { return Ok(Value::Bool(false)) };
    let written = crate::ext::libxml::write_file(interp, &args.function.name, &path, &data)?;
    Ok(written.map_or(Value::Bool(false), |n| Value::Int(n as i64)))
}
