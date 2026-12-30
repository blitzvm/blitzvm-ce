//! `$element->name` and `$element[...]`: reading, writing, testing and
//! removing.

use super::{of, text, Kind, State, Sxe};
use crate::control::Result;
use crate::interp::Interp;
use blitz_libxml::{Node, NodeType};
use blitz_runtime::{Object, Value};
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq)]
pub enum Fetch {
    Read,
    /// To change what is inside: a missing last element is made.
    Write,
    /// For `??` and nested `isset`: only what exists.
    Quiet,
}

/// What stands between the brackets or after the arrow.
enum Member {
    Position(i64),
    Name(Vec<u8>),
}

fn state_of(interp: &Interp, object: &Object) -> Result<Rc<Sxe>> {
    of(object).ok_or_else(|| interp.error("SimpleXMLElement is not properly initialized"))
}

fn member(interp: &Interp, key: &Value) -> Result<Member> {
    Ok(match key {
        Value::Int(i) => Member::Position(*i),
        other => Member::Name(interp.to_string(other)?.to_vec()),
    })
}

/// The element `offset` of those the object selects, or how many there are.
fn element_at(state: &State, offset: i64) -> std::result::Result<Node, i64> {
    if state.kind == Kind::Node {
        return match offset {
            0 => Ok(state.node.clone()),
            _ => Err(0),
        };
    }
    let mut count = 0;
    let mut node = state.first_selected();
    while let Some(found) = node {
        if offset >= 0 && count == offset {
            return Ok(found);
        }
        count += 1;
        node = state.next_from(found.next_sibling());
    }
    Err(count)
}

fn element_named(state: &State, parent: &Node, name: &[u8]) -> Option<Node> {
    parent.children().into_iter().find(|c| c.kind() == NodeType::Element && c.name() == name && state.matches(c))
}

/// The attribute that `member` picks out of `owner`.
fn attribute(state: &State, owner: &Node, member: &Member) -> Option<Node> {
    let mut found = owner.attributes().into_iter().filter(|a| {
        let listed = state.kind != Kind::Attributes || state.name.as_ref().is_none_or(|n| a.name() == *n);
        listed && state.matches(a)
    });
    match member {
        Member::Position(position) => found.nth(usize::try_from(*position).ok()?),
        Member::Name(name) => found.find(|a| a.name() == *name),
    }
}

/// The element whose attributes `[name]` reads.
fn attribute_owner(state: &State) -> Option<Node> {
    match state.kind {
        Kind::Attributes => Some(state.node.clone()),
        _ => state.first(),
    }
}

/// A new last child of `parent` with text content, in the namespace given or
/// that of the parent.
fn append_element(parent: &Node, like: Option<&Node>, name: &[u8], content: &[u8]) -> Node {
    let element = parent.document().new_element(name);
    parent.insert(&element, None);
    if let Some(ns) = like.unwrap_or(parent).ns()
        && !element.use_ns_of(parent, ns.prefix.as_deref(), &ns.href)
    {
        element.set_ns_kept(ns.prefix.as_deref(), &ns.href);
    }
    if !content.is_empty() {
        element.set_children_text(content);
    }
    element
}

fn wrap(interp: &Interp, object: &Object, state: State) -> Result<Value> {
    Ok(Value::Object(interp.sxe_object(object, state)?))
}

fn node_value(interp: &Interp, object: &Object, sxe: &Sxe, node: Node) -> Result<Value> {
    wrap(interp, object, sxe.state.derive(node, Kind::Node, None))
}

pub fn property_read(interp: &Interp, object: &Object, name: &[u8], fetch: Fetch) -> Result<Value> {
    let sxe = state_of(interp, object)?;
    let state = &sxe.state;
    if state.kind == Kind::Attributes {
        return match attribute(state, &state.node, &Member::Name(name.to_vec())) {
            Some(found) => node_value(interp, object, &sxe, found),
            None => Ok(Value::Null),
        };
    }
    let Some(node) = (match state.kind {
        Kind::Children => Some(state.node.clone()),
        _ => state.first(),
    }) else {
        return Ok(Value::Null);
    };
    if fetch == Fetch::Quiet && element_named(state, &node, name).is_none() {
        return Ok(Value::Null);
    }
    wrap(interp, object, state.derive(node, Kind::Named, Some(name.to_vec())))
}

