//! Setting the handlers, and the object whose methods their names stand for.
//!
//! Follows `ext/xml/xml.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{Handler, Kind, Parser};
use crate::builtin::{Args, Table};
use crate::call::callable::Target;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Object, Str, Value};

pub fn register(table: &mut Table) {
    table.add("xml_set_object", set_object);
    table.add("xml_set_element_handler", set_element_handler);
    table.add("xml_set_character_data_handler", set_text);
    table.add("xml_set_processing_instruction_handler", set_instruction);
    table.add("xml_set_default_handler", set_default);
    table.add("xml_set_unparsed_entity_decl_handler", set_unparsed_entity);
    table.add("xml_set_notation_decl_handler", set_notation);
    table.add("xml_set_external_entity_ref_handler", set_external_entity);
    table.add("xml_set_start_namespace_decl_handler", set_start_namespace);
    table.add("xml_set_end_namespace_decl_handler", set_end_namespace);
}

fn set_text(interp: &Interp, args: &mut Args) -> Result<Value> {
    set_one(interp, args, Kind::Text)
}

fn set_instruction(interp: &Interp, args: &mut Args) -> Result<Value> {
    set_one(interp, args, Kind::Instruction)
}

fn set_default(interp: &Interp, args: &mut Args) -> Result<Value> {
    set_one(interp, args, Kind::Default)
}

fn set_unparsed_entity(interp: &Interp, args: &mut Args) -> Result<Value> {
    set_one(interp, args, Kind::UnparsedEntity)
}

fn set_notation(interp: &Interp, args: &mut Args) -> Result<Value> {
    set_one(interp, args, Kind::Notation)
}

fn set_external_entity(interp: &Interp, args: &mut Args) -> Result<Value> {
    set_one(interp, args, Kind::ExternalEntity)
}

fn set_start_namespace(interp: &Interp, args: &mut Args) -> Result<Value> {
    set_one(interp, args, Kind::StartNamespace)
}

fn set_end_namespace(interp: &Interp, args: &mut Args) -> Result<Value> {
    set_one(interp, args, Kind::EndNamespace)
}

/// What an argument of a handler setter asks for.
enum Given {
    Nothing,
    Callable(Target),
    MethodName(Str),
}

/// Reads the argument at `index`: a callable, or as before a method name.
fn given(interp: &Interp, args: &Args, index: usize) -> Result<Given> {
    let value = args.values.get(index).cloned().unwrap_or_default();
    if value.is_null() {
        return Ok(Given::Nothing);
    }
    Ok(match interp.resolve_callable(&value)? {
        Ok(target) => Given::Callable(target),
        // Only callables and strings get here.
        Err(_) => Given::MethodName(interp.to_string(&value)?),
    })
}

/// The method of `object` with this name, whatever its visibility.
fn method_of(interp: &Interp, object: &Object, name: &[u8]) -> Option<Target> {
    let class = interp.class_of(object);
    let method = class.method(name)?;
    let this = (!method.is_static).then(|| object.clone());
    Some(Target::Method { method: method.clone(), this, static_class: class.id })
}

fn handler(interp: &Interp, args: &Args, parser: &Parser, given: Given, index: usize) -> Result<Option<Handler>> {
    Ok(match given {
        Given::Nothing => None,
        Given::Callable(target) => Some(Handler { target, method: None }),
        Given::MethodName(name) if name.is_empty() => None,
        Given::MethodName(name) => {
            let function = &args.function.name;
            let (position, parameter) = (index + 1, &args.function.params[index].name);
            let Some(object) = parser.state.borrow().object.clone() else {
                return Err(interp.value_error(format!(
                    "{function}(): Argument #{position} (${parameter}) an object must be set via xml_set_object() to be able to lookup method"
                )));
            };
            let Some(target) = method_of(interp, &object, &name) else {
                return Err(interp.value_error(format!(
                    "{function}(): Argument #{position} (${parameter}) method {}::{}() does not exist",
                    interp.class_of(&object).name_str(),
                    String::from_utf8_lossy(&name)
                )));
            };
            Some(Handler { target, method: Some(name) })
        }
    })
}

/// Reads the handlers given after the parser and puts them in place.
fn set(interp: &Interp, args: &Args, kinds: &[Kind]) -> Result<Value> {
    let parser = super::parser(args);
    let mut given_all = Vec::new();
    for index in 1..=kinds.len() {
        given_all.push(given(interp, args, index)?);
    }
    if given_all.iter().any(|g| matches!(g, Given::MethodName(_))) {
        interp.deprecated(format!("{}(): Passing non-callable strings is deprecated since 8.4", args.function.name))?;
    }
    let mut handlers = Vec::new();
    for (index, given) in given_all.into_iter().enumerate() {
        handlers.push(handler(interp, args, &parser, given, index + 1)?);
    }
    if parser.parsing.get() {
        return Err(interp.error("Cannot change handlers while parsing"));
    }
    for (kind, handler) in kinds.iter().zip(handlers) {
        let slot = &mut parser.state.borrow_mut().slots[*kind as usize];
        slot.installed = true;
        let old = std::mem::replace(&mut slot.handler, handler);
        drop(old);
    }
    Ok(Value::Bool(true))
}

fn set_one(interp: &Interp, args: &mut Args, kind: Kind) -> Result<Value> {
    set(interp, args, &[kind])
}

fn set_element_handler(interp: &Interp, args: &mut Args) -> Result<Value> {
    set(interp, args, &[Kind::Start, Kind::End])
}

/// Names set as handlers stand for methods of this object from now on.
fn set_object(interp: &Interp, args: &mut Args) -> Result<Value> {
    let parser = super::parser(args);
    let Some(Value::Object(object)) = args.values.get(1).cloned() else { return Ok(Value::Bool(true)) };
    for kind in Kind::ALL {
        let name = parser.state.borrow().slots[kind as usize].handler.as_ref().and_then(|h| h.method.clone());
        let Some(name) = name else { continue };
        let Some(target) = method_of(interp, &object, &name) else {
            let setter = match kind {
                Kind::Start | Kind::End => "element",
                Kind::Text => "character_data",
                Kind::Instruction => "processing_instruction",
                Kind::Default => "default",
                Kind::UnparsedEntity => "unparsed_entity_decl",
                Kind::Notation => "notation_decl",
                Kind::ExternalEntity => "external_entity_ref",
                Kind::StartNamespace => "start_namespace_decl",
                Kind::EndNamespace => "end_namespace_decl",
            };
            return Err(interp.value_error(format!(
                "{}(): Argument #2 ($object) cannot safely swap to object of class {} as method \"{}\" does not exist, which was set via xml_set_{setter}_handler()",
                args.function.name,
                interp.class_of(&object).name_str(),
                String::from_utf8_lossy(&name)
            )));
        };
        if let Some(handler) = parser.state.borrow_mut().slots[kind as usize].handler.as_mut() {
            handler.target = target;
        }
    }
    let old = parser.state.borrow_mut().object.replace(object);
    drop(old);
    Ok(Value::Bool(true))
}
