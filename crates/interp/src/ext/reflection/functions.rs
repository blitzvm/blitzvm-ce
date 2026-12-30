//! Functions, methods and closures. PHP code names one by a "reference": a
//! function name, a `[class, method]` pair or a `Closure` object.

use super::classes::{extension_of_class, method_modifiers};
use super::code::{self, find, Facts};
use super::export::{constant_name, export, is_literal};
use super::types::{describe_parameter_type, describe_type};
use super::{list, record, string, string_or_false, Register};
use crate::builtin::{parse_type, Args, Builtin};
use crate::class::Class;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Slot, Value};
use blitz_syntax::ast::{ClassKind, ClassRef, Expr, ExprKind, Type, Visibility};

pub(super) fn register(add: &mut Register) {
    add("function_info", "ref:mixed:", 1, function_info);
    add("parameter_default", "ref:mixed:;position:int:", 2, parameter_default);
    add("static_variables", "ref:mixed:", 1, static_variables);
    add("closure_info", "closure:object:", 1, closure_info);
    add("closure_of", "ref:mixed:;object:?object:", 1, closure_of);
    add("same_function", "first:object:;second:object:", 2, same_function);
}

/// The extension of an internal function, told from its name.
pub(crate) fn extension_of_function(name: &str) -> &'static str {
    const CORE: [&str; 41] = [
        "zend_version", "func_num_args", "func_get_arg", "func_get_args", "strlen", "strncmp", "strcmp", "strcasecmp",
        "strncasecmp", "error_reporting", "define", "defined", "get_class", "get_called_class", "get_parent_class",
        "is_subclass_of", "is_a", "get_class_vars", "get_object_vars", "get_class_methods", "method_exists",
        "property_exists", "class_exists", "interface_exists", "trait_exists", "enum_exists", "function_exists",
        "class_alias", "get_included_files", "trigger_error", "set_error_handler", "set_exception_handler",
        "get_declared_classes", "get_declared_interfaces", "get_defined_functions", "get_defined_vars",
        "get_resource_type", "get_defined_constants", "debug_backtrace", "gc_collect_cycles",
        "clone",
    ];
    let prefix = |p: &str| name.starts_with(p);
    let optional = crate::ext::optional::loaded().find(|extension| (extension.owns)(name));
    if let Some(extension) = optional {
        return extension.name;
    }
    if CORE.contains(&name) {
        "Core"
    } else if prefix("preg_") {
        "pcre"
    } else if matches!(
        name,
        "lcg_value" | "mt_srand" | "srand" | "rand" | "mt_rand" | "mt_getrandmax" | "getrandmax" | "random_bytes" | "random_int"
    ) {
        "random"
    } else if prefix("session_") {
        "session"
    } else if prefix("mysqli_") {
        "mysqli"
    } else if prefix("hash") {
        "hash"
    } else if prefix("json_") {
        "json"
    } else if prefix("ctype_") {
        "ctype"
    } else if prefix("mb_") {
        "mbstring"
    } else if prefix("iconv") {
        "iconv"
    } else if prefix("spl_") || prefix("iterator_") || prefix("class_") {
        "SPL"
    } else if prefix("date") || prefix("time") || matches!(name, "mktime" | "strtotime" | "gmdate" | "idate") {
        "date"
    } else {
        "standard"
    }
}

/// PHP counts as required every parameter up to the last one without a default.
fn required_count(parameters: &[code::ParameterFacts]) -> usize {
    parameters.iter().rposition(|p| p.default.is_none() && !p.variadic).map_or(0, |i| i + 1)
}

fn user_parameters(interp: &Interp, function: &Facts) -> Value {
    let parameters = &function.parameters;
    let required = required_count(parameters);
    // `self::class` is folded while compiling wherever the class is known.
    let self_known = !function.of_trait && function.class.is_some_and(|id| interp.class(id).kind != ClassKind::Trait);
    let folded = |d: &Expr| {
        is_literal(d)
            || self_known && matches!(&d.kind, ExprKind::ClassName(ClassRef::Name(name)) if name.resolved.eq_ignore_ascii_case(b"self"))
    };
    list(parameters.iter().enumerate().map(|(position, p)| {
        // The interpreter's own declarations name classes from the root.
        let written = |text: String| match function.internal {
            true => text.trim_start_matches('\\').to_string(),
            false => text,
        };
        let default = p.default.as_ref().map_or(Value::Null, |d| {
            record([
                ("literal", Value::Bool(folded(d))),
                ("text", Value::str(written(export(d)))),
                ("constant", constant_name(d).map_or(Value::Null, |name| Value::str(written(name)))),
            ])
        });
        let null_default = p.default.as_ref().is_some_and(|d| matches!(d.kind, ExprKind::Null));
        // A default before a required parameter is never used.
        let default = if position < required { Value::Null } else { default };
        record([
            ("name", string(&p.name)),
            // What a trait declares keeps `self` in the classes that use it.
            ("type", describe_parameter_type(interp, p.type_.as_ref(), function.class.filter(|_| !function.of_trait), null_default)),
            ("byRef", Value::Bool(p.by_ref)),
            ("variadic", Value::Bool(p.variadic)),
            ("optional", Value::Bool(position >= required)),
            ("promoted", Value::Bool(p.promoted)),
            ("doc", string_or_false(p.doc_comment.as_deref())),
            ("default", default),
        ])
    }))
}