/// `$element[$key]`; no key is `$element[]`.
pub fn dimension_read(interp: &Interp, object: &Object, key: Option<&Value>, fetch: Fetch) -> Result<Value> {
    let sxe = state_of(interp, object)?;
    let state = &sxe.state;
    let key = key.map(|k| member(interp, k)).transpose()?;
    match key {
        None if state.kind == Kind::Attributes => Err(interp.error("Cannot create unnamed attribute")),
        None | Some(Member::Position(_)) if state.kind != Kind::Attributes => {
            let position = match key {
                Some(Member::Position(position)) => Some(position),
                _ => None,
            };
            if position.is_none() && state.kind == Kind::Node && state.node.parent().is_some_and(|p| p.is_document()) {
                return Err(interp.error("Cannot create unnamed attribute"));
            }
            let found = match position {
                Some(position) => element_at(state, position),
                // `[]` of a single element is the element.
                None if state.kind == Kind::Node => Ok(state.node.clone()),
                None => Err(0),
            };
            match found {
                Ok(node) => node_value(interp, object, &sxe, node),
                Err(count) if fetch == Fetch::Write => {
                    // `[]` and the position one past the end make an element.
                    let Some(first) = state.first() else { return Ok(Value::Null) };
                    let count = if position.is_none() { state.count() } else { count };
                    if let Some(position) = position
                        && (position < 0 || count < position)
                    {
                        let name = String::from_utf8_lossy(&first.name()).into_owned();
                        interp.warning(format!(
                            "main(): Cannot add element {name} number {position} when only {count} such elements exist"
                        ))?;
                    }
                    match first.parent() {
                        Some(parent) if position.is_none_or(|p| p >= 0) && state.kind != Kind::Node => {
                            let node = append_element(&parent, Some(&first), &first.name(), b"");
                            node_value(interp, object, &sxe, node)
                        }
                        _ => {
                            interp.notice(format!(
                                "Indirect modification of overloaded element of {} has no effect",
                                String::from_utf8_lossy(&object.class_name())
                            ))?;
                            Ok(Value::Null)
                        }
                    }
                }
                Err(_) => Ok(Value::Null),
            }
        }
        Some(member) => {
            let found = attribute_owner(state).and_then(|owner| attribute(state, &owner, &member));
            match found {
                Some(found) => node_value(interp, object, &sxe, found),
                None => Ok(Value::Null),
            }
        }
        None => Ok(Value::Null),
    }
}

/// The text written for `value`.
fn written(interp: &Interp, value: &Value, what: &str) -> Result<Vec<u8>> {
    match value {
        Value::Object(o) => match of(o) {
            Some(sxe) => Ok(text(&sxe.state).unwrap_or_default()),
            None => Err(interp.type_error(format!(
                "It's not possible to assign a complex type to {what}, {} given",
                value.type_name()
            ))),
        },
        Value::Array(_) | Value::Resource(_) => Err(interp.type_error(format!(
            "It's not possible to assign a complex type to {what}, {} given",
            value.type_name()
        ))),
        other => Ok(interp.to_string(other)?.to_vec()),
    }
}

fn trim(name: Vec<u8>) -> Vec<u8> {
    let blank = |b: &u8| matches!(b, b' ' | b'\t' | b'\n' | b'\r' | b'\0' | 0x0B);
    let start = name.iter().position(|b| !blank(b)).unwrap_or(name.len());
    let end = name.iter().rposition(|b| !blank(b)).map_or(start, |i| i + 1);
    name[start..end].to_vec()
}

pub fn property_write(interp: &Interp, object: &Object, name: &[u8], value: &Value) -> Result<()> {
    write_named(interp, object, name, value).map(drop)
}

