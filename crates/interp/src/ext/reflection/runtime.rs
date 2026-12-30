//! The data behind a reflector object, and reflection on values that only
//! exist while the script runs: constants, references and generators.

use super::code;
use super::{record, string_or_false, Register};
use crate::fiber::Fiber;
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Key, Value};
use std::rc::Rc;

pub(super) fn register(add: &mut Register) {
    add("set_state", "object:object:;state:array:", 2, set_state);
    add("state", "object:object:", 1, state);
    add("set_name", "object:object:;name:string:", 2, set_name);
    add("set_class", "object:object:;class:string:", 2, set_class);
    add("global_constant", "name:string:", 1, global_constant);
    add("reference_id", "array:array:;key:mixed:", 2, reference_id);
    add("generator_info", "generator:object:", 1, generator_info);
    add("fiber_trace", "fiber:object:", 1, fiber_trace);
    add("fiber_callable", "fiber:object:", 1, fiber_callable);
    add("extension_section", "name:string:", 1, extension_section);
}

fn extension_section(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = String::from_utf8_lossy(&args.str(0)).into_owned();
    Ok(Value::str(crate::ext::standard::info::extension_section(interp, &name)?))
}

/// What a reflector knows about its subject. Kept out of the properties, so
/// that `var_dump` shows only `name` and `class` as in PHP.
struct State(Value);

fn set_state(_: &Interp, args: &mut Args) -> Result<Value> {
    if let Some(object) = args.object(0) {
        object.set_internal(Rc::new(State(args.get(1))));
    }
    Ok(Value::Null)
}

/// Sets `name` of a reflector that PHP code made without a constructor.
fn set_name(_: &Interp, args: &mut Args) -> Result<Value> {
    if let Some(object) = args.object(0) {
        object.props.borrow_mut().set(Key::from_bytes(b"name"), args.get(1));
    }
    Ok(Value::Null)
}

fn set_class(_: &Interp, args: &mut Args) -> Result<Value> {
    if let Some(object) = args.object(0) {
        object.props.borrow_mut().set(Key::from_bytes(b"class"), args.get(1));
    }
    Ok(Value::Null)
}

fn state(_: &Interp, args: &mut Args) -> Result<Value> {
    Ok(args.object(0).and_then(|o| o.internal::<State>()).map_or(Value::Null, |s| s.0.clone()))
}

fn global_constant(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    let name = name.strip_prefix(b"\\").unwrap_or(&name);
    let Some(value) = interp.find_constant(name) else {
        return Ok(Value::Bool(false));
    };
    let declaration = interp.constant_declaration(name);
    let deprecated = declaration
        .as_ref()
        .is_some_and(|d| d.attributes.iter().any(|a| a.name.resolved.eq_ignore_ascii_case(b"Deprecated")))
        || declaration.is_none() && crate::constants::builtin_deprecation(name).is_some();
    Ok(record([
        ("name", Value::str(name)),
        ("value", value),
        ("internal", Value::Bool(declaration.is_none())),
        ("file", string_or_false(declaration.as_ref().and_then(|d| d.file.as_ref()).map(|f| f.as_slice()))),
        ("deprecated", Value::Bool(deprecated)),
    ]))
}

/// PHP gives no id for an element that is not really a reference, one that
/// only the array itself holds included.
fn reference_id(_: &Interp, args: &mut Args) -> Result<Value> {
    let key = match args.get(1) {
        Value::Int(i) => Key::Int(i),
        _ => Key::from_bytes(&args.str(1)),
    };
    let id = args.array(0).reference_id(&key);
    Ok(id.map_or(Value::Null, |id| Value::str(format!("{id:020x}"))))
}

fn fiber_trace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let fiber = args.object(0).and_then(|object| object.internal::<Fiber>());
    Ok(fiber.and_then(|fiber| interp.fiber_trace(&fiber)).map_or(Value::Null, Value::array))
}

fn fiber_callable(interp: &Interp, args: &mut Args) -> Result<Value> {
    let fiber = args.object(0).and_then(|object| object.internal::<Fiber>());
    Ok(fiber.and_then(|fiber| interp.fiber_callable(&fiber)).unwrap_or_default())
}

fn generator_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(object) = args.object(0) else {
        return Ok(Value::Bool(false));
    };
    let Some(generator) = code::generator(interp, &object)? else {
        return Ok(Value::Bool(false));
    };
    // The generators delegated to by `yield from`, the reflected one first.
    let mut leaf = object.clone();
    let mut delegated = Vec::new();
    while let Some(inner) = code::delegate(&leaf) {
        let Some(facts) = code::generator(interp, &inner)? else {
            break;
        };
        delegated.push(record([
            ("function", facts.reference),
            ("file", Value::String(facts.function.file)),
            ("line", Value::Int(facts.line.into())),
            ("this", facts.this.map_or(Value::Null, Value::Object)),
        ]));
        leaf = inner;
    }
    Ok(record([
        ("function", generator.reference),
        ("file", Value::String(generator.function.file)),
        ("line", Value::Int(generator.line.into())),
        ("this", generator.this.map_or(Value::Null, Value::Object)),
        ("finished", Value::Bool(generator.finished)),
        ("delegated", super::list(delegated)),
        ("leaf", Value::Object(leaf)),
    ]))
}