/// Internal parameters come from PHP's stubs, defaults as source text.
fn builtin_parameters(interp: &Interp, builtin: &Builtin, class: Option<usize>) -> Value {
    // The stubs write `mixed` for untyped out-parameters.
    let untyped = |p: &crate::builtin::Param| p.by_ref && p.type_text == "mixed";
    // `from` and `tryFrom` of an enum declare both backing types, whichever
    // theirs converts to.
    let either = class.is_some_and(|id| interp.class(id).is_enum())
        && (builtin.name.ends_with("::from") || builtin.name.ends_with("::tryFrom"));
    list(builtin.params.iter().enumerate().map(|(position, p)| {
        let declared = if either { parse_type("string|int") } else { p.type_.clone() };
        let optional = position >= builtin.required;
        // A default the stub does not know is none to reflection.
        let known = !p.default.is_empty() && p.default != "UNKNOWN";
        let text = known.then(|| p.default.trim_start_matches('\\').to_string());
        let is_name = |t: &str| {
            !matches!(t.to_ascii_lowercase().as_str(), "null" | "true" | "false")
                && t.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '\\')
                && t.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':' | '\\'))
        };
        let default = text.map_or(Value::Null, |text| {
            record([
                ("literal", Value::Bool(false)),
                ("constant", if is_name(&text) { Value::str(text.clone()) } else { Value::Null }),
                ("text", Value::str(text)),
            ])
        });
        record([
            ("name", Value::str(p.name.clone())),
            ("type", describe_type(interp, declared.as_ref().filter(|_| !untyped(p)), class)),
            ("byRef", Value::Bool(p.by_ref)),
            ("variadic", Value::Bool(p.variadic)),
            ("optional", Value::Bool(optional)),
            ("promoted", Value::Bool(false)),
            ("doc", Value::Bool(false)),
            ("default", default),
        ])
    }))
}

/// The method a method implements or overrides, at the root of the chain: what
/// PHP calls the prototype. Constructors only have one when it is abstract.
fn prototype(interp: &Interp, class: &Class, name: &[u8]) -> Option<usize> {
    let constructor = name == b"__construct";
    let own = class.method(name).map(|method| method.class_id);
    // The interfaces a class brings are checked after its parent, and the
    // last of them that has the method stays the prototype.
    let from = |id: &usize| {
        let interface = interp.class(*id);
        let method = interface.method(name)?;
        (method.class_id != class.id && Some(method.class_id) != own).then(|| {
            let declaring = interp.class(method.class_id);
            prototype(interp, &declaring, name).unwrap_or(method.class_id)
        })
    };
    let brought = |id: &&usize| class.parent.as_ref().is_none_or(|parent| !parent.interfaces.contains(id));
    if let Some(found) = class.interfaces.iter().rev().filter(brought).find_map(from) {
        return Some(found);
    }
    if let Some(parent) = &class.parent
        && let Some(inherited) = parent.method(name)
        && (inherited.visibility != Visibility::Private || inherited.is_abstract())
        && (!constructor || inherited.is_abstract())
    {
        // A method that is only inherited keeps what it had.
        if own != Some(class.id) {
            return prototype(interp, parent, name);
        }
        let declaring = interp.class(inherited.class_id);
        return prototype(interp, &declaring, name).or(Some(declaring.id));
    }
    class.interfaces.iter().rev().find_map(from)
}

/// The class whose method this one replaced, when it was not abstract-only.
fn overwritten(class: &Class, name: &[u8]) -> Option<usize> {
    let inherited = class.parent.as_ref()?.method(name)?;
    (inherited.visibility != Visibility::Private).then_some(inherited.class_id)
}

