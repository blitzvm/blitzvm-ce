//! The SimpleXML extension on libxml2. An object stands for a node and, when
//! it was reached through a name, for the siblings that match: "the `item`
//! children of this element", "the attributes of that one". The classes are
//! declared in PHP (`simplexml.php`); what objects of them do as objects
//! (properties, `[...]`, casts, comparison) is here and in `access.rs`.
//!
//! The behaviour follows ext/simplexml of php-src (see THIRD_PARTY_NOTICES).

mod access;
mod methods;
mod view;

pub use access::{
    dimension_exists, dimension_read, dimension_unset, dimension_write, modify_property, property_exists,
    property_read, property_unset, property_write, Fetch,
};
pub use view::properties;

use crate::builtin::{Builtin, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_libxml::{Node, NodeType, Ns};
use blitz_runtime::object::Scalar;
use blitz_runtime::{Object, Value};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

pub const PRELUDE: &str = include_str!("simplexml.php");

pub fn register(table: &mut Table) {
    methods::functions(table);
}

pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    methods::methods(table);
}

/// Which nodes an object stands for.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    /// The node itself.
    Node,
    /// The child elements of the node that have one name.
    Named,
    /// All child elements of the node.
    Children,
    /// The attributes of the node, or those of one name.
    Attributes,
}

#[derive(Clone)]
pub struct State {
    pub node: Node,
    pub kind: Kind,
    pub name: Option<Vec<u8>>,
    /// Only nodes of this namespace: a URI, or a prefix with `is_prefix`.
    pub namespace: Option<Vec<u8>>,
    pub is_prefix: bool,
}

/// The built-in state of a `SimpleXMLElement`.
pub struct Sxe {
    pub state: State,
    /// The element an iteration stands on.
    pub current: RefCell<Option<Object>>,
    /// The namespaces of `registerXPathNamespace`.
    pub namespaces: RefCell<Vec<(Vec<u8>, Vec<u8>)>>,
}

pub fn of(object: &Object) -> Option<Rc<Sxe>> {
    object.internal::<Sxe>()
}

/// The state of an element whose constructor has not run.
struct Uninitialized;

/// Whether the object behaves as an element, with or without a node.
pub fn is_element(object: &Object) -> bool {
    of(object).is_some() || object.internal::<Uninitialized>().is_some()
}

/// `count()` of an element whose class keeps the class's own method: the
/// count handler answers, with no call of the method (`sxe_count_elements`).
pub fn counted(interp: &Interp, object: &Object) -> Option<Result<Value>> {
    let own = interp.class_of(object).method(b"count").is_some_and(|m| interp.class(m.class_id).internal);
    if !own || !is_element(object) {
        return None;
    }
    Some(match of(object) {
        Some(sxe) => Ok(Value::Int(sxe.state.count())),
        None => Err(interp.error("SimpleXMLElement is not properly initialized")),
    })
}

/// The `Error` of an element whose constructor has not run, for what needs
/// its node (GET_NODE).
pub fn check_initialized(interp: &Interp, object: &Object) -> Result<()> {
    if object.internal::<Uninitialized>().is_some() {
        return Err(interp.error("SimpleXMLElement is not properly initialized"));
    }
    Ok(())
}

/// The state a new object of an element class starts with.
pub fn prepare(object: &Object) {
    object.set_internal(Rc::new(Uninitialized));
    object.set_order(order);
    object.set_scalar(uninitialized_scalar);
}

/// As a string it is empty, and so a zero as a number (sxe_object_cast_ex).
fn uninitialized_scalar(_: &Object, wanted: Scalar) -> Option<Value> {
    matches!(wanted, Scalar::Text).then(|| Value::str(""))
}

impl State {
    pub fn matches(&self, node: &Node) -> bool {
        match (&self.namespace, node.ns()) {
            (None, None) => true,
            (None, Some(ns)) => ns.prefix.is_none(),
            (Some(wanted), Some(ns)) => match self.is_prefix {
                true => ns.prefix.as_ref() == Some(wanted),
                false => ns.href == *wanted,
            },
            (Some(_), None) => false,
        }
    }

    /// Whether the node is one of those the object iterates over.
    pub fn selects(&self, node: &Node) -> bool {
        let wanted = match self.kind {
            Kind::Attributes => NodeType::Attribute,
            _ => NodeType::Element,
        };
        let named = match self.kind {
            Kind::Attributes | Kind::Named => self.name.as_ref().is_none_or(|name| node.name() == *name),
            _ => true,
        };
        node.kind() == wanted && named && self.matches(node)
    }

    /// The first selected node among `node` and the siblings after it.
    pub fn next_from(&self, mut node: Option<Node>) -> Option<Node> {
        while let Some(found) = node {
            if self.selects(&found) {
                return Some(found);
            }
            node = found.next_sibling();
        }
        None
    }

