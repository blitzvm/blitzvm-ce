//! PHP's name resolution (zend_resolve_class_name and
//! zend_resolve_non_class_name in Zend/zend_compile.c).

use std::collections::HashMap;

use mago_syntax::cst;

use super::Lowerer;
use crate::ast::{Name, NameKind, Span, UseKind};

/// The namespace and imports in force.
#[derive(Default)]
pub(super) struct Scope {
    namespace: Vec<u8>,
    /// Class and namespace imports by lowercased alias.
    classes: HashMap<Vec<u8>, Vec<u8>>,
    functions: HashMap<Vec<u8>, Vec<u8>>,
    /// Constant imports; their aliases are case-sensitive.
    constants: HashMap<Vec<u8>, Vec<u8>>,
}

impl Scope {
    pub(super) fn enter_namespace(&mut self, namespace: Vec<u8>) {
        *self = Scope {
            namespace,
            ..Scope::default()
        };
    }

    pub(super) fn import(&mut self, kind: UseKind, alias: &[u8], name: &[u8]) {
        let (map, key) = match kind {
            UseKind::Class => (&mut self.classes, alias.to_ascii_lowercase()),
            UseKind::Function => (&mut self.functions, alias.to_ascii_lowercase()),
            UseKind::Constant => (&mut self.constants, alias.to_vec()),
        };
        map.insert(key, name.to_vec());
    }

    /// The name a declaration in this namespace gets.
    pub(super) fn qualify(&self, name: &[u8]) -> Vec<u8> {
        if self.namespace.is_empty() {
            return name.to_vec();
        }
        [&self.namespace[..], b"\\", name].concat()
    }

    fn resolve(&self, written: &[u8], use_kind: UseKind, span: Span) -> Name {
        let relative = written.len() > 10 && written[..10].eq_ignore_ascii_case(b"namespace\\");
        let kind = if written.starts_with(b"\\") {
            NameKind::FullyQualified
        } else if relative {
            NameKind::Relative
        } else if written.contains(&b'\\') {
            NameKind::Qualified
        } else {
            NameKind::Unqualified
        };
        let mut fallback = None;
        let resolved = match kind {
            NameKind::FullyQualified => written[1..].to_vec(),
            NameKind::Relative => self.qualify(&written[10..]),
            NameKind::Qualified => {
                // The first part may be an imported namespace or class.
                let slash = written.iter().position(|&b| b == b'\\').unwrap_or(0);
                match self.classes.get(&written[..slash].to_ascii_lowercase()) {
                    Some(import) => [&import[..], &written[slash..]].concat(),
                    None => self.qualify(written),
                }
            }
            NameKind::Unqualified => {
                let import = match use_kind {
                    UseKind::Class => self.classes.get(&written.to_ascii_lowercase()),
                    UseKind::Function => self.functions.get(&written.to_ascii_lowercase()),
                    UseKind::Constant => self.constants.get(written),
                };
                match import {
                    Some(import) => import.clone(),
                    None if use_kind == UseKind::Class => {
                        if is_reserved_class_name(written) {
                            written.to_vec()
                        } else {
                            self.qualify(written)
                        }
                    }
                    None => {
                        if !self.namespace.is_empty() {
                            fallback = Some(written.to_vec());
                        }
                        self.qualify(written)
                    }
                }
            }
        };
        Name {
            written: written.to_vec(),
            kind,
            resolved,
            fallback,
            span,
        }
    }
}

/// Names that are never prefixed with the namespace.
fn is_reserved_class_name(name: &[u8]) -> bool {
    const RESERVED: [&[u8]; 3] = [b"self", b"parent", b"static"];
    RESERVED
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved))
}

impl Lowerer<'_> {
    pub(super) fn class_name(&self, name: &cst::Identifier<'_>) -> Name {
        self.scope
            .resolve(name.value(), UseKind::Class, self.span(name))
    }

    pub(super) fn function_name(&self, name: &cst::Identifier<'_>) -> Name {
        self.scope
            .resolve(name.value(), UseKind::Function, self.span(name))
    }

    pub(super) fn constant_name(&self, name: &cst::Identifier<'_>) -> Name {
        self.scope
            .resolve(name.value(), UseKind::Constant, self.span(name))
    }

    /// `self`, `parent`, `static`, built-in type names, and strings used as
    /// names: all taken as written.
    pub(super) fn literal_name(&self, written: &[u8], span: Span) -> Name {
        let resolved = written.strip_prefix(b"\\").unwrap_or(written);
        Name {
            written: written.to_vec(),
            kind: NameKind::Unqualified,
            resolved: resolved.to_vec(),
            fallback: None,
            span,
        }
    }
}