/// Under what a function or method named by text is kept once told about.
/// Closures and references through an object are not kept.
fn told_as(interp: &Interp, reference: &Value) -> Option<(Option<usize>, Vec<u8>)> {
    match reference {
        Value::String(name) => Some((None, name.to_ascii_lowercase())),
        Value::Array(parts) if parts.len() == 2 => {
            let (Some(Value::String(class)), Some(Value::String(method))) = (parts.get(&0.into()), parts.get(&1.into()))
            else {
                return None;
            };
            Some((Some(interp.find_class(&class)?.id), method.to_ascii_lowercase()))
        }
        _ => None,
    }
}

fn function_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let key = told_as(interp, &args.get(0));
    if let Some(told) = key.as_ref().and_then(|key| interp.reflection_told.borrow().functions.get(key).cloned()) {
        return Ok(told);
    }
    let Some(found) = find(interp, &args.get(0))? else {
        return Ok(Value::Bool(false));
    };
    let class_name = |id: Option<usize>| id.map_or(Value::Null, |id| Value::String(interp.class(id).name.clone()));
    let facts = found.user.as_deref().map(code::facts);
    let user = facts.as_ref().filter(|_| found.builtin.is_none());
    let declaring = found.method.as_ref().map(|m| m.class_id);
    let internal = user.is_none_or(|f| f.internal);
    let name = match (&found.method, user, &found.builtin) {
        (Some(method), _, _) => method.name.to_vec(),
        (None, Some(f), _) => f.name.to_vec(),
        (None, None, Some(b)) => b.name.clone().into_bytes(),
        _ => b"{closure}".to_vec(),
    };
    let user = user.filter(|_| !internal);
    let extension = match (&found.method, internal) {
        (_, false) => Value::Bool(false),
        (Some(m), true) => Value::str(extension_of_class(&interp.class(m.class_id).name)),
        (None, true) => Value::str(extension_of_function(&String::from_utf8_lossy(&name))),
    };
    let (parameters, required, return_type) = match (user, &found.builtin, &facts) {
        (Some(f), _, _) | (None, None, Some(f)) => (
            user_parameters(interp, f),
            required_count(&f.parameters),
            describe_type(interp, f.return_type.as_ref(), f.class.filter(|_| !f.of_trait)),
        ),
        (None, Some(b), _) => {
            let return_type: Option<Type> = parse_type(&b.return_type);
            (
                builtin_parameters(interp, b, declaring),
                b.required,
                describe_type(interp, return_type.as_ref(), declaring),
            )
        }
        _ => (list([]), 0, Value::Null),
    };
    let lower = name.to_ascii_lowercase();
    // An inherited method may take its prototype from an interface of the
    // class it is asked of.
    let asked = match args.get(0) {
        Value::Array(pair) => match pair.get(&0.into()) {
            Some(Value::String(name)) => interp.find_class(&name),
            Some(Value::Object(object)) => Some(interp.class_of(&object)),
            _ => None,
        },
        _ => None,
    };
    let (prototype_class, overwrites) = match declaring.map(|id| interp.class(id)) {
        Some(class) => (
            prototype(interp, asked.as_ref().filter(|asked| asked.is_a(class.id)).unwrap_or(&class), &lower),
            overwritten(&class, &lower),
        ),
        None => (None, None),
    };
    // `cases`, `from` and `tryFrom` are added to enums by the interpreter.
    let enum_method = found.method.is_some() && found.builtin.is_some()
        && declaring.is_some_and(|id| interp.class(id).is_enum());
    let (extension, prototype_class, return_type) = if enum_method {
        let interface = if lower == b"cases" { "UnitEnum" } else { "BackedEnum" };
        let text = match lower.as_slice() {
            b"cases" => "array",
            b"from" => "static",
            _ => "?static",
        };
        let return_type: Option<Type> = parse_type(text);
        (
            Value::Null,
            interp.find_class(interface.as_bytes()).map(|c| c.id),
            describe_type(interp, return_type.as_ref(), None),
        )
    } else {
        (extension, prototype_class, return_type)
    };
    let modifiers = found.method.as_ref().map_or(0, |m| method_modifiers(m) & if enum_method { !32 } else { !0 });
    // A tentative return type is not yet a return type.
    let tentative =
        found.method.as_ref().is_some_and(|m| interp.has_tentative_return(&interp.class(m.class_id), &m.name));
    let (return_type, tentative_type) =
        if tentative { (Value::Null, return_type) } else { (return_type, Value::Null) };
    let told = record([
        ("name", string(&name)),
        // A closure of a class is printed as a method of it.
        ("class", class_name(declaring.or(found.closure.as_ref().and_then(|c| c.scope).filter(|_| user.is_some())))),
        ("closure", Value::Bool(found.closure.is_some())),
        ("internal", Value::Bool(internal)),
        ("extension", extension),
        ("file", user.map_or(Value::Bool(false), |f| Value::String(f.file.clone()))),
        ("start", user.map_or(Value::Bool(false), |f| Value::Int(f.start_line.into()))),
        ("end", user.map_or(Value::Bool(false), |f| Value::Int(f.end_line.into()))),
        ("doc", string_or_false(user.and_then(|f| f.doc_comment.as_deref()))),
        ("modifiers", Value::Int(modifiers)),
        ("static", Value::Bool(found.method.as_ref().map_or_else(
            || facts.as_ref().is_some_and(|f| f.is_static),
            |m| m.is_static || found.closure.is_some() && user.is_some_and(|f| f.is_static),
        ))),
        ("returnsRef", Value::Bool(facts.as_ref().is_some_and(|f| f.returns_ref))),
        ("generator", Value::Bool(user.is_some_and(|f| f.is_generator))),
        ("deprecated", Value::Bool(
            found.builtin.as_ref().is_some_and(|b| !b.deprecated.is_empty())
                || facts.as_ref().is_some_and(|f| {
                    f.attributes.iter().any(|a| a.name.resolved.eq_ignore_ascii_case(b"Deprecated"))
                }),
        )),
        ("parameters", parameters),
        ("required", Value::Int(required as i64)),
        ("return", return_type),
        ("tentative", tentative_type),
        ("prototype", class_name(prototype_class)),
        ("overwrites", class_name(overwrites)),
    ]);
    if let Some(key) = key {
        interp.reflection_told.borrow_mut().functions.insert(key, told.clone());
    }
    Ok(told)
}