    /// The first node an iteration visits.
    pub fn first_selected(&self) -> Option<Node> {
        let first = match self.kind {
            Kind::Attributes => self.node.attributes().into_iter().next(),
            _ => self.node.first_child(),
        };
        self.next_from(first)
    }

    /// The node the object means where one is wanted.
    pub fn first(&self) -> Option<Node> {
        match self.kind {
            Kind::Node => Some(self.node.clone()),
            _ => self.first_selected(),
        }
    }

    pub fn count(&self) -> i64 {
        let mut count = 0;
        let mut node = self.first_selected();
        while let Some(found) = node {
            count += 1;
            node = self.next_from(found.next_sibling());
        }
        count
    }

    /// A state for `node` with the namespace filter of this one.
    pub fn derive(&self, node: Node, kind: Kind, name: Option<Vec<u8>>) -> State {
        let namespace = self.namespace.clone().filter(|ns| !ns.is_empty());
        let is_prefix = namespace.is_some() && self.is_prefix;
        State { node, kind, name, namespace, is_prefix }
    }
}

/// The text of the children of an element or attribute, without that of
/// child elements.
pub fn text_of(node: &Node) -> Vec<u8> {
    let mut out = Vec::new();
    let mut child = node.first_child();
    while let Some(found) = child {
        if matches!(found.kind(), NodeType::Text | NodeType::CData | NodeType::EntityRef) {
            out.extend(found.content());
        }
        child = found.next_sibling();
    }
    out
}

/// What the object is as a string; `None` when there is no node.
pub fn text(state: &State) -> Option<Vec<u8>> {
    let node = state.first()?;
    if state.kind == Kind::Node && matches!(node.kind(), NodeType::Comment | NodeType::Pi) {
        return Some(node.content());
    }
    node.first_child().map(|_| text_of(&node))
}

fn scalar(object: &Object, wanted: Scalar) -> Option<Value> {
    let sxe = of(object)?;
    Some(match wanted {
        Scalar::Bool => {
            let found = sxe.state.kind != Kind::Node && sxe.state.first_selected().is_some();
            Value::Bool(found || !view::is_empty(&sxe.state))
        }
        Scalar::Text => Value::str(text(&sxe.state).unwrap_or_default()),
        // Read from the text.
        Scalar::Int => return None,
    })
}

/// Two objects are equal when they stand for the same node, and uncomparable
/// otherwise.
fn order(a: &Object, b: &Object) -> Option<Option<Ordering>> {
    if !is_element(a) || !is_element(b) {
        return None;
    }
    let (Some(a), Some(b)) = (of(a), of(b)) else { return Some(None) };
    Some((a.state.node == b.state.node).then_some(Ordering::Equal))
}

/// Gives `object` its state.
pub fn attach(object: &Object, state: State) {
    let sxe = Sxe { state, current: RefCell::default(), namespaces: RefCell::default() };
    object.set_internal(Rc::new(sxe));
    object.set_order(order);
    object.set_scalar(scalar);
}

/// Makes `object` stand for a whole document, which may have several elements
/// at the top: what a transformation gives.
pub fn attach_document(object: &Object, document: Node) {
    attach(object, State { node: document, kind: Kind::Node, name: None, namespace: None, is_prefix: false });
}

/// The copy of a cloned object: of the whole document for the root element,
/// else of the node.
pub fn clone_state(original: &Object, copy: &Object) {
    let Some(sxe) = of(original) else { return };
    let mut state = sxe.state.clone();
    let root = state.node.parent().is_some_and(|p| p.is_document());
    if root {
        if let Some(document) = state.node.document().copy_to(&state.node.document(), true)
            && let Some(element) = document.children().into_iter().find(|n| n.kind() == NodeType::Element)
        {
            state.node = element;
        }
    } else if let Some(node) = state.node.copy_to(&state.node.document(), true) {
        state.node = node;
    }
    attach(copy, state);
}

impl Interp {
    /// A new object of the class of `like`.
    pub(crate) fn sxe_object(&self, like: &Object, state: State) -> Result<Object> {
        let object = self.new_internal_object(&like.class_name())?;
        attach(&object, state);
        Ok(object)
    }
}

/// The node of a SimpleXML object, for `dom_import_simplexml`.
pub fn node_of(object: &Object) -> Option<Node> {
    of(object)?.state.first()
}

pub fn add_namespace(into: &mut blitz_runtime::Array, ns: &Ns) {
    let key = blitz_runtime::Key::from_bytes(ns.prefix.as_deref().unwrap_or_default());
    if !into.contains_key(&key) {
        into.set(key, Value::str(ns.href.clone()));
    }
}
