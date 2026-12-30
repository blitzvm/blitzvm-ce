//! Type declarations: PHP rejects duplicate and impossible combinations, and
//! prints types in a canonical order in its messages.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::context::{Check, Checker, text};
use super::Level;
use blitz_syntax::ast::{Name, NameKind, Type, TypeKind};
use blitz_syntax::ParseError;

pub const NULL: u32 = 1;
pub const FALSE: u32 = 1 << 1;
pub const TRUE: u32 = 1 << 2;
pub const BOOL: u32 = FALSE | TRUE;
pub const INT: u32 = 1 << 3;
pub const FLOAT: u32 = 1 << 4;
pub const STRING: u32 = 1 << 5;
pub const ARRAY: u32 = 1 << 6;
pub const OBJECT: u32 = 1 << 7;
pub const CALLABLE: u32 = 1 << 8;
pub const VOID: u32 = 1 << 9;
pub const NEVER: u32 = 1 << 10;
pub const STATIC: u32 = 1 << 11;
pub const MIXED: u32 = NULL | BOOL | INT | FLOAT | STRING | ARRAY | OBJECT;

/// A declared type: built-in members as bits, classes as a union of
/// intersections.
#[derive(Clone, Default, Debug)]
pub struct CType {
    pub mask: u32,
    pub classes: Vec<Vec<Vec<u8>>>,
    /// `iterable` is `Traversable|array` but does not count as a class next to
    /// `object`.
    iterable_only: bool,
}

impl CType {
    pub fn of(mask: u32) -> CType {
        CType { mask, ..CType::default() }
    }

    pub fn has(&self, bits: u32) -> bool {
        self.mask & bits != 0
    }

    pub fn is_class(&self) -> bool {
        !self.classes.is_empty()
    }

    /// `zend_type_to_string`.
    pub fn to_text(&self) -> String {
        let union = self.classes.len() > 1 || (!self.classes.is_empty() && self.mask != 0);
        let mut parts: Vec<String> = self
            .classes
            .iter()
            .map(|names| {
                let joined = names.iter().map(|n| text(n)).collect::<Vec<_>>().join("&");
                if names.len() > 1 && union { format!("({joined})") } else { joined }
            })
            .collect();
        if self.mask == MIXED {
            parts.push("mixed".into());
            return parts.join("|");
        }
        let words = [
            (STATIC, "static"),
            (CALLABLE, "callable"),
            (OBJECT, "object"),
            (ARRAY, "array"),
            (STRING, "string"),
            (INT, "int"),
            (FLOAT, "float"),
        ];
        parts.extend(words.iter().filter(|(bit, _)| self.has(*bit)).map(|(_, w)| w.to_string()));
        if self.mask & BOOL == BOOL {
            parts.push("bool".into());
        } else if self.has(FALSE) {
            parts.push("false".into());
        } else if self.has(TRUE) {
            parts.push("true".into());
        }
        parts.extend([(VOID, "void"), (NEVER, "never")].iter().filter(|(b, _)| self.has(*b)).map(|(_, w)| w.to_string()));
        let joined = parts.join("|");
        if !self.has(NULL) {
            joined
        } else if parts.len() == 1 && !joined.contains(['|', '&']) {
            format!("?{joined}")
        } else {
            parts.push("null".into());
            parts.join("|")
        }
    }
}

fn builtin(name: &[u8]) -> Option<u32> {
    let table: [(&str, u32); 11] = [
        ("null", NULL),
        ("true", TRUE),
        ("false", FALSE),
        ("int", INT),
        ("float", FLOAT),
        ("string", STRING),
        ("bool", BOOL),
        ("void", VOID),
        ("never", NEVER),
        ("object", OBJECT),
        ("mixed", MIXED),
    ];
    table.iter().find(|(w, _)| name.eq_ignore_ascii_case(w.as_bytes())).map(|&(_, bit)| bit)
}

/// The names people mistake for built-in types; the case matters.
fn confusable(name: &[u8]) -> Option<Option<&'static str>> {
    match name {
        b"boolean" => Some(Some("bool")),
        b"integer" => Some(Some("int")),
        b"double" => Some(Some("float")),
        b"resource" => Some(None),
        _ => None,
    }
}

fn same_name(a: &[u8], b: &[u8]) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn contains(names: &[Vec<u8>], wanted: &[u8]) -> bool {
    names.iter().any(|n| same_name(n, wanted))
}