fn parameter_default(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(found) = find(interp, &args.get(0))? else {
        return Ok(Value::Null);
    };
    let position = args.int(1) as usize;
    if let Some(builtin) = &found.builtin {
        let Some(parameter) = builtin.params.get(position) else {
            return Ok(Value::Null);
        };
        return interp.evaluate_source(format!("<?php return {};", parameter.default).as_bytes());
    }
    let Some(function) = found.user.as_deref().map(code::facts) else {
        return Ok(Value::Null);
    };
    match function.parameters.get(position).and_then(|p| p.default.as_ref()) {
        Some(default) => interp.evaluate_constant(default, function.class),
        None => Ok(Value::Null),
    }
}

/// A closure's `use` variables, then the static variables of the body.
fn static_variables(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(found) = find(interp, &args.get(0))? else {
        return Ok(Value::Bool(false));
    };
    let mut entries = found.closure.map_or_else(Vec::new, |c| c.used);
    if let Some(function) = &found.user {
        let statics = code::static_variables(interp, function, true)?;
        // One that has been declared is shared with the array, as a reference.
        entries.extend(statics.into_iter().map(|(name, value)| {
            let cell = function.statics.borrow().get(&name).cloned();
            (name, cell.map_or(Slot::Value(value), Slot::Ref))
        }));
    }
    Ok(slots(entries))
}

/// An array that keeps references as references.
fn slots(entries: impl IntoIterator<Item = (Vec<u8>, Slot)>) -> Value {
    let mut array = Array::new();
    for (name, slot) in entries {
        array.set_slot(Key::from_bytes(&name), slot);
    }
    Value::array(array)
}

/// What a closure is bound to.
fn closure_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(closure) = find(interp, &args.get(0))?.and_then(|found| found.closure) else {
        return Ok(Value::Bool(false));
    };
    let class_name = |id: Option<usize>| id.map_or(Value::Null, |id| Value::String(interp.class(id).name.clone()));
    Ok(record([
        ("this", closure.this.map_or(Value::Null, Value::Object)),
        ("scope", class_name(closure.scope)),
        ("called", class_name(closure.static_class.or(closure.scope))),
        ("used", slots(closure.used)),
    ]))
}

fn same_function(_: &Interp, args: &mut Args) -> Result<Value> {
    let (first, second) = (args.object(0), args.object(1));
    Ok(Value::Bool(first.zip(second).is_some_and(|(a, b)| code::same_function(&a, &b))))
}

fn closure_of(interp: &Interp, args: &mut Args) -> Result<Value> {
    code::callable(interp, &args.get(0), args.object(1))
}
