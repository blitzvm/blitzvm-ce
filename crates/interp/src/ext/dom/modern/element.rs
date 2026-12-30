//! Attributes of `Dom\Element`, its collections and its `TokenList`.
//!
//! Follows `ext/dom/element.c` and `ext/dom/token_list.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{folds_case, is_html_element, is_modern, namespace_of, raise, validate_and_extract};
use crate::builtin::Args;
use crate::control::Result;
use crate::ext::dom::collections::{List, NsFilter};
use crate::ext::dom::{
    arg_node, qualified_name, this_node, this_object, wrap, wrap_option, DomError, Methods, XMLNS_NAMESPACE,
};
use crate::interp::Interp;
use blitz_libxml::{valid_name, Node, NodeType};
use blitz_runtime::{Array, Key, Value};
use std::rc::Rc;

/// What a `Dom\TokenList` object looks at: the classes of an element.
pub struct Tokens(pub Node);

pub(super) fn methods(table: &mut Methods) {
    let element: &[&str] = &["Dom\\Element"];
    table.add(element, "hasAttributes", has_attributes);
    table.add(element, "getAttributeNames", get_attribute_names);
    table.add(element, "getAttribute", get_attribute);
    table.add(element, "getAttributeNS", get_attribute_ns);
    table.add(element, "setAttribute", set_attribute);
    table.add(element, "setAttributeNS", set_attribute_ns);
    table.add(element, "removeAttribute", remove_attribute);
    table.add(element, "removeAttributeNS", remove_attribute_ns);
    table.add(element, "toggleAttribute", toggle_attribute);
    table.add(element, "hasAttribute", has_attribute);
    table.add(element, "hasAttributeNS", has_attribute_ns);
    table.add(element, "getAttributeNode", get_attribute_node);
    table.add(element, "getAttributeNodeNS", get_attribute_node_ns);
    table.add(element, "setAttributeNode", set_attribute_node);
    table.add(element, "setAttributeNodeNS", set_attribute_node);
    table.add(element, "removeAttributeNode", remove_attribute_node);
    let rooted: &[&str] = &["Dom\\Element", "Dom\\Document"];
    table.add(rooted, "getElementsByTagName", by_tag_name);
    table.add(rooted, "getElementsByTagNameNS", by_tag_name_ns);
    table.add(rooted, "getElementsByClassName", by_class_name);
    let map: &[&str] = &["Dom\\NamedNodeMap"];
    table.add(map, "getNamedItem", get_named_item);
    table.add(map, "getNamedItemNS", get_named_item_ns);
    table.add(&["Dom\\HTMLCollection"], "namedItem", named_item);
    let tokens: &[&str] = &["Dom\\TokenList"];
    table.add(tokens, "__read", tokens_read_method);
    table.add(tokens, "__write", tokens_write);
    table.add(tokens, "item", tokens_item);
    table.add(tokens, "contains", tokens_contains);
    table.add(tokens, "add", tokens_add);
    table.add(tokens, "remove", tokens_remove);
    table.add(tokens, "toggle", tokens_toggle);
    table.add(tokens, "replace", tokens_replace);
    table.add(tokens, "supports", tokens_supports);
    table.add(tokens, "count", tokens_count);
}

/// The name an attribute is looked for by.
fn folded(element: &Node, name: &[u8]) -> Vec<u8> {
    if folds_case(element) {
        name.to_ascii_lowercase()
    } else {
        name.to_vec()
    }
}

/// The first attribute written as `name`.
pub fn attribute_by_name(element: &Node, name: &[u8]) -> Option<Node> {
    let name = folded(element, name);
    element.attributes().into_iter().find(|a| qualified_name(a) == name)
}

pub fn attribute_by_ns(element: &Node, namespace: &[u8], local: &[u8]) -> Option<Node> {
    element.attributes().into_iter().find(|a| a.name() == local && namespace_of(a) == namespace)
}

fn uri(args: &Args) -> Vec<u8> {
    args.non_null(0).map_or_else(Vec::new, |_| args.str(0).to_vec())
}

fn has_attributes(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(!this_node(interp, args)?.attributes().is_empty()))
}

fn get_attribute_names(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let names = element.attributes().iter().map(|a| Value::str(qualified_name(a))).collect::<Vec<_>>();
    Ok(Value::array(Array::from_values(names)))
}

fn get_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let found = attribute_by_name(&element, &args.str(0));
    Ok(found.map_or(Value::Null, |a| Value::str(a.content())))
}

fn get_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let found = attribute_by_ns(&element, &uri(args), &args.str(1));
    Ok(found.map_or(Value::Null, |a| Value::str(a.content())))
}

