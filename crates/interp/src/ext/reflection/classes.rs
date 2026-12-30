//! Facts about a class as a whole, and the order of its methods.

use super::{class_argument, inheritance_depth, list, map, record, string, string_or_false, Register};
use crate::builtin::Args;
use crate::class::{Class, Method};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
use blitz_syntax::ast::{ClassKind, Visibility};
use std::rc::Rc;

pub(super) fn register(add: &mut Register) {
    add("class_info", "class:mixed:", 1, class_info);
    add("methods", "class:mixed:", 1, methods);
    add("instantiate", "class:mixed:", 1, instantiate);
}

/// The extension an internal class belongs to.
pub(super) fn extension_of_class(name: &[u8]) -> &'static str {
    let lower = name.to_ascii_lowercase();
    let starts = |prefix: &str| lower.starts_with(prefix.as_bytes());
    if starts("uri\\") {
        "uri"
    } else if starts("random\\") {
        "random"
    } else if lower == b"hashcontext" {
        "hash"
    } else if starts("mysqli") {
        "mysqli"
    } else if starts("reflect") || lower == b"propertyhooktype" {
        "Reflection"
    } else if matches!(
        lower.as_slice(),
        b"directory" | b"roundingmode" | b"sortdirection" | b"assertionerror" | b"__php_incomplete_class" | b"php_user_filter"
    ) || starts("stream") || starts("io\\")
    {
        "standard"
    } else if starts("session") {
        "session"
    } else if starts("date") {
        "date"
    } else if starts("spl") || starts("array") && lower != b"arrayaccess" || lower.ends_with(b"iterator") && lower != b"iterator" {
        "SPL"
    } else if starts("dom") {
        "dom"
    } else if starts("json") {
        "json"
    } else if starts("xmlwriter") {
        "xmlwriter"
    } else if starts("simplexml") {
        "SimpleXML"
    } else if starts("pdo") {
        "PDO"
    } else if starts("phar") {
        "Phar"
    } else if starts("intl") || starts("numberformatter") || starts("messageformatter") || starts("collator") {
        "intl"
    } else {
        "Core"
    }
}

fn class_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(class) = class_argument(interp, args, 0)? else {
        return Ok(Value::Bool(false));
    };
    if let Some(told) = interp.reflection_told.borrow().classes.get(&class.id) {
        return Ok(told.clone());
    }
    let has_abstract_method = class.methods.values().any(|m| m.is_abstract());
    let names = |ids: &[usize]| list(ids.iter().map(|&id| Value::String(interp.class(id).name.clone())));
    let kind = match class.kind {
        ClassKind::Class => "class",
        ClassKind::Interface => "interface",
        ClassKind::Trait => "trait",
        ClassKind::Enum => "enum",
    };
    let told = record([
        ("name", Value::String(class.name.clone())),
        ("kind", string(kind.as_bytes())),
        // `abstract class` as written; `abstract` also covers interfaces and
        // traits that have a method without a body.
        ("declaredAbstract", Value::Bool(class.is_abstract && class.kind == ClassKind::Class)),
        ("uncloneable", Value::Bool(interp.has_no_clone_handler(&class))),
        ("abstract", Value::Bool(class.is_abstract && class.kind == ClassKind::Class || has_abstract_method)),
        ("final", Value::Bool(class.is_final)),
        ("readonly", Value::Bool(class.is_readonly)),
        ("parent", class.parent.as_ref().map_or(Value::Null, |p| Value::String(p.name.clone()))),
        ("interfaces", names(&class.interfaces)),
        ("traits", list(class.traits.iter().map(|t| Value::String(t.clone())))),
        ("aliases", Value::array(aliases(&class))),
        ("internal", Value::Bool(class.internal)),
        ("extension", if class.internal { string(extension_of_class(&class.name).as_bytes()) } else { Value::Bool(false) }),
        ("file", string_or_false((!class.internal).then(|| class.file.as_slice()))),
        ("start", if class.internal { Value::Bool(false) } else { Value::Int(class.start_line.into()) }),
        ("end", if class.internal { Value::Bool(false) } else { Value::Int(class.end_line.into()) }),
        ("doc", string_or_false(class.doc_comment.as_deref())),
        ("backing", class.enum_backing.map_or(Value::Null, |b| string(b.as_bytes()))),
    ]);
    interp.reflection_told.borrow_mut().classes.insert(class.id, told.clone());
    Ok(told)
}

fn aliases(class: &Class) -> blitz_runtime::Array {
    let mut all = blitz_runtime::Array::new();
    for (alias, original) in &class.trait_aliases {
        all.set(blitz_runtime::Key::from_bytes(alias), Value::String(original.clone()));
    }
    all
}

/// The methods in PHP's order: the class's own as written, then those of
/// traits, then the inherited ones. Keys are lower-case names.
pub(crate) fn ordered_methods(class: &Class) -> Vec<(&Vec<u8>, &Rc<Method>)> {
    let mut methods: Vec<_> = class.methods.iter().collect();
    methods.sort_by_key(|(_, method)| {
        let depth = inheritance_depth(class, method.class_id);
        // A built-in class lists its methods as declared, wherever their code is.
        if class.internal {
            return (depth, 0, 0);
        }
        // An enum's `cases` and its like follow the methods written in it and
        // come before those of its traits.
        if method.function().is_none() && class.is_enum() && method.class_id == class.id {
            return (depth, 0, u32::MAX);
        }
        match method.function() {
            Some(f) if f.trait_name.is_none() => (depth, 0, f.decl.span.start),
            Some(_) => (depth, 1, 0),
            None => (depth, 2, 0),
        }
    });
    methods
}

fn methods(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(class) = class_argument(interp, args, 0)? else {
        return Ok(Value::Bool(false));
    };
    Ok(map(ordered_methods(&class).into_iter().map(|(key, method)| {
        let declaring = interp.class(method.class_id);
        let entry = record([
            ("name", Value::String(method.name.clone())),
            ("class", Value::String(declaring.name.clone())),
            ("modifiers", Value::Int(method_modifiers(method))),
            // A parent's private method is not listed for the child.
            ("hidden", Value::Bool(method.visibility == Visibility::Private && method.class_id != class.id)),
        ]);
        (key.clone(), entry)
    })))
}

/// ReflectionMethod::IS_*.
pub(super) fn method_modifiers(method: &Method) -> i64 {
    let mut bits = visibility_bit(method.visibility);
    if method.is_static {
        bits |= 16;
    }
    if method.is_final {
        bits |= 32;
    }
    if method.is_abstract() {
        bits |= 64;
    }
    bits
}

pub(super) fn visibility_bit(visibility: Visibility) -> i64 {
    match visibility {
        Visibility::Public => 1,
        Visibility::Protected => 2,
        Visibility::Private => 4,
    }
}

/// An object with its default properties; the constructor does not run.
fn instantiate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(class) = class_argument(interp, args, 0)? else {
        return Ok(Value::Null);
    };
    // No constructor is asked for, so `Directory` does not refuse.
    Ok(Value::Object(interp.instantiate_row(&class)?))
}