/// Writes `$element->name`; the element written to, if it is one.
fn write_named(interp: &Interp, object: &Object, name: &[u8], value: &Value) -> Result<Option<Node>> {
    let sxe = match state_of(interp, object) {
        Ok(sxe) => sxe,
        // A value that no property could hold is refused too, with the
        // first error as the previous one.
        Err(first) => {
            return Err(match written(interp, value, "properties") {
                Ok(_) => first,
                Err(second) => interp.thrown_on_the_way(first, Err(second)),
            });
        }
    };
    if sxe.state.kind == Kind::Attributes {
        set_attribute(interp, &sxe.state, Member::Name(trim(name.to_vec())), value)?;
        return Ok(None);
    }
    let name = trim(name.to_vec());
    if name.is_empty() {
        return Err(interp.value_error("Cannot create element with an empty name"));
    }
    let content = written(interp, value, "properties")?;
    let state = &sxe.state;
    let parent = match state.kind {
        Kind::Children => Some(state.node.clone()),
        _ => state.first(),
    };
    let Some(parent) = parent else { return Ok(None) };
    let mut found: Vec<Node> = parent
        .children()
        .into_iter()
        .filter(|c| c.kind() == NodeType::Element && c.name() == name && state.matches(c))
        .collect();
    match found.len() {
        0 => Ok(Some(append_element(&parent, None, &name, &content))),
        1 => {
            let node = found.remove(0);
            node.set_children_text(&content);
            Ok(Some(node))
        }
        _ => {
            interp.warning("main(): Cannot assign to an array of nodes (duplicate subnodes or attr detected)")?;
            Ok(None)
        }
    }
}

fn set_attribute(interp: &Interp, state: &State, member: Member, value: &Value) -> Result<()> {
    if matches!(&member, Member::Name(name) if name.is_empty()) {
        return Err(interp.value_error("Cannot create attribute with an empty name"));
    }
    let content = written(interp, value, "attributes")?;
    let owner = match attribute_owner(state) {
        Some(owner) => owner,
        // `$element->new['name'] = ...` makes the element.
        None if state.kind == Kind::Named => {
            let name = state.name.clone().unwrap_or_default();
            append_element(&state.node, None, &name, b"")
        }
        None => return Ok(()),
    };
    match (attribute(state, &owner, &member), member) {
        (Some(found), _) => found.set_children_text(&content),
        (None, Member::Name(name)) => {
            owner.add_attribute(&owner.document().new_attribute(&name, &content));
        }
        (None, Member::Position(position)) => {
            // No attribute is counted on the way to a negative position.
            let count = owner.attributes().into_iter().filter(|a| state.matches(a)).count();
            let count = if position < 0 { 0 } else { count };
            interp.warning(format!(
                "main(): Cannot change attribute number {position} when only {count} attributes exist"
            ))?;
        }
    }
    Ok(())
}

pub fn dimension_write(interp: &Interp, object: &Object, key: Option<&Value>, value: &Value) -> Result<()> {
    let sxe = state_of(interp, object)?;
    let state = &sxe.state;
    let member = match key.map(|k| member(interp, k)).transpose()? {
        None if state.kind == Kind::Attributes => return Err(interp.error("Cannot append to an attribute list")),
        Some(Member::Name(name)) => return set_attribute(interp, state, Member::Name(trim(name)), value),
        Some(position) if state.kind == Kind::Attributes => return set_attribute(interp, state, position, value),
        member => member,
    };
    let position = match member {
        Some(Member::Position(position)) => Some(position),
        _ => None,
    };
    if position.is_none() && state.kind == Kind::Node && state.node.parent().is_some_and(|p| p.is_document()) {
        return Err(interp.value_error("Cannot append to an attribute list"));
    }
    let content = written(interp, value, "properties")?;
    let first = match state.kind {
        Kind::Children => Some(state.node.clone()),
        _ => state.first(),
    };
    let Some(first) = first else {
        // Writing to a name that has no element yet makes one.
        if let (Kind::Named, Some(name)) = (state.kind, &state.name) {
            append_element(&state.node, None, name, &content);
        }
        return Ok(());
    };
    if first.kind() == NodeType::Attribute {
        return Err(interp.error("Cannot create duplicate attribute"));
    }
    if state.kind == Kind::Node {
        // `[]` and `[0]` of a single element are the element.
        match position {
            None | Some(0) => first.set_children_text(&content),
            Some(position) => interp.warning(format!(
                "main(): Cannot add element {} number {position} when only 0 such elements exist",
                String::from_utf8_lossy(&first.name())
            ))?,
        }
        return Ok(());
    }
    let count = match position.map(|p| element_at(state, p)) {
        Some(Ok(node)) => {
            node.set_children_text(&content);
            return Ok(());
        }
        Some(Err(count)) => count,
        None => 0,
    };
    // `children()` itself has no name to add an element with.
    let Some(model) = state.first_selected() else { return Ok(()) };
    let Some(parent) = model.parent() else { return Ok(()) };
    if let Some(position) = position {
        if position < 0 || count < position {
            let name = String::from_utf8_lossy(&model.name()).into_owned();
            interp.warning(format!(
                "main(): Cannot add element {name} number {position} when only {count} such elements exist"
            ))?;
        }
        if position < 0 {
            return Ok(());
        }
    }
    append_element(&parent, Some(&model), &model.name(), &content);
    Ok(())
}

