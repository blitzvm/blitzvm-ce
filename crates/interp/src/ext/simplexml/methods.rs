//! The functions and methods of SimpleXML.

use super::{add_namespace, attach, of, text, Kind, State, Sxe};
use crate::builtin::{declared, Args, Builtin, Handler, Table};
use crate::control::Result;
use crate::interp::Interp;
use crate::ext::libxml::{self, Report};
use blitz_libxml::{Input, Node, NodeType, Ns, XPathValue};
use blitz_runtime::{Array, Object, Value};
use indexmap::IndexMap;
use std::rc::Rc;

pub(super) fn functions(table: &mut Table) {
    table.add("simplexml_load_string", load_string);
    table.add("simplexml_load_file", load_file);
    table.add("simplexml_import_dom", import_dom);
}

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let methods: [(&str, Handler); 22] = [
        ("__construct", construct),
        ("xpath", xpath),
        ("registerXPathNamespace", register_xpath_namespace),
        ("asXML", as_xml),
        ("saveXML", as_xml),
        ("getNamespaces", get_namespaces),
        ("getDocNamespaces", get_doc_namespaces),
        ("children", children),
        ("attributes", attributes),
        ("addChild", add_child),
        ("addAttribute", add_attribute),
        ("getName", get_name),
        ("__toString", to_string),
        ("__debugInfo", debug_info),
        ("count", count),
        ("rewind", rewind),
        ("valid", valid),
        ("current", current),
        ("key", key),
        ("next", next),
        ("hasChildren", has_children),
        ("getChildren", get_children),
    ];
    for (name, handler) in methods {
        let full = format!("SimpleXMLElement::{name}");
        table.insert(full.clone(), Rc::new(declared(&full, handler)));
    }
}

fn this(interp: &Interp, args: &Args) -> Result<(Object, Rc<Sxe>)> {
    let found = args.this.as_ref().and_then(|object| of(object).map(|sxe| (object.clone(), sxe)));
    found.ok_or_else(|| interp.error("SimpleXMLElement is not properly initialized"))
}

fn root(document: &Node) -> Option<Node> {
    document.children().into_iter().find(|n| n.kind() == NodeType::Element)
}

fn root_state(node: Node, namespace: Vec<u8>, is_prefix: bool) -> State {
    State { node, kind: Kind::Node, name: None, namespace: (!namespace.is_empty()).then_some(namespace), is_prefix }
}

/// The class named by the argument at `index`, which must be a SimpleXMLElement.
fn class_name(interp: &Interp, args: &Args, index: usize) -> Result<Vec<u8>> {
    let Some(name) = args.non_null(index) else { return Ok(b"SimpleXMLElement".to_vec()) };
    let name = interp.to_string(&name)?;
    let base = interp.require_class(b"SimpleXMLElement")?;
    match interp.autoload_class(&name)? {
        Some(class) if class.is_a(base.id) => Ok(class.name.to_vec()),
        _ => Err(interp.type_error(format!(
            "{}(): Argument #{} ($class_name) must be a class name derived from SimpleXMLElement or null, {} given",
            args.function.name,
            index + 1,
            String::from_utf8_lossy(&name)
        ))),
    }
}

fn new_object(interp: &Interp, class: &[u8], state: State) -> Result<Value> {
    // With the constants in the class's property defaults evaluated
    // (`zend_update_class_constants`).
    let class = interp.require_class(class)?;
    let object = interp.instantiate(&class)?;
    attach(&object, state);
    Ok(Value::Object(object))
}

/// Parses text, or the file at `path`.
fn parse(interp: &Interp, function: &str, source: &[u8], is_path: bool, options: i64) -> Result<Option<Node>> {
    let options = options as i32;
    let path = if is_path { crate::ext::dom::absolute_path(source) } else { Vec::new() };
    let streamed = is_path && path.windows(3).any(|w| w == b"://");
    let data = match streamed {
        true => match libxml::read_file(interp, function, &path)? {
            Some(data) => Some(data),
            None => return Ok(None),
        },
        false => None,
    };
    // SimpleXML sets no error handler on the parser, so the library's own
    // lines are what becomes warnings.
    libxml::run(interp, function, Report::Reader, |loader| {
        let input = match &data {
            Some(data) => Input::Text { data, url: Some(&path) },
            None if is_path => Input::File(&path),
            None => Input::Text { data: source, url: None },
        };
        blitz_libxml::parse_xml(input, None, options, loader)
    })
}

