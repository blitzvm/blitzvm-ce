//! `tidyNode`: a node of a parsed document. Its properties are read when the
//! object is made; its methods ask the document.

use super::{chopped, set_property, Parsed};
use crate::builtin::{declared, Args, Builtin, Handler};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::object::Scalar;
use blitz_runtime::{Array, Key, Object, Value};
use blitz_tidy::{Document, Node, NodeInfo, Step};
use indexmap::IndexMap;
use std::rc::Rc;

/// `TidyNodeType`.
const ROOT: i64 = 0;
const DOCTYPE: i64 = 1;
const COMMENT: i64 = 2;
const TEXT: i64 = 4;
const START: i64 = 5;
const END: i64 = 6;
const START_END: i64 = 7;
const ASP: i64 = 10;
const JSTE: i64 = 11;
const PHP: i64 = 12;

struct Held {
    parsed: Rc<Parsed>,
    node: Node,
}

/// The object for a node, with objects for all below it
/// (tidy_add_node_default_properties). Every one holds its own markup, so
/// together they grow with the square of the depth and are held against
/// `memory_limit` as they are made.
pub(super) fn object(interp: &Interp, parsed: &Rc<Parsed>, node: Node) -> Result<Value> {
    // The objects still waiting for their children, the outermost first.
    let mut open: Vec<(Object, Vec<Value>)> = Vec::new();
    let mut made = Value::Null;
    parsed.document.borrow_mut().visit(node, |step| -> Result<()> {
        match step {
            Step::Enter(info) => {
                let size = info.text.len();
                open.push((without_children(interp, parsed, info)?, Vec::new()));
                interp.check_result_size(size)?;
            }
            Step::Leave => {
                let (object, children) = open.pop().expect("every node left was entered");
                let child = match children.is_empty() {
                    true => Value::Null,
                    false => Value::array(Array::from_values(children)),
                };
                set_property(&object, "child", child);
                match open.last_mut() {
                    Some((_, siblings)) => siblings.push(Value::Object(object)),
                    None => made = Value::Object(object),
                }
            }
        }
        Ok(())
    })?;
    Ok(made)
}

/// The object with every property but `child`, the last one.
fn without_children(interp: &Interp, parsed: &Rc<Parsed>, info: NodeInfo) -> Result<Object> {
    let object = interp.new_internal_object(b"tidyNode")?;
    object.set_internal(Rc::new(Held { parsed: Rc::clone(parsed), node: info.node }));
    object.set_scalar(cast);
    set_property(&object, "value", Value::str(chopped(info.text)));
    set_property(&object, "name", Value::str(info.name));
    set_property(&object, "type", Value::Int(info.kind));
    set_property(&object, "line", Value::Int(info.line));
    set_property(&object, "column", Value::Int(info.column));
    set_property(&object, "proprietary", Value::Bool(info.proprietary));
    let id = match info.kind {
        ROOT | DOCTYPE | TEXT | COMMENT => Value::Null,
        _ => Value::Int(info.tag),
    };
    set_property(&object, "id", id);
    let attributes = if info.has_attributes {
        let mut array = Array::new();
        for (name, value) in info.attributes {
            array.set(Key::from_bytes(&name), Value::str(value));
        }
        Value::array(array)
    } else {
        Value::Null
    };
    set_property(&object, "attribute", attributes);
    Ok(object)
}

/// As a number the object is 0, as a condition true.
fn cast(_: &Object, wanted: Scalar) -> Option<Value> {
    Some(match wanted {
        Scalar::Bool => Value::Bool(true),
        // Read from the text, as for the other numbers.
        Scalar::Int => return None,
        Scalar::Text => Value::str(b"0".to_vec()),
    })
}

/// The node the method is called on, if it is still there
/// (tidy_node_validate).
fn this(interp: &Interp, args: &Args) -> Result<Rc<Held>> {
    let Some(held) = args.this.as_ref().and_then(|object| object.internal::<Held>()) else {
        return Err(interp.error("tidyNode object is not initialized"));
    };
    if !held.parsed.document.borrow().holds(held.node) {
        return Err(interp.error("tidyNode object is no longer valid after its document was reparsed"));
    }
    Ok(held)
}

fn is_of(interp: &Interp, args: &Args, kinds: &[i64]) -> Result<Value> {
    let held = this(interp, args)?;
    let kind = held.parsed.document.borrow().kind(held.node);
    Ok(Value::Bool(kind.is_some_and(|kind| kinds.contains(&kind))))
}

fn related(interp: &Interp, args: &Args, step: fn(&Document, Node) -> Option<Node>) -> Result<Value> {
    let held = this(interp, args)?;
    let found = step(&held.parsed.document.borrow(), held.node);
    match found {
        Some(found) => object(interp, &held.parsed, found),
        None => Ok(Value::Null),
    }
}

fn has(interp: &Interp, args: &Args, step: fn(&Document, Node) -> Option<Node>) -> Result<Value> {
    let held = this(interp, args)?;
    let found = step(&held.parsed.document.borrow(), held.node).is_some();
    Ok(Value::Bool(found))
}

fn to_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let held = this(interp, args)?;
    let text = held.parsed.document.borrow_mut().text(held.node);
    Ok(Value::str(text.map(chopped).unwrap_or_default()))
}

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let list: [(&str, Handler); 12] = [
        ("hasChildren", |interp, args| has(interp, args, Document::first_child)),
        ("hasSiblings", |interp, args| has(interp, args, Document::next)),
        ("isComment", |interp, args| is_of(interp, args, &[COMMENT])),
        ("isHtml", |interp, args| is_of(interp, args, &[START, END, START_END])),
        ("isText", |interp, args| is_of(interp, args, &[TEXT])),
        ("isJste", |interp, args| is_of(interp, args, &[JSTE])),
        ("isAsp", |interp, args| is_of(interp, args, &[ASP])),
        ("isPhp", |interp, args| is_of(interp, args, &[PHP])),
        ("getParent", |interp, args| related(interp, args, Document::parent)),
        ("getPreviousSibling", |interp, args| related(interp, args, Document::previous)),
        ("getNextSibling", |interp, args| related(interp, args, Document::next)),
        ("__toString", to_string),
    ];
    for (name, handler) in list {
        let name = format!("tidyNode::{name}");
        table.insert(name.clone(), Rc::new(declared(&name, handler)));
    }
}