fn intersection_text(names: &[Vec<u8>]) -> String {
    names.iter().map(|n| text(n)).collect::<Vec<_>>().join("&")
}

impl Checker {
    /// `static`, `int`, a class name, ...
    fn single_type(&mut self, t: &Type) -> Result<CType, ParseError> {
        match &t.kind {
            TypeKind::Array => Ok(CType::of(ARRAY)),
            TypeKind::Callable => Ok(CType::of(CALLABLE)),
            TypeKind::Static => {
                if self.class.is_none() && self.scope_known() {
                    return Err(self.error("Cannot use \"static\" when no class scope is active"));
                }
                Ok(CType::of(STATIC))
            }
            TypeKind::Named(name) => self.named_type(name),
            // The parser only nests as PHP's grammar allows.
            _ => Ok(CType::default()),
        }
    }

    fn named_type(&mut self, name: &Name) -> Result<CType, ParseError> {
        // Without the leading `\` or `namespace\`.
        let written = match name.kind {
            NameKind::FullyQualified => &name.written[1..],
            NameKind::Relative => &name.written[b"namespace\\".len()..],
            _ => &name.written[..],
        };
        if same_name(written, b"static") {
            return Err(self.error("Type declaration 'static' must be unqualified"));
        }
        if (same_name(written, b"self") || same_name(written, b"parent")) && name.kind != NameKind::Unqualified {
            let prefix = if name.kind == NameKind::FullyQualified { "\\" } else { "namespace\\" };
            return Err(self.error(format!("'{prefix}{}' is an invalid class name", text(written))));
        }
        let is_iterable = same_name(written, b"iterable");
        let code = if is_iterable { Some(0) } else { builtin(written) };
        if let Some(mask) = code {
            if name.kind != NameKind::Unqualified {
                let lower = text(&written.to_ascii_lowercase());
                return Err(self.error(format!("Type declaration '{lower}' must be unqualified")));
            }
            if is_iterable {
                let classes = vec![vec![b"Traversable".to_vec()]];
                return Ok(CType { mask: ARRAY, classes, iterable_only: true });
            }
            return Ok(CType::of(mask));
        }
        let lower = name.written.to_ascii_lowercase();
        let mut class = name.resolved.clone();
        if lower == b"self" || lower == b"parent" {
            let word = text(&lower);
            self.valid_class_reference(&word)?;
            if let Some(scope) = &self.class
                && self.scope_known()
                && !scope.anonymous
            {
                class = if lower == b"self" { scope.name.clone() } else { scope.parent.clone().unwrap_or(class) };
            }
        } else {
            self.valid_class_name(&class, "a type name")?;
        }
        if name.kind == NameKind::Unqualified
            && let Some(correct) = confusable(&name.written)
            // An import of this very name silences the warning.
            && !self.file.imports_class(&name.written)
        {
            let written = text(&name.written);
            let extra = if self.file.namespace.is_some() { " or import the class with \"use\"" } else { "" };
            let resolved = text(&class);
            let message = match correct {
                Some(correct) => format!(
                    "\"{written}\" will be interpreted as a class name. Did you mean \"{correct}\"? Write \"\\{resolved}\"{extra} to suppress this warning"
                ),
                None => format!(
                    "\"{written}\" is not a supported builtin type and will be interpreted as a class name. Write \"\\{resolved}\"{extra} to suppress this warning"
                ),
            };
            self.warn(Level::CompileWarning, message);
        }
        Ok(CType { mask: 0, classes: vec![vec![class]], iterable_only: false })
    }

    /// `A&B`: only distinct class names.
    fn intersection(&mut self, members: &[Type]) -> Result<Vec<Vec<u8>>, ParseError> {
        let mut names: Vec<Vec<u8>> = Vec::new();
        for member in members {
            let single = self.single_type(member)?;
            if single.iterable_only || !single.is_class() {
                let shown = single.to_text();
                return Err(self.error(format!("Type {shown} cannot be part of an intersection type")));
            }
            let name = single.classes[0][0].clone();
            if same_name(&name, b"self") || same_name(&name, b"parent") {
                return Err(self.error(format!("Type {} cannot be part of an intersection type", text(&name))));
            }
            if contains(&names, &name) {
                return Err(self.error(format!("Duplicate type {} is redundant", text(&name))));
            }
            names.push(name);
        }
        Ok(names)
    }