fn load(interp: &Interp, args: &mut Args, is_path: bool) -> Result<Value> {
    let function = args.function.name.clone();
    let source = args.str(0).to_vec();
    if is_path && source.contains(&0) {
        return Err(interp.value_error(format!("{function}(): Argument #1 ($filename) must not contain any null bytes")));
    }
    let class = class_name(interp, args, 1)?;
    if i32::try_from(args.int_or(2, 0)).is_err() {
        return Err(interp.value_error(format!("{function}(): Argument #3 ($options) is too large")));
    }
    if is_path && source.windows(3).any(|w| w == b"%00") {
        // The library then reports that it could not read the file.
        interp.warning(format!("{function}(): URI must not contain percent-encoded NUL bytes"))?;
        interp.warning(format!(
            "{function}(): I/O warning : failed to load \"{}\": No such file or directory",
            String::from_utf8_lossy(&source)
        ))?;
        return Ok(Value::Bool(false));
    }
    let document = parse(interp, &function, &source, is_path, args.int_or(2, 0))?;
    match document {
        // A recovered document may have no element; it then stands for itself.
        Some(document) => {
            let node = root(&document).unwrap_or(document);
            new_object(interp, &class, root_state(node, args.str(3).to_vec(), args.bool(4)))
        }
        None => Ok(Value::Bool(false)),
    }
}

fn load_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    load(interp, args, false)
}

fn load_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    load(interp, args, true)
}

fn import_dom(interp: &Interp, args: &mut Args) -> Result<Value> {
    let class = class_name(interp, args, 1)?;
    let node = args.object(0).and_then(|object| {
        super::node_of(&object).or_else(|| crate::ext::dom::node_of(interp, &object).ok())
    });
    let Some(mut node) = node else {
        return Err(interp.type_error("simplexml_import_dom(): Argument #1 ($node) must be a valid XML node"));
    };
    if node.is_document() {
        match root(&node) {
            Some(element) => node = element,
            None => {
                interp.warning("simplexml_import_dom(): Invalid Nodetype to import")?;
                return Ok(Value::Null);
            }
        }
    }
    if node.kind() != NodeType::Element {
        interp.warning("simplexml_import_dom(): Invalid Nodetype to import")?;
        return Ok(Value::Null);
    }
    new_object(interp, &class, root_state(node, Vec::new(), false))
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(object) = args.this.clone() else { return Ok(Value::Null) };
    let source = args.str(0).to_vec();
    if i32::try_from(args.int_or(1, 0)).is_err() {
        return Err(interp.throw_new("Exception", "SimpleXMLElement::__construct(): Argument #2 ($options) is invalid"));
    }
    let is_url = args.bool(2);
    if source.contains(&0) {
        return Err(interp.value_error("SimpleXMLElement::__construct(): Argument #1 ($data) must not contain any null bytes"));
    }
    if is_url && source.windows(3).any(|w| w == b"%00") {
        interp.warning("SimpleXMLElement::__construct(): URI must not contain percent-encoded NUL bytes")?;
        return Err(interp.throw_new("Exception", "String could not be parsed as XML"));
    }
    let document = parse(interp, "SimpleXMLElement::__construct", &source, is_url, args.int_or(1, 0))?;
    let Some(document) = document else {
        return Err(interp.throw_new("Exception", "String could not be parsed as XML"));
    };
    let node = root(&document).unwrap_or(document);
    attach(&object, root_state(node, args.str(3).to_vec(), args.bool(4)));
    Ok(Value::Null)
}