fn get_attribute_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let found = attribute_by_name(&element, &args.str(0));
    wrap_option(interp, found)
}

fn get_attribute_node_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let found = attribute_by_ns(&element, &uri(args), &args.str(1));
    wrap_option(interp, found)
}

fn has_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    Ok(Value::Bool(attribute_by_name(&element, &args.str(0)).is_some()))
}

fn has_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    Ok(Value::Bool(attribute_by_ns(&element, &uri(args), &args.str(1)).is_some()))
}

/// Adds an attribute in no namespace.
fn append_attribute(element: &Node, name: &[u8], value: &[u8]) {
    let attribute = element.document().new_attribute(name, value);
    element.add_attribute(&attribute);
    super::register_id(element, &attribute);
}

fn checked_name(interp: &Interp, name: &[u8]) -> Result<()> {
    if valid_name(name) {
        Ok(())
    } else {
        Err(crate::ext::dom::exception(interp, DomError::InvalidCharacter))
    }
}

fn set_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let (name, value) = (args.str(0), args.str(1));
    checked_name(interp, &name)?;
    match attribute_by_name(&element, &name) {
        Some(attribute) => attribute.set_children_text(&value),
        None => append_attribute(&element, &folded(&element, &name), &value),
    }
    Ok(Value::Null)
}

fn set_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let namespace = uri(args);
    let (name, value) = (args.str(1), args.str(2));
    let (prefix, local) = validate_and_extract(interp, &namespace, &name)?;
    match attribute_by_ns(&element, &namespace, local) {
        Some(attribute) => {
            attribute.set_children_text(&value);
            // PHP also takes over the new prefix.
            if !namespace.is_empty() {
                attribute.set_ns_kept(prefix, &namespace);
            }
        }
        None => {
            let attribute = element.document().new_attribute(local, &value);
            if !namespace.is_empty() {
                attribute.set_ns_kept(prefix, &namespace);
            }
            element.add_attribute(&attribute);
            super::register_id(&element, &attribute);
        }
    }
    Ok(Value::Null)
}

fn remove_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    if let Some(attribute) = attribute_by_name(&element, &args.str(0)) {
        crate::ext::dom::drop_attribute(&attribute);
    }
    Ok(Value::Null)
}

fn remove_attribute_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    if let Some(attribute) = attribute_by_ns(&element, &uri(args), &args.str(1)) {
        crate::ext::dom::drop_attribute(&attribute);
    }
    Ok(Value::Null)
}

fn toggle_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let name = args.str(0);
    checked_name(interp, &name)?;
    let force = args.non_null(1).map(|_| args.bool(1));
    Ok(Value::Bool(match attribute_by_name(&element, &name) {
        None if force != Some(false) => {
            append_attribute(&element, &folded(&element, &name), b"");
            true
        }
        None => false,
        Some(attribute) if force != Some(true) => {
            attribute.unlink();
            false
        }
        Some(_) => true,
    }))
}

fn set_attribute_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let attribute = arg_node(interp, args, 0)?;
    if attribute.parent().is_some_and(|p| p != element) {
        return Err(crate::ext::dom::exception(interp, DomError::InuseAttribute));
    }
    // One of another document is adopted.
    if !attribute.same_document(&element) {
        attribute.move_to(&element.document());
    }
    let old = attribute_by_ns(&element, &namespace_of(&attribute), &attribute.name());
    if old.as_ref() == Some(&attribute) {
        return Ok(Value::Null);
    }
    if let Some(old) = &old {
        old.unlink();
    }
    element.add_attribute(&attribute);
    super::register_id(&element, &attribute);
    wrap_option(interp, old)
}

fn remove_attribute_node(interp: &Interp, args: &mut Args) -> Result<Value> {
    let element = this_node(interp, args)?;
    let attribute = arg_node(interp, args, 0)?;
    if attribute.parent().as_ref() != Some(&element) {
        return Err(crate::ext::dom::exception(interp, DomError::NotFound));
    }
    attribute.unlink();
    wrap(interp, &attribute)
}

fn collection(interp: &Interp, root: Node, uri: NsFilter, local: Vec<u8>) -> Result<Value> {
    let list = List::tagged(interp, &root, uri, local)?;
    List::object_as(interp, list, b"Dom\\HTMLCollection")
}

fn by_tag_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let root = this_node(interp, args)?;
    let name = args.str(0).to_vec();
    collection(interp, root, NsFilter::Html, name)
}

