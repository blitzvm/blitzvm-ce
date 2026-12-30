//! The object seen as a list of properties: `(array)`, `var_dump`,
//! `json_encode` and `foreach` over the values, and whether it is empty.

use super::{of, text_of, Kind, State};
use crate::control::Result;
use crate::interp::Interp;
use blitz_libxml::{Node, NodeType};
use blitz_runtime::{Array, Key, Object, Slot, Value};
use std::rc::Rc;

enum Item {
    Text(Vec<u8>),
    Element(Node),
}

#[derive(Default)]
struct View {
    attributes: Vec<(Vec<u8>, Vec<u8>)>,
    entries: Vec<(Option<Vec<u8>>, Item)>,
}

fn is_blank(node: &Node) -> bool {
    matches!(node.kind(), NodeType::Text | NodeType::CData) && node.content().iter().all(u8::is_ascii_whitespace)
}

/// An element with plain text is its text; anything else is an object.
fn item(node: &Node) -> Item {
    match node.first_child() {
        Some(child) if child.kind() == NodeType::Text && !is_blank(&child) => Item::Text(text_of(node)),
        _ => Item::Element(node.clone()),
    }
}

/// `debug` includes the attributes of a `children()` list too.
fn view(state: &State, debug: bool) -> View {
    let mut view = View::default();
    let owner = match state.kind {
        Kind::Named => state.first_selected(),
        _ => Some(state.node.clone()),
    };
    if let Some(owner) = owner
        && (debug || state.kind != Kind::Children)
    {
        for attribute in owner.attributes() {
            let named = state.kind != Kind::Attributes || state.name.as_ref().is_none_or(|n| attribute.name() == *n);
            if named && state.matches(&attribute) {
                view.attributes.push((attribute.name(), text_of(&attribute)));
            }
        }
    }
    let Some(node) = state.first() else { return view };
    if state.kind == Kind::Attributes {
        return view;
    }
    if node.kind() == NodeType::Attribute {
        view.entries.push((None, Item::Text(text_of(&node))));
        return view;
    }
    // A name that matches one element shows what that element holds; several
    // are listed.
    let mut listed = false;
    let start = match state.kind {
        Kind::Children => Some(node),
        _ => {
            let single = state.kind == Kind::Node
                || node.parent().is_none_or(|p| p.first_child() == p.last_child())
                || node.next_sibling().is_none()
                || node.first_child().is_none_or(|c| c.next_sibling().is_some() || c.first_child().is_some());
            match single {
                true => node.first_child(),
                false => {
                    listed = true;
                    state.first_selected()
                }
            }
        }
    };
    let mut next = start;
    while let Some(node) = next {
        // An entity declaration is followed by the rest of the DTD.
        next = match listed {
            _ if node.kind() == NodeType::EntityDecl => None,
            true => state.next_from(node.next_sibling()),
            false => node.next_sibling(),
        };
        let alone = node.first_child().is_none() && node.previous_sibling().is_none() && node.next_sibling().is_none();
        if node.kind() == NodeType::Text {
            if alone && !is_blank(&node) {
                view.entries.push((None, Item::Text(node.content())));
            }
            continue;
        }
        // Comments and processing instructions are listed under their names.
        if node.kind() == NodeType::CData || node.kind() == NodeType::Element && !state.matches(&node) {
            continue;
        }
        let name = (!listed).then(|| node.name());
        view.entries.push((name, item(&node)));
    }
    view
}

pub(super) fn is_empty(state: &State) -> bool {
    let owner = match state.kind {
        Kind::Named => state.first_selected(),
        _ => Some(state.node.clone()),
    };
    if let Some(owner) = owner {
        let named = |a: &Node| state.kind != Kind::Attributes || state.name.as_ref().is_none_or(|n| a.name() == *n);
        if owner.attributes().iter().any(|a| named(a) && state.matches(a)) {
            return false;
        }
    }
    let Some(node) = state.first() else { return true };
    if state.kind == Kind::Attributes {
        return true;
    }
    if node.kind() == NodeType::Attribute {
        return false;
    }
    view(state, false).entries.is_empty()
}

/// The array form of the object.
pub fn properties(interp: &Interp, object: &Object, debug: bool) -> Result<Option<Array>> {
    let Some(sxe) = of(object) else {
        super::check_initialized(interp, object)?;
        return Ok(None);
    };
    let view = view(&sxe.state, debug);
    let mut out = Array::new();
    if !view.attributes.is_empty() {
        let mut attributes = Array::new();
        for (name, value) in view.attributes {
            attributes.set(Key::from_bytes(&name), Value::str(value));
        }
        out.set_str("@attributes", Value::array(attributes));
    }
    // The names that have become lists.
    let mut lists: Vec<Vec<u8>> = Vec::new();
    let shown = view.entries.len();
    for (name, item) in view.entries {
        let value = match item {
            Item::Text(text) => Value::str(text),
            Item::Element(node) => {
                let state = sxe.state.derive(node, Kind::Node, None);
                Value::Object(interp.sxe_object(object, state)?)
            }
        };
        let Some(name) = name else {
            out.push(value);
            continue;
        };
        let key = Key::from_bytes(&name);
        // A list grows in place: a copy of it held here would be copied whole.
        if lists.contains(&name) {
            if let Some(Slot::Value(Value::Array(list))) = out.get_slot_mut(&key) {
                Rc::make_mut(list).push(value);
            }
        } else if let Some(first) = out.get(&key) {
            out.set(key, Value::array(Array::from_values([first, value])));
            lists.push(name);
        } else {
            out.set(key, value);
        }
    }
    interp.check_growth(shown * size_of::<Value>())?;
    Ok(Some(out))
}