fn xpath(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, sxe) = this(interp, args)?;
    if sxe.state.kind == Kind::Attributes {
        return Ok(Value::Null);
    }
    let Some(context) = sxe.state.first() else { return Ok(Value::Null) };
    // A recovered document with no element stands for itself.
    if context.kind() == NodeType::Document {
        return Err(interp.error("SimpleXMLElement is not properly initialized"));
    }
    let mut namespaces = sxe.namespaces.borrow().clone();
    for ns in crate::ext::dom::namespaces_in_scope(&context) {
        namespaces.push((ns.prefix.unwrap_or_default(), ns.href));
    }
    let expression = args.str(0).to_vec();
    let result = libxml::quietly(interp, "SimpleXMLElement::xpath", || {
        let query = blitz_libxml::XPath { context: &context, namespaces: &namespaces, functions: None, custom: &[] };
        query.evaluate(&expression)
    })?;
    let items = match result {
        Some(XPathValue::Nodes(items)) => items,
        None => return Ok(Value::Bool(false)),
        Some(other) => {
            let kind = match other {
                XPathValue::Bool(_) => "bool",
                XPathValue::Number(_) => "number",
                _ => "string",
            };
            interp.warning(format!(
                "SimpleXMLElement::xpath(): XPath expression must return a node set, {kind} returned"
            ))?;
            return Ok(Value::Bool(false));
        }
    };
    let mut out = Array::new();
    for item in items {
        let blitz_libxml::Item::Node(node) = item else { continue };
        let plain = |node: Node| State { node, kind: Kind::Node, name: None, namespace: None, is_prefix: false };
        let state = match (node.kind(), node.parent()) {
            (NodeType::Text, Some(parent)) => plain(parent),
            // An attribute is the list of that name on its element.
            (NodeType::Attribute, Some(parent)) => State {
                name: Some(node.name()),
                kind: Kind::Attributes,
                namespace: node.ns().map(|ns| ns.href),
                ..plain(parent)
            },
            (NodeType::Element | NodeType::Pi | NodeType::Comment, _) => plain(node),
            _ => continue,
        };
        out.push(Value::Object(interp.sxe_object(&object, state)?));
    }
    Ok(Value::array(out))
}

fn register_xpath_namespace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, sxe) = this(interp, args)?;
    let (prefix, uri) = (args.str(0).to_vec(), args.str(1).to_vec());
    if prefix.is_empty() {
        return Ok(Value::Bool(false));
    }
    let mut namespaces = sxe.namespaces.borrow_mut();
    namespaces.retain(|(p, _)| *p != prefix);
    namespaces.push((prefix, uri));
    Ok(Value::Bool(true))
}

fn as_xml(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, sxe) = this(interp, args)?;
    let Some(node) = sxe.state.first() else { return Ok(Value::Bool(false)) };
    let document = node.document();
    let whole = node.parent().is_some_and(|p| p.is_document());
    let encoding = document.encoding();
    let target = if whole { &document } else { &node };
    // A document of the `Dom` classes is written as those write it.
    let dumped = match crate::ext::dom::settings(&document).modern.get() {
        true => crate::ext::dom::modern::xml_bytes(&document, target, 0),
        false => blitz_libxml::dump_xml(target, encoding.as_deref(), 0),
    };
    let Some(data) = dumped else { return Ok(Value::Bool(false)) };
    match args.non_null(0) {
        Some(path) => {
            let path = interp.to_string(&path)?;
            if path.windows(3).any(|w| w == b"%00") {
                interp.warning(format!("{}(): URI must not contain percent-encoded NUL bytes", args.function.name))?;
                return Ok(Value::Bool(false));
            }
            let written = libxml::write_file(interp, &args.function.name, &path, &data)?;
            Ok(Value::Bool(written.is_some()))
        }
        None => Ok(Value::str(data)),
    }
}

fn used_namespaces(node: &Node, recursive: bool, into: &mut Array) {
    if let Some(ns) = node.ns() {
        add_namespace(into, &ns);
    }
    for attribute in node.attributes() {
        if let Some(ns) = attribute.ns() {
            add_namespace(into, &ns);
        }
    }
    if recursive {
        for child in node.children() {
            if child.kind() == NodeType::Element {
                used_namespaces(&child, true, into);
            }
        }
    }
}

fn get_namespaces(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, sxe) = this(interp, args)?;
    let mut out = Array::new();
    if let Some(node) = sxe.state.first() {
        match node.kind() {
            NodeType::Element => used_namespaces(&node, args.bool(0), &mut out),
            NodeType::Attribute => {
                if let Some(ns) = node.ns() {
                    add_namespace(&mut out, &ns);
                }
            }
            _ => {}
        }
    }
    Ok(Value::array(out))
}

fn declared_namespaces(node: &Node, recursive: bool, into: &mut Array) {
    if node.kind() != NodeType::Element {
        return;
    }
    for ns in node.declarations() {
        add_namespace(into, &ns);
    }
    // A document of the Dom classes holds its declarations as attributes
    // (`sxe_add_registered_namespaces`).
    for attribute in node.attributes() {
        if let Some(ns) = attribute.ns()
            && ns.href == b"http://www.w3.org/2000/xmlns/"
        {
            let prefix = ns.prefix.is_some().then(|| attribute.name());
            add_namespace(into, &Ns { prefix, href: attribute.content() });
        }
    }
    if recursive {
        for child in node.children() {
            declared_namespaces(&child, true, into);
        }
    }
}