fn by_tag_name_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let root = this_node(interp, args)?;
    let namespace = uri(args);
    let filter = if namespace == b"*" { NsFilter::Any } else { NsFilter::Uri(namespace) };
    collection(interp, root, filter, args.str(1).to_vec())
}

fn by_class_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let root = this_node(interp, args)?;
    let names = split_tokens(&args.str(0));
    collection(interp, root, NsFilter::Classes(names), Vec::new())
}

fn list_of(interp: &Interp, args: &Args) -> Result<Rc<List>> {
    let object = this_object(interp, args)?;
    object.internal::<List>().ok_or_else(|| interp.error("Couldn't fetch node list"))
}

fn get_named_item(interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = list_of(interp, args)?;
    let found = match &*list {
        List::Attributes(element) => attribute_by_name(element, &args.str(0)),
        _ => None,
    };
    wrap_option(interp, found)
}

fn get_named_item_ns(interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = list_of(interp, args)?;
    let found = match &*list {
        List::Attributes(element) => attribute_by_ns(element, &uri(args), &args.str(1)),
        _ => None,
    };
    wrap_option(interp, found)
}

/// The first element whose ID, or for HTML whose `name`, is `key`.
pub fn find_named(list: &List, key: &[u8]) -> Option<Node> {
    if key.is_empty() {
        return None;
    }
    let nodes = list.nodes();
    let named = nodes.iter().find(|element| {
        super::properties::plain_attribute(element, b"id").as_deref() == Some(key)
            || is_html_element(element)
                && super::properties::plain_attribute(element, b"name").as_deref() == Some(key)
    });
    named.cloned()
}

fn named_item(interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = list_of(interp, args)?;
    wrap_option(interp, find_named(&list, &args.str(0)))
}

/// The words between ASCII white space, each once.
pub fn split_tokens(text: &[u8]) -> Vec<Vec<u8>> {
    let mut tokens: Vec<Vec<u8>> = Vec::new();
    for word in text.split(|b| b.is_ascii_whitespace()).filter(|w| !w.is_empty()) {
        if !tokens.iter().any(|t| t == word) {
            tokens.push(word.to_vec());
        }
    }
    tokens
}

/// The `class` attribute in no namespace, if there is one.
fn class_value(element: &Node) -> Option<Vec<u8>> {
    super::properties::plain_attribute(element, b"class")
}

fn tokens(element: &Node) -> Vec<Vec<u8>> {
    split_tokens(&class_value(element).unwrap_or_default())
}

/// Writes the tokens back, unless there is neither an attribute nor a token.
fn store(element: &Node, tokens: &[Vec<u8>]) {
    if tokens.is_empty() && class_value(element).is_none() {
        return;
    }
    let value = tokens.join(&b' ');
    match element.attributes().into_iter().find(|a| a.ns().is_none() && a.name() == b"class") {
        Some(attribute) => attribute.set_children_text(&value),
        None => append_attribute(element, b"class", &value),
    }
}

pub fn tokens_read(list: &Tokens, name: &str) -> Value {
    match name {
        "length" => Value::Int(tokens(&list.0).len() as i64),
        _ => Value::str(class_value(&list.0).unwrap_or_default()),
    }
}

fn this_tokens(interp: &Interp, args: &Args) -> Result<Rc<Tokens>> {
    let object = this_object(interp, args)?;
    object.internal::<Tokens>().ok_or_else(|| interp.error("Couldn't fetch Dom\\TokenList"))
}

fn tokens_read_method(interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = this_tokens(interp, args)?;
    Ok(tokens_read(&list, &String::from_utf8_lossy(&args.str(0))))
}

fn tokens_write(interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = this_tokens(interp, args)?;
    let value = args.str(1);
    if value.contains(&0) {
        return Err(interp.value_error("Value must not contain any null bytes"));
    }
    match list.0.attributes().into_iter().find(|a| a.ns().is_none() && a.name() == b"class") {
        Some(attribute) => attribute.set_children_text(&value),
        None => append_attribute(&list.0, b"class", &value),
    }
    Ok(Value::Null)
}

/// `$tokens[$key]`
pub fn token_at(interp: &Interp, list: &Tokens, key: &Value) -> Result<Value> {
    let index = match key {
        Value::Resource(_) => match interp.array_key(key)? {
            Key::Int(index) => index,
            Key::Str(_) => return Ok(Value::Null),
        },
        _ => interp.int_operand(key)?,
    };
    let found = usize::try_from(index).ok().and_then(|i| tokens(&list.0).into_iter().nth(i));
    Ok(found.map_or(Value::Null, Value::str))
}