    fn union(&mut self, members: &[Type]) -> Result<CType, ParseError> {
        let mut result = CType { iterable_only: true, ..CType::default() };
        for member in members {
            if let TypeKind::Intersection(parts) = &member.kind {
                let names = self.intersection(parts)?;
                result.iterable_only = false;
                for other in &result.classes {
                    self.check_redundant(&names, other)?;
                }
                result.classes.push(names);
                continue;
            }
            let single = self.single_type(member)?;
            if single.mask == MIXED {
                return Err(self.error("Type mixed can only be used as a standalone type"));
            }
            if single.is_class() && !single.iterable_only {
                result.iterable_only = false;
            }
            let overlap = result.mask & single.mask;
            if overlap != 0 {
                let shown = CType::of(overlap).to_text();
                return Err(self.error(format!("Duplicate type {shown} is redundant")));
            }
            if (result.has(TRUE) && single.mask == FALSE) || (result.has(FALSE) && single.mask == TRUE) {
                return Err(self.error("Type contains both true and false, bool must be used instead"));
            }
            result.mask |= single.mask;
            for names in single.classes {
                for other in &result.classes {
                    if other.len() > 1 {
                        if contains(other, &names[0]) {
                            return Err(self.error(format!(
                                "Type {} is redundant as it is more restrictive than type {}",
                                intersection_text(other),
                                text(&names[0])
                            )));
                        }
                    } else if same_name(&other[0], &names[0]) {
                        return Err(self.error(format!("Duplicate type {} is redundant", text(&names[0]))));
                    }
                }
                result.classes.push(names);
            }
        }
        let has_class = !result.iterable_only && result.is_class();
        if result.has(OBJECT) && (has_class || result.has(STATIC)) {
            let shown = result.to_text();
            return Err(self.error(format!(
                "Type {shown} contains both object and a class type, which is redundant"
            )));
        }
        Ok(result)
    }

    /// A new intersection against an earlier member of the union.
    fn check_redundant(&self, new: &[Vec<u8>], old: &[Vec<u8>]) -> Check {
        if old.len() == 1 {
            if contains(new, &old[0]) {
                return self.fail(format!(
                    "Type {} is redundant as it is more restrictive than type {}",
                    intersection_text(new),
                    text(&old[0])
                ));
            }
            return Ok(());
        }
        let (small, large) = if old.len() < new.len() { (old, new) } else { (new, old) };
        if small.iter().all(|n| contains(large, n)) {
            let (small_text, large_text) = (intersection_text(small), intersection_text(large));
            if small.len() == large.len() {
                return self.fail(format!("Type {small_text} is redundant with type {large_text}"));
            }
            return self.fail(format!("Type {large_text} is redundant as it is more restrictive than type {small_text}"));
        }
        Ok(())
    }

    /// Compiles a whole type declaration. `force_null` is for a parameter
    /// defaulting to `null`; the second result says it made the type nullable.
    pub fn type_decl(&mut self, t: &Type, force_null: bool) -> Result<(CType, bool), ParseError> {
        let (inner, marked_nullable) = match &t.kind {
            TypeKind::Nullable(inner) => (inner.as_ref(), true),
            _ => (t, false),
        };
        let mut result = match &inner.kind {
            TypeKind::Union(members) => self.union(members)?,
            TypeKind::Intersection(members) => {
                let names = self.intersection(members)?;
                CType { mask: 0, classes: vec![names], iterable_only: false }
            }
            _ => self.single_type(inner)?,
        };
        if result.mask == MIXED && marked_nullable {
            return Err(self.error("Type mixed cannot be marked as nullable since mixed already includes null"));
        }
        if result.has(NULL) && marked_nullable {
            return Err(self.error("null cannot be marked as nullable"));
        }
        let forced = force_null && !marked_nullable && !result.has(NULL);
        if marked_nullable || force_null {
            result.mask |= NULL;
        }
        if result.has(VOID) && (result.is_class() || result.mask != VOID) {
            return Err(self.error("Void can only be used as a standalone type"));
        }
        if result.has(NEVER) && (result.is_class() || result.mask != NEVER) {
            return Err(self.error("never can only be used as a standalone type"));
        }
        Ok((result, forced))
    }
}
