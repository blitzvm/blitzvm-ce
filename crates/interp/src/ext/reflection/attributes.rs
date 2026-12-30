//! The attributes written on a declaration. A "target" says which one:
//! `[kind, class or function, member or position]`.

use super::code::{self, find};
use super::export::{export, is_literal};
use super::{class_argument, list, map, record, Register};
use crate::builtin::Args;
use crate::call::closure::ClosureData;
use crate::constants::builtin_deprecation;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Str, Value};
use blitz_syntax::ast::{ArgumentKind, Attribute, ExprKind, Name, NameKind, Span, Visibility};
use std::rc::Rc;

pub(super) fn register(add: &mut Register) {
    add("attributes", "kind:string:;of:mixed:;member:mixed:", 2, attributes);
    add("attribute_arguments", "kind:string:;of:mixed:;member:mixed:;index:int:", 4, attribute_arguments);
    add("construct_attribute", "kind:string:;of:mixed:;member:mixed:;index:int:", 4, construct_attribute);
    add("attribute_sources", "kind:string:;of:mixed:;member:mixed:;index:int:", 4, attribute_sources);
}

/// What `self` means in the attributes of a closure: the scope it is bound to.
fn bound_scope(reference: &Value) -> Option<usize> {
    match reference {
        Value::Object(object) => object.internal::<ClosureData>()?.scope,
        _ => None,
    }
}

/// The attributes written on one declaration.
#[derive(Default)]
struct Written {
    attributes: Vec<Attribute>,
    /// The class their arguments are evaluated in.
    class: Option<usize>,
    /// The file they stand in.
    file: Option<Str>,
    /// What a closure among the arguments is named after.
    place: Vec<u8>,
}

fn written(interp: &Interp, args: &Args) -> Result<Written> {
    let member_name = args.str(2);
    let of_class = |attributes: &[Attribute], class: usize| Written {
        attributes: attributes.to_vec(),
        class: Some(class),
        file: Some(interp.class(class).file.clone()),
        place: interp.class(class).file.to_vec(),
    };
    let found = match args.str(0).as_slice() {
        b"class" => class_argument(interp, args, 1)?.map(|c| of_class(&c.attributes, c.id)),
        b"property" => class_argument(interp, args, 1)?
            .and_then(|c| c.properties.get(member_name.as_slice()).cloned())
            .map(|p| of_class(&p.attributes, p.class_id)),
        b"constant" => class_argument(interp, args, 1)?
            .and_then(|c| c.constants.get(member_name.as_slice()).cloned())
            .map(|c| of_class(&c.attributes, c.class_id)),
        b"function" => find(interp, &args.get(1))?
            .and_then(|f| f.user)
            .map(|f| Written {
                place: interp.place_of_closure(Some(&*f), f.class, &f.file),
                attributes: f.decl.attributes.clone(),
                class: bound_scope(&args.get(1)).or(f.class),
                file: Some(f.file.clone()),
            }),
        b"parameter" => find(interp, &args.get(1))?.and_then(|f| {
            // The one attribute a built-in parameter can have.
            if let Some(builtin) = &f.builtin {
                let secret = builtin.secret.checked_shr(args.int(2) as u32).unwrap_or(0) & 1 != 0;
                return secret.then(|| Written { attributes: vec![sensitive_parameter()], ..Written::default() });
            }
            let user = f.user?;
            let place = interp.place_of_closure(Some(&*user), user.class, &user.file);
            let function = code::facts(&*user);
            let parameter = function.parameters.into_iter().nth(args.int(2) as usize)?;
            let class = bound_scope(&args.get(1)).or(function.class);
            Some(Written { attributes: parameter.attributes, class, file: Some(function.file), place })
        }),
        b"global" => interp.constant_declaration(&args.str(1)).map(|declaration| Written {
            attributes: declaration.attributes.clone(),
            class: None,
            file: declaration.file.clone(),
            place: declaration.file.as_ref().map(|f| f.to_vec()).unwrap_or_default(),
        }),
        _ => None,
    };
    Ok(found.unwrap_or_default())
}

fn sensitive_parameter() -> Attribute {
    let name = b"SensitiveParameter".to_vec();
    Attribute {
        name: Name {
            written: name.clone(),
            kind: NameKind::FullyQualified,
            resolved: name,
            fallback: None,
            span: Span::default(),
        },
        arguments: None,
        group: 0,
        span: Span::default(),
    }
}