fn get_doc_namespaces(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, sxe) = this(interp, args)?;
    let from_root = args.non_null(1).is_none_or(|_| args.bool(1));
    let node = match from_root {
        true => root(&sxe.state.node.document()),
        false => Some(sxe.state.node.clone()),
    };
    let Some(node) = node else { return Ok(Value::Bool(false)) };
    let mut out = Array::new();
    declared_namespaces(&node, args.bool(0), &mut out);
    Ok(Value::array(out))
}

/// `children()` and `attributes()`.
fn list(interp: &Interp, args: &mut Args, kind: Kind) -> Result<Value> {
    let (object, sxe) = this(interp, args)?;
    if sxe.state.kind == Kind::Attributes {
        return Ok(Value::Null);
    }
    let Some(node) = sxe.state.first() else { return Ok(Value::Null) };
    let namespace = match args.non_null(0) {
        Some(value) => Some(interp.to_string(&value)?.to_vec()).filter(|ns| !ns.is_empty()),
        None => None,
    };
    let is_prefix = namespace.is_some() && args.bool(1);
    let state = State { node, kind, name: None, namespace, is_prefix };
    Ok(Value::Object(interp.sxe_object(&object, state)?))
}

fn children(interp: &Interp, args: &mut Args) -> Result<Value> {
    list(interp, args, Kind::Children)
}

fn attributes(interp: &Interp, args: &mut Args) -> Result<Value> {
    list(interp, args, Kind::Attributes)
}

fn split(name: &[u8]) -> (Option<&[u8]>, &[u8]) {
    crate::ext::dom::split_name(name)
}

fn add_child(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, sxe) = this(interp, args)?;
    let name = args.str(0).to_vec();
    if name.is_empty() {
        return Err(interp.value_error("SimpleXMLElement::addChild(): Argument #1 ($qualifiedName) must not be empty"));
    }
    if sxe.state.kind == Kind::Attributes {
        interp.warning("SimpleXMLElement::addChild(): Cannot add element to attributes")?;
        return Ok(Value::Null);
    }
    let Some(parent) = sxe.state.first() else {
        interp.warning(
            "SimpleXMLElement::addChild(): Cannot add child. Parent is not a permanent member of the XML tree",
        )?;
        return Ok(Value::Null);
    };
    let (prefix, local) = split(&name);
    let content = match args.non_null(1) {
        Some(value) => Some(interp.to_string(&value)?),
        None => None,
    };
    // The content is read as XML text, with its entity references.
    let child = libxml::quietly(interp, "SimpleXMLElement::addChild", || match &content {
        Some(content) => parent.document().new_element_with(local, content),
        None => parent.document().new_element(local),
    })?;
    parent.insert(&child, None);
    match args.non_null(2) {
        Some(uri) => {
            let uri = interp.to_string(&uri)?.to_vec();
            let declaration = Ns { prefix: prefix.map(<[u8]>::to_vec), href: uri.clone() };
            if uri.is_empty() {
                child.declare_ns(&declaration);
            } else if let Some(found) = parent.lookup_prefix(&uri) {
                child.use_ns_of(&parent, found.prefix.as_deref(), &uri);
            } else {
                child.declare_ns(&declaration);
                child.use_ns(prefix, &uri);
            }
        }
        None => {
            // The new element is in the namespace of its parent.
            if let Some(ns) = parent.ns()
                && !child.use_ns_of(&parent, ns.prefix.as_deref(), &ns.href)
            {
                // Nothing declares it in a document of the `Dom` classes.
                child.set_ns_kept(ns.prefix.as_deref(), &ns.href);
            }
        }
    }
    let namespace = match prefix.is_some() || args.non_null(2).is_some() {
        true => child.ns().and_then(|ns| ns.prefix),
        false => None,
    };
    let is_prefix = namespace.is_some();
    let state = State { node: child, kind: Kind::Node, name: Some(local.to_vec()), namespace, is_prefix };
    Ok(Value::Object(interp.sxe_object(&object, state)?))
}

