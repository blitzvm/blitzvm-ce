//! `DOMXPath`.
//!
//! Follows `ext/dom/xpath.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::collections::List;
use super::callbacks::{member, Callbacks};
use super::{optional_node, this_object, DomError, Methods};
use crate::builtin::Args;
use crate::control::{Result, Unwind};
use crate::ext::libxml::{self, Report};
use crate::interp::Interp;
use blitz_libxml::{Call, Item, Node, NodeType, Ns, XPath, XPathValue};
use blitz_runtime::{Object, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub struct XPathObject {
    pub document: Value,
    pub register_node_namespaces: Cell<bool>,
    namespaces: RefCell<Vec<(Vec<u8>, Vec<u8>)>>,
    callbacks: Callbacks,
    /// The evaluations of this object that are running.
    evaluating: Cell<u32>,
}

pub(super) fn methods(table: &mut Methods) {
    let xpath: &[&str] = &["DOMXPath", "Dom\\XPath"];
    table.add(xpath, "__construct", construct);
    table.add(xpath, "evaluate", evaluate);
    table.add(xpath, "query", query);
    table.add(xpath, "registerNamespace", register_namespace);
    table.add(xpath, "registerPhpFunctions", register_php_functions);
    table.add(xpath, "registerPhpFunctionNS", register_php_function_ns);
    table.add(xpath, "quote", quote);
    table.add(xpath, "__write", write);
}

/// The one writable property, `registerNodeNamespaces`.
fn write(interp: &Interp, args: &mut Args) -> Result<Value> {
    state(interp, args)?.register_node_namespaces.set(args.bool(1));
    Ok(Value::Null)
}

fn state(interp: &Interp, args: &Args) -> Result<Rc<XPathObject>> {
    let object = this_object(interp, args)?;
    object.internal::<XPathObject>().ok_or_else(|| super::exception(interp, DomError::InvalidState))
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = this_object(interp, args)?;
    super::arg_node(interp, args, 0)?;
    if object.internal::<XPathObject>().is_some_and(|state| state.evaluating.get() > 0) {
        // An anonymous class has a NUL in its name, which PHP prints too.
        let mut message = b"Cannot call ".to_vec();
        message.extend_from_slice(&object.class_name());
        message.extend_from_slice(b"::__construct() while an XPath evaluation is in progress");
        return Err(interp.error(message));
    }
    object.set_internal(Rc::new(XPathObject {
        document: args.get(0),
        register_node_namespaces: Cell::new(args.non_null(1).is_none() || args.bool(1)),
        namespaces: RefCell::default(),
        callbacks: Callbacks::default(),
        evaluating: Cell::new(0),
    }));
    Ok(Value::Null)
}

fn register_php_functions(interp: &Interp, args: &mut Args) -> Result<Value> {
    state(interp, args)?.callbacks.register_functions(interp, args)?;
    Ok(Value::Null)
}

fn register_php_function_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    state(interp, args)?.callbacks.register_function(interp, args, "http://php.net/xpath")?;
    Ok(Value::Null)
}

fn register_namespace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let state = state(interp, args)?;
    let (prefix, uri) = (args.str(0).to_vec(), args.str(1).to_vec());
    if prefix.is_empty() || uri.is_empty() {
        return Ok(Value::Bool(false));
    }
    let mut namespaces = state.namespaces.borrow_mut();
    namespaces.retain(|(p, _)| *p != prefix);
    namespaces.push((prefix, uri));
    Ok(Value::Bool(true))
}

/// The prefixes in scope at a node.
pub fn namespaces_in_scope(node: &Node) -> Vec<Ns> {
    let mut found: Vec<Ns> = Vec::new();
    let mut next = Some(node.clone());
    while let Some(node) = next {
        for ns in node.declarations() {
            if ns.prefix.is_some() && !found.iter().any(|f| f.prefix == ns.prefix) {
                found.push(ns);
            }
        }
        next = node.parent();
    }
    found
}