/// `zend_get_attribute_object`: the constructor runs as if it were called where
/// the attribute is written, strict or not as that file is, from no class.
fn construct_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let found = written(interp, args)?;
    let Some(attribute) = found.attributes.get(args.int(3) as usize) else {
        return Ok(Value::Null);
    };
    let name = Rc::new(attribute.name.resolved.clone());
    let Some(class) = interp.autoload_class(&name)? else {
        return Ok(Value::Null);
    };
    if let Some(method) = class.method(b"__construct")
        && method.visibility != Visibility::Public
    {
        let visibility = if method.visibility == Visibility::Private { "private" } else { "protected" };
        let message = format!("Call to {visibility} {}::__construct() from global scope", class.name_str());
        return Err(interp.error(message));
    }
    // This function is no frame of its own: the constructor's caller is the
    // attribute.
    if let Some(entry) = interp.stack.borrow_mut().last_mut() {
        entry.inlined = true;
    }
    let file = found.file.unwrap_or_else(|| interp.file.borrow().clone());
    let back = (interp.file.replace(file), interp.line.get());
    interp.line.set(attribute.span.line);
    let result = interp.attribute_passed(attribute, found.class).and_then(|passed| {
        interp.line.set(attribute.span.line);
        interp.construct_passing(&class, passed)
    });
    *interp.file.borrow_mut() = back.0;
    if result.is_ok() {
        interp.line.set(back.1);
    }
    Ok(Value::Object(result?))
}

/// The `#[\Deprecated]` of a built-in constant, which the script declares none
/// of: the version and reason.
fn builtin_attribute(interp: &Interp, args: &Args) -> Option<(&'static str, &'static str)> {
    let name = args.str(1);
    let builtin = args.str(0).as_slice() == b"global" && interp.constant_declaration(&name).is_none();
    builtin.then(|| builtin_deprecation(name.strip_prefix(b"\\").unwrap_or(&name))).flatten()
}

fn attributes(interp: &Interp, args: &mut Args) -> Result<Value> {
    if builtin_attribute(interp, args).is_some() {
        return Ok(list([record([("name", Value::str("Deprecated")), ("repeated", Value::Bool(false))])]));
    }
    let attributes = written(interp, args)?.attributes;
    let repeated = |name: &[u8]| {
        attributes.iter().filter(|a| a.name.resolved.eq_ignore_ascii_case(name)).count() > 1
    };
    Ok(list(attributes.iter().map(|a| {
        record([("name", Value::str(a.name.resolved.clone())), ("repeated", Value::Bool(repeated(&a.name.resolved)))])
    })))
}

/// Each argument as `__toString` shows it: its name, and either the value PHP
/// folds while compiling or else the source (`_attribute_str`).
fn attribute_sources(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Written { attributes, class, place, .. } = written(interp, args)?;
    let arguments = attributes.get(args.int(3) as usize).and_then(|a| a.arguments.as_ref());
    let mut all = Vec::new();
    for argument in arguments.into_iter().flatten() {
        let (name, expr) = match &argument.kind {
            ArgumentKind::Positional(value) => (Value::Null, value),
            ArgumentKind::Named { name, value } => (Value::str(name.name.clone()), value),
            _ => continue,
        };
        let (source, value) = match &expr.kind {
            _ if is_literal(expr) => (Value::Null, interp.evaluate_constant(expr, class)?),
            // `zend_ast_export` shows a closure by the name it will have.
            ExprKind::Closure(closure) => {
                let name = [b"Closure({closure:".as_slice(), &place, format!(":{}}})", closure.span.line).as_bytes()].concat();
                (Value::str(name), Value::Null)
            }
            _ => (Value::str(export(expr)), Value::Null),
        };
        all.push(record([("name", name), ("source", source), ("value", value)]));
    }
    Ok(list(all))
}

fn attribute_arguments(interp: &Interp, args: &mut Args) -> Result<Value> {
    if let Some((since, message)) = builtin_attribute(interp, args) {
        return Ok(map([(b"since".to_vec(), Value::str(since)), (b"message".to_vec(), Value::str(message))]));
    }
    let Written { attributes, class, file, .. } = written(interp, args)?;
    let Some(attribute) = attributes.get(args.int(3) as usize) else {
        return Ok(map([]));
    };
    // A closure written there belongs to the attribute's file.
    let file = file.unwrap_or_else(|| interp.file.borrow().clone());
    let back = interp.file.replace(file);
    let values = argument_values(interp, attribute, class);
    *interp.file.borrow_mut() = back;
    Ok(Value::array(values?))
}

fn argument_values(interp: &Interp, attribute: &Attribute, class: Option<usize>) -> Result<Array> {
    let mut values = Array::new();
    for argument in attribute.arguments.iter().flatten() {
        match &argument.kind {
            ArgumentKind::Positional(value) => {
                values.push(interp.evaluate_constant(value, class)?);
            }
            ArgumentKind::Named { name, value } => {
                values.set(Key::from_bytes(&name.name), interp.evaluate_constant(value, class)?);
            }
            ArgumentKind::Unpack(value) => {
                if let Value::Array(unpacked) = interp.evaluate_constant(value, class)? {
                    for (key, value) in unpacked.pairs() {
                        match key {
                            Key::Int(_) => {
                                values.push(value);
                            }
                            key => values.set(key, value),
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(values)
}
