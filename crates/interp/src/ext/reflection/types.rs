//! Type declarations as ReflectionType and `__toString` see them: PHP keeps a
//! type as a set of class names plus a set of built-in types, which it prints
//! in a fixed order with `null` last.
//!
//! Follows `Zend/zend_compile.c` and `ext/reflection/php_reflection.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{list, record, string};
use crate::interp::Interp;
use blitz_runtime::Value;
use blitz_syntax::ast::{Type, TypeKind};

/// PHP's order of the built-in types in a union.
const BUILTIN_ORDER: [&str; 15] = [
    "static", "callable", "object", "array", "string", "int", "float", "bool", "false", "true", "void", "mixed",
    "never", "null", "resource",
];

/// The parts of one type: class names (and intersections) as written, then the
/// built-in ones.
#[derive(Default)]
struct Parts {
    classes: Vec<Value>,
    class_texts: Vec<String>,
    builtins: Vec<&'static str>,
    /// A type error names an anonymous class where reflection keeps `self`.
    for_error: bool,
}

fn named(name: &str, nullable: bool, builtin: bool, text: String) -> Value {
    record([
        ("kind", string(b"named")),
        ("name", string(name.as_bytes())),
        ("nullable", Value::Bool(nullable)),
        ("builtin", Value::Bool(builtin)),
        ("text", Value::str(text)),
    ])
}

fn compound(kind: &str, types: Vec<Value>, nullable: bool, text: String) -> Value {
    record([
        ("kind", string(kind.as_bytes())),
        ("types", list(types)),
        ("nullable", Value::Bool(nullable)),
        ("text", Value::str(text)),
    ])
}

/// A class name, with `self` and `parent` resolved as PHP 8.6 does.
fn class_name(interp: &Interp, written: &[u8], class: Option<usize>, for_error: bool) -> String {
    let lower = written.to_ascii_lowercase();
    match (lower.as_slice(), class.map(|id| interp.class(id))) {
        // `self` stays in a trait and, but for errors, in an anonymous class. A
        // name ends at an anonymous class's NUL.
        (b"self", Some(class)) if !is_trait(&class) && (for_error || !class.name_str().contains('\0')) => {
            class.name_str().split('\0').next().unwrap_or_default().into()
        }
        (b"parent", Some(class)) if class.parent.is_some() => {
            class.parent.as_ref().map(|p| p.name_str()).unwrap_or_default()
        }
        _ => String::from_utf8_lossy(written).into_owned(),
    }
}

fn is_trait(class: &crate::class::Class) -> bool {
    class.kind == blitz_syntax::ast::ClassKind::Trait
}

fn collect(interp: &Interp, type_: &Type, class: Option<usize>, parts: &mut Parts) {
    let builtin = |parts: &mut Parts, name: &'static str| {
        if !parts.builtins.contains(&name) {
            parts.builtins.push(name);
        }
    };
    match &type_.kind {
        TypeKind::Array => builtin(parts, "array"),
        TypeKind::Callable => builtin(parts, "callable"),
        TypeKind::Static => builtin(parts, "static"),
        TypeKind::Nullable(inner) => {
            collect(interp, inner, class, parts);
            builtin(parts, "null");
        }
        TypeKind::Union(members) => members.iter().for_each(|m| collect(interp, m, class, parts)),
        TypeKind::Intersection(members) => {
            let names: Vec<String> = members
                .iter()
                .filter_map(|m| match &m.kind {
                    TypeKind::Named(n) => Some(class_name(interp, &n.resolved, class, parts.for_error)),
                    _ => None,
                })
                .collect();
            let text = names.join("&");
            let types = names.iter().map(|n| named(n, false, false, n.clone())).collect();
            parts.classes.push(compound("intersection", types, false, text.clone()));
            parts.class_texts.push(format!("({text})"));
        }
        TypeKind::Named(name) => {
            let lower = name.resolved.to_ascii_lowercase();
            if lower == b"iterable" {
                // `iterable` is compiled to `Traversable|array`.
                parts.classes.push(named("Traversable", false, false, "Traversable".into()));
                parts.class_texts.push("Traversable".into());
                builtin(parts, "array");
            } else if let Some(known) = BUILTIN_ORDER.iter().find(|b| b.as_bytes() == lower.as_slice()) {
                builtin(parts, known);
            } else {
                let name = class_name(interp, &name.resolved, class, parts.for_error);
                parts.classes.push(named(&name, false, false, name.clone()));
                parts.class_texts.push(name);
            }
        }
    }
}

/// A union as messages and `__toString` write it.
pub(crate) fn union_text(interp: &Interp, type_: &Type, class: Option<usize>) -> String {
    let mut parts = Parts { for_error: true, ..Parts::default() };
    collect(interp, type_, class, &mut parts);
    parts.text()
}

impl Parts {
    /// Class names as written, then the built-in ones in order; one type and
    /// null is written `?T`, except for an intersection.
    fn text(&mut self) -> String {
        self.builtins.sort_by_key(|b| BUILTIN_ORDER.iter().position(|o| o == b));
        let mut texts = self.class_texts.clone();
        texts.extend(self.builtins.iter().map(|b| b.to_string()));
        match texts.as_slice() {
            [one, null] if null == "null" && !one.starts_with('(') => format!("?{one}"),
            _ => texts.join("|"),
        }
    }
}

/// Null for no type.
pub(super) fn describe_type(interp: &Interp, type_: Option<&Type>, class: Option<usize>) -> Value {
    describe(interp, type_, class, false)
}

/// A parameter whose default is `null` accepts null whatever its type says.
pub(super) fn describe_parameter_type(
    interp: &Interp,
    type_: Option<&Type>,
    class: Option<usize>,
    null_default: bool,
) -> Value {
    describe(interp, type_, class, null_default)
}

fn describe(interp: &Interp, type_: Option<&Type>, class: Option<usize>, or_null: bool) -> Value {
    let Some(type_) = type_ else {
        return Value::Null;
    };
    let mut parts = Parts::default();
    collect(interp, type_, class, &mut parts);
    if or_null && !parts.builtins.contains(&"null") && !parts.builtins.contains(&"mixed") {
        parts.builtins.push("null");
    }
    let text = parts.text();
    if matches!(type_.kind, TypeKind::Intersection(_)) && parts.builtins.is_empty() {
        return parts.classes.remove(0);
    }
    let nullable = parts.builtins.contains(&"null");
    let mut texts = parts.class_texts.clone();
    texts.extend(parts.builtins.iter().map(|b| b.to_string()));

    let inner = match &type_.kind {
        TypeKind::Nullable(inner) => inner,
        _ => type_,
    };
    if matches!(&inner.kind, TypeKind::Named(n) if n.resolved.eq_ignore_ascii_case(b"iterable")) {
        return named("iterable", nullable, true, text);
    }
    if texts.len() == 1 {
        return match parts.classes.first() {
            Some(_) => named(&texts[0], false, false, text),
            // `mixed` and `null` include null without a `?`.
            None => named(&texts[0], matches!(texts[0].as_str(), "mixed" | "null"), texts[0] != "static", text),
        };
    }
    // One type and null is written `?T`; an intersection cannot be.
    if texts.len() == 2 && nullable && !texts[0].starts_with('(') {
        let name = texts[0].clone();
        let builtin = parts.classes.is_empty() && name != "static";
        return named(&name, true, builtin, text);
    }
    let mut types = parts.classes;
    // `bool` stands for `false|true`.
    types.extend(parts.builtins.iter().map(|b| named(b, *b == "null", *b != "static", b.to_string())));
    compound("union", types, nullable, text)
}