fn add_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, sxe) = this(interp, args)?;
    let name = args.str(0).to_vec();
    if name.is_empty() {
        return Err(interp.value_error("SimpleXMLElement::addAttribute(): Argument #1 ($qualifiedName) must not be empty"));
    }
    let mut node = sxe.state.first();
    if node.as_ref().is_some_and(|n| n.kind() != NodeType::Element) {
        node = node.and_then(|n| n.parent());
    }
    let Some(node) = node else {
        interp.warning("SimpleXMLElement::addAttribute(): Unable to locate parent Element")?;
        return Ok(Value::Null);
    };
    let uri = match args.non_null(2) {
        Some(uri) => Some(interp.to_string(&uri)?.to_vec()),
        None => None,
    };
    let (prefix, local) = split(&name);
    if prefix.is_none() && uri.as_ref().is_some_and(|u| !u.is_empty()) {
        interp.warning("SimpleXMLElement::addAttribute(): Attribute requires prefix for namespace")?;
        return Ok(Value::Null);
    }
    let taken = node.attributes().iter().any(|a| a.name() == local && a.ns().map(|ns| ns.href) == uri);
    if taken {
        interp.warning("SimpleXMLElement::addAttribute(): Attribute already exists")?;
        return Ok(Value::Null);
    }
    let value = args.str(1).to_vec();
    let attribute = node.document().new_attribute(local, &value);
    node.add_attribute(&attribute);
    if let Some(uri) = uri {
        let found = match node.lookup_prefix(&uri) {
            Some(found) => found.prefix,
            None => {
                node.declare_ns(&Ns { prefix: prefix.map(<[u8]>::to_vec), href: uri.clone() });
                prefix.map(<[u8]>::to_vec)
            }
        };
        attribute.use_ns(found.as_deref(), &uri);
    }
    Ok(Value::Null)
}

fn get_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, sxe) = this(interp, args)?;
    Ok(Value::str(sxe.state.first().map(|n| n.name()).unwrap_or_default()))
}

fn to_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    // sxe_object_cast_ex: an element without a node is an empty string.
    if args.this.as_ref().is_some_and(|object| of(object).is_none()) {
        return Ok(Value::str(""));
    }
    let (_, sxe) = this(interp, args)?;
    Ok(Value::str(text(&sxe.state).unwrap_or_default()))
}

fn debug_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = this(interp, args)?;
    Ok(Value::array(super::properties(interp, &object, true)?.unwrap_or_default()))
}

fn count(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, sxe) = this(interp, args)?;
    Ok(Value::Int(sxe.state.count()))
}

/// Makes the element for `node` the current one of the iteration.
fn stand_on(interp: &Interp, object: &Object, sxe: &Sxe, node: Option<Node>) -> Result<()> {
    let current = match node {
        Some(node) => Some(interp.sxe_object(object, sxe.state.derive(node, Kind::Node, None))?),
        None => None,
    };
    let old = sxe.current.replace(current);
    drop(old);
    Ok(())
}

fn rewind(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, sxe) = this(interp, args)?;
    stand_on(interp, &object, &sxe, sxe.state.first_selected())?;
    Ok(Value::Null)
}

fn valid(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, sxe) = this(interp, args)?;
    Ok(Value::Bool(sxe.current.borrow().is_some()))
}

/// The current element of the iteration, and its node.
fn standing(interp: &Interp, sxe: &Sxe) -> Result<(Object, Rc<Sxe>)> {
    let current = sxe.current.borrow().clone();
    current
        .and_then(|object| of(&object).map(|sxe| (object, sxe)))
        .ok_or_else(|| interp.error("Iterator not initialized or already consumed"))
}

fn current(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, sxe) = this(interp, args)?;
    Ok(Value::Object(standing(interp, &sxe)?.0))
}

fn key(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, sxe) = this(interp, args)?;
    Ok(Value::str(standing(interp, &sxe)?.1.state.node.name()))
}

fn next(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, sxe) = this(interp, args)?;
    let Ok((_, element)) = standing(interp, &sxe) else { return Ok(Value::Null) };
    stand_on(interp, &object, &sxe, sxe.state.next_from(element.state.node.next_sibling()))?;
    Ok(Value::Null)
}

fn has_children(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, sxe) = this(interp, args)?;
    if sxe.state.kind == Kind::Attributes || sxe.current.borrow().is_none() {
        return Ok(Value::Bool(false));
    }
    let element = standing(interp, &sxe)?.1;
    Ok(Value::Bool(element.state.node.children().iter().any(|c| c.kind() == NodeType::Element)))
}

fn get_children(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, sxe) = this(interp, args)?;
    if sxe.state.kind == Kind::Attributes || sxe.current.borrow().is_none() {
        return Ok(Value::Null);
    }
    Ok(Value::Object(standing(interp, &sxe)?.0))
}