fn run(interp: &Interp, args: &mut Args, as_list: bool) -> Result<Value> {
    let state = state(interp, args)?;
    let function = args.function.name.clone();
    let object: Option<Object> = match &state.document {
        Value::Object(object) => Some(object.clone()),
        _ => None,
    };
    let Some(object) = object else { return Err(super::exception(interp, DomError::InvalidState)) };
    let document = super::node_of(interp, &object)?;
    let context = match optional_node(interp, args, 1)? {
        Some(node) => node,
        None => document.children().into_iter().find(|n| n.kind() == NodeType::Element).unwrap_or_else(|| document.clone()),
    };
    if !context.same_document(&document) {
        return Err(interp.error("Node from wrong document"));
    }
    let register = match args.non_null(2) {
        Some(_) => args.bool(2),
        None => state.register_node_namespaces.get(),
    };
    let mut namespaces = state.namespaces.borrow().clone();
    if register && super::modern::is_modern(&document) {
        let element = std::iter::successors(Some(context.clone()), Node::parent).find(|n| n.kind() == NodeType::Element);
        for (prefix, href) in element.iter().flat_map(super::modern::namespaces_in_scope) {
            namespaces.push((prefix.unwrap_or_default(), href));
        }
    } else if register {
        for ns in namespaces_in_scope(&context) {
            namespaces.push((ns.prefix.unwrap_or_default(), ns.href));
        }
    }
    let expression = args.str(0).to_vec();
    let callbacks = state.callbacks.clone();
    let custom_names = callbacks.custom_names();
    let mut thrown: Option<Unwind> = None;
    let result = {
        let mut call = |which: Call<'_>, values: Vec<XPathValue>| {
            if thrown.is_some() {
                return None;
            }
            match callbacks.dispatch(interp, which, values) {
                Ok(value) => value,
                Err(unwind) => {
                    thrown = Some(unwind);
                    None
                }
            }
        };
        state.evaluating.set(state.evaluating.get() + 1);
        let (value, errors) = blitz_libxml::capture(|| {
            XPath { context: &context, namespaces: &namespaces, functions: Some(&mut call), custom: &custom_names }.evaluate(&expression)
        });
        state.evaluating.set(state.evaluating.get() - 1);
        (value, errors)
    };
    if let Some(unwind) = thrown {
        return Err(unwind);
    }
    let (value, errors) = result;
    libxml::raise(interp, &function, Report::Plain, errors)?;
    let modern = super::modern::is_modern(&document);
    let Some(value) = value else {
        if modern {
            return Err(interp.error("Could not evaluate XPath expression"));
        }
        return Ok(Value::Bool(false));
    };
    if modern && matches!(&value, XPathValue::Nodes(items) if items.iter().any(|i| matches!(i, Item::Ns { .. }))) {
        let message = "The namespace axis is not well-defined in the living DOM specification. \
                       Use Dom\\Element::getInScopeNamespaces() or Dom\\Element::getDescendantNamespaces() instead.";
        return Err(super::modern::raise(interp, DomError::NotSupported, message));
    }
    Ok(match value {
        XPathValue::Nodes(items) => {
            let mut values = Vec::new();
            for item in items {
                values.push(member(interp, item)?);
            }
            list_of(interp, &document, values)?
        }
        _ if as_list => list_of(interp, &document, Vec::new())?,
        XPathValue::Bool(b) => Value::Bool(b),
        XPathValue::Number(n) => Value::Float(n),
        XPathValue::String(s) => Value::str(s),
    })
}

fn list_of(interp: &Interp, document: &Node, values: Vec<Value>) -> Result<Value> {
    if super::modern::is_modern(document) {
        return List::object_as(interp, List::Fixed(values), b"Dom\\NodeList");
    }
    List::object(interp, List::Fixed(values))
}

fn evaluate(interp: &Interp, args: &mut Args) -> Result<Value> {
    run(interp, args, false)
}

fn query(interp: &Interp, args: &mut Args) -> Result<Value> {
    run(interp, args, true)
}

/// A string as an XPath literal.
fn quote(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    if text.contains(&0) {
        let function = &args.function.name;
        return Err(interp.value_error(format!("{function}(): Argument #1 ($str) must not contain any null bytes")));
    }
    let mut out = Vec::new();
    if !text.contains(&b'\'') {
        out.push(b'\'');
        out.extend_from_slice(&text);
        out.push(b'\'');
    } else if !text.contains(&b'"') {
        out.push(b'"');
        out.extend_from_slice(&text);
        out.push(b'"');
    } else {
        // Both kinds of quote: pieces joined with concat().
        out.extend_from_slice(b"concat(");
        let mut rest = &text[..];
        let mut first = true;
        while !rest.is_empty() {
            let single = rest.iter().position(|&b| b == b'\'').unwrap_or(rest.len());
            let double = rest.iter().position(|&b| b == b'"').unwrap_or(rest.len());
            let (end, quote) = if single > double { (single, b'\'') } else { (double, b'"') };
            if !first {
                out.push(b',');
            }
            out.push(quote);
            out.extend_from_slice(&rest[..end]);
            out.push(quote);
            rest = &rest[end..];
            first = false;
        }
        out.push(b')');
    }
    Ok(Value::str(out))
}