/// The element of `$element->name` that is about to be changed inside: the
/// existing one, or a new empty one.
pub fn modify_property(interp: &Interp, object: &Object, name: &[u8]) -> Result<Value> {
    let sxe = state_of(interp, object)?;
    let state = &sxe.state;
    let parent = match state.kind {
        Kind::Attributes => None,
        Kind::Children => Some(state.node.clone()),
        _ => state.first(),
    };
    if let Some(parent) = &parent
        && element_named(state, parent, name).is_none()
    {
        // The new element is the one changed, even where its name would not
        // find it: one made inside a prefixed element gets the prefix.
        if let Some(node) = write_named(interp, object, name, &Value::from(""))? {
            return node_value(interp, object, &sxe, node);
        }
    }
    property_read(interp, object, name, Fetch::Write)
}

/// The node that `isset` and `empty` ask about.
fn find(state: &State, member: &Member, is_property: bool) -> Option<Node> {
    let by_attribute = match member {
        Member::Position(_) => state.kind == Kind::Attributes,
        Member::Name(_) => !is_property || state.kind == Kind::Attributes,
    };
    if by_attribute {
        return attribute_owner(state).and_then(|owner| attribute(state, &owner, member));
    }
    let parent = match state.kind {
        Kind::Children => state.node.clone(),
        _ => state.first()?,
    };
    match member {
        Member::Position(position) => element_at(state, *position).ok(),
        Member::Name(name) => element_named(state, &parent, name),
    }
}

/// Whether a node counts as empty: no content, or only "0".
fn is_blank_value(node: &Node) -> bool {
    match node.first_child() {
        None => true,
        Some(child) => {
            child.next_sibling().is_none()
                && child.kind() == NodeType::Text
                && matches!(child.content().as_slice(), b"" | b"0")
        }
    }
}

fn exists(interp: &Interp, object: &Object, key: &Value, check_empty: bool, is_property: bool) -> Result<bool> {
    let sxe = state_of(interp, object)?;
    let member = member(interp, key)?;
    Ok(find(&sxe.state, &member, is_property).is_some_and(|node| !check_empty || !is_blank_value(&node)))
}

pub fn property_exists(interp: &Interp, object: &Object, name: &[u8], check_empty: bool) -> Result<bool> {
    exists(interp, object, &Value::str(name), check_empty, true)
}

pub fn dimension_exists(interp: &Interp, object: &Object, key: &Value, check_empty: bool) -> Result<bool> {
    exists(interp, object, key, check_empty, false)
}

fn remove(interp: &Interp, object: &Object, key: &Value, is_property: bool) -> Result<()> {
    let sxe = state_of(interp, object)?;
    let state = &sxe.state;
    match member(interp, key)? {
        // Every child of the name goes.
        Member::Name(name) if is_property && state.kind != Kind::Attributes => {
            let parent = match state.kind {
                Kind::Children => Some(state.node.clone()),
                _ => state.first(),
            };
            while let Some(node) = parent.as_ref().and_then(|p| element_named(state, p, &name)) {
                node.unlink();
            }
        }
        member => {
            if let Some(node) = find(state, &member, is_property) {
                node.unlink();
            }
        }
    }
    Ok(())
}

pub fn property_unset(interp: &Interp, object: &Object, name: &[u8]) -> Result<()> {
    remove(interp, object, &Value::str(name), true)
}

pub fn dimension_unset(interp: &Interp, object: &Object, key: &Value) -> Result<()> {
    remove(interp, object, key, false)
}