fn tokens_item(interp: &Interp, args: &mut Args) -> Result<Value> {
    let all = tokens(&this_tokens(interp, args)?.0);
    let found = usize::try_from(args.int(0)).ok().and_then(|i| all.into_iter().nth(i));
    Ok(found.map_or(Value::Null, Value::str))
}

fn tokens_count(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(tokens(&this_tokens(interp, args)?.0).len() as i64))
}

fn tokens_contains(interp: &Interp, args: &mut Args) -> Result<Value> {
    let all = tokens(&this_tokens(interp, args)?.0);
    let token = args.str(0);
    if token.contains(&0) {
        let function = &args.function.name;
        return Err(interp.value_error(format!("{function}(): Argument #1 ($token) must not contain any null bytes")));
    }
    Ok(Value::Bool(all.iter().any(|t| t == &*token)))
}

/// A token given to a method that changes the list.
fn checked_token(interp: &Interp, args: &Args, index: usize, name: &str, token: &[u8]) -> Result<()> {
    let function = &args.function.name;
    if token.contains(&0) {
        let which = index + 1;
        return Err(interp.value_error(format!("{function}(): Argument #{which}{name} must not contain any null bytes")));
    }
    if token.is_empty() {
        return Err(raise(interp, DomError::Syntax, "The empty string is not a valid token"));
    }
    if token.iter().any(u8::is_ascii_whitespace) {
        let message = "The token must not contain any ASCII whitespace";
        return Err(raise(interp, DomError::InvalidCharacter, message));
    }
    Ok(())
}

/// The strings given to `add` or `remove`, all checked first.
fn given_tokens(interp: &Interp, args: &Args) -> Result<Vec<Vec<u8>>> {
    let mut given = Vec::new();
    for (index, value) in args.rest(0).into_iter().enumerate() {
        let Value::String(token) = value else {
            return Err(interp.type_error(format!(
                "{}(): Argument #{} must be of type string, {} given",
                args.function.name,
                index + 1,
                value.type_name()
            )));
        };
        checked_token(interp, args, index, "", &token)?;
        given.push(token.to_vec());
    }
    Ok(given)
}

fn tokens_add(interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = this_tokens(interp, args)?;
    let given = given_tokens(interp, args)?;
    let mut all = tokens(&list.0);
    for token in given {
        if !all.contains(&token) {
            all.push(token);
        }
    }
    store(&list.0, &all);
    Ok(Value::Null)
}

fn tokens_remove(interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = this_tokens(interp, args)?;
    let given = given_tokens(interp, args)?;
    let mut all = tokens(&list.0);
    all.retain(|t| !given.contains(t));
    store(&list.0, &all);
    Ok(Value::Null)
}

fn tokens_toggle(interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = this_tokens(interp, args)?;
    let token = args.str(0).to_vec();
    checked_token(interp, args, 0, " ($token)", &token)?;
    let force = args.non_null(1).map(|_| args.bool(1));
    let mut all = tokens(&list.0);
    let present = all.contains(&token);
    let wanted = force.unwrap_or(!present);
    if wanted != present {
        if wanted {
            all.push(token);
        } else {
            all.retain(|t| *t != token);
        }
        store(&list.0, &all);
    }
    Ok(Value::Bool(wanted))
}

fn tokens_replace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let list = this_tokens(interp, args)?;
    let (token, new) = (args.str(0).to_vec(), args.str(1).to_vec());
    checked_token(interp, args, 0, " ($token)", &token)?;
    checked_token(interp, args, 1, " ($newToken)", &new)?;
    let mut all = tokens(&list.0);
    let Some(at) = all.iter().position(|t| *t == token) else { return Ok(Value::Bool(false)) };
    // The first of the two keeps its place.
    match all.iter().position(|t| *t == new) {
        Some(other) if other != at => {
            all[at.min(other)] = new;
            all.remove(at.max(other));
        }
        _ => all[at] = new,
    }
    store(&list.0, &all);
    Ok(Value::Bool(true))
}

fn tokens_supports(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Err(interp.type_error("Attribute \"class\" does not define any supported tokens"))
}

pub fn has_class(element: &Node, names: &[Vec<u8>]) -> bool {
    if names.is_empty() || element.kind() != NodeType::Element {
        return false;
    }
    let has = tokens(element);
    // In quirks mode classes are without regard to case.
    let quirks = super::settings(element).quirks.get();
    names.iter().all(|n| if quirks { has.iter().any(|h| h.eq_ignore_ascii_case(n)) } else { has.contains(n) })
}

pub fn is_namespace_declaration(attribute: &Node) -> bool {
    is_modern(attribute) && namespace_of(attribute) == XMLNS_NAMESPACE
}
