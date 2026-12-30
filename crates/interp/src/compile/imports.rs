//! Namespaces, `use` imports and the symbols a file declares, which must not
//! collide.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::Level;
use super::context::{Check, Checker, text};
use super::names::is_reserved_class_name;
use blitz_syntax::ast::{UseItem, UseKind};
use std::collections::HashMap;

#[derive(Default)]
pub struct FileScope {
    /// The namespace in force; `None` for the global one.
    pub namespace: Option<Vec<u8>>,
    pub in_namespace: bool,
    pub bracketed: bool,
    /// Alias (lower-cased except for constants) to imported name.
    imports: HashMap<(u8, Vec<u8>), Vec<u8>>,
    /// Classes, functions and constants declared so far in this file.
    seen: Vec<(u8, Vec<u8>)>,
}

fn key(kind: UseKind, name: &[u8]) -> (u8, Vec<u8>) {
    match kind {
        UseKind::Class => (0, name.to_ascii_lowercase()),
        UseKind::Function => (1, name.to_ascii_lowercase()),
        UseKind::Constant => (2, name.to_vec()),
    }
}

impl FileScope {
    pub fn imports_class(&self, alias: &[u8]) -> bool {
        self.imports.contains_key(&key(UseKind::Class, alias))
    }

    /// Imports and the symbols they are held against are per namespace
    /// (zend_reset_import_tables).
    pub fn reset_imports(&mut self) {
        self.imports.clear();
        self.seen.clear();
    }

    pub fn in_current_namespace(&self, name: &[u8]) -> Vec<u8> {
        match &self.namespace {
            Some(namespace) => [namespace.as_slice(), b"\\", name].concat(),
            None => name.to_vec(),
        }
    }
}

impl Checker {
    /// Registers a declaration; false if an import already took its short name.
    pub fn declare_symbol(&mut self, kind: UseKind, short: &[u8], full: &[u8]) -> bool {
        self.file.seen.push(key(kind, full));
        match self.file.imports.get(&key(kind, short)) {
            Some(imported) => key(kind, imported) == key(kind, full),
            None => true,
        }
    }

    pub fn use_items(&mut self, items: &[UseItem]) -> Check {
        for item in items {
            self.at(item.span);
            self.use_item(item)?;
        }
        Ok(())
    }

    fn use_item(&mut self, item: &UseItem) -> Check {
        let alias = &item.alias.name;
        let (old, new) = (text(&item.name), text(alias));
        let non_compound = !item.name.contains(&b'\\') && item.name == *alias;
        if non_compound && self.file.namespace.is_none() {
            self.warn(Level::Warning, format!("The use statement with non-compound name '{new}' has no effect"));
        }
        if item.kind == UseKind::Class && is_reserved_class_name(alias) {
            return self.fail(format!("Cannot use {old} as {new} because '{new}' is a special class name"));
        }
        if alias == b"_" || alias.eq_ignore_ascii_case(b"let") || alias.eq_ignore_ascii_case(b"is") {
            match item.kind {
                UseKind::Class => self.deprecated(format!("Using \"{new}\" as a class name is deprecated")),
                UseKind::Constant => {
                    self.deprecated(format!("Using \"{new}\" as a constant name is deprecated since 8.6"));
                }
                UseKind::Function if alias != b"_" => {
                    self.deprecated(format!("Using \"{new}\" as a function name is deprecated since 8.6"));
                }
                UseKind::Function => {}
            }
        }
        let what = match item.kind {
            UseKind::Class => "",
            UseKind::Function => " function",
            UseKind::Constant => " const",
        };
        let in_use = format!("Cannot use{what} {old} as {new} because the name is already in use");
        let local = self.file.in_current_namespace(alias);
        if self.file.seen.contains(&key(item.kind, &local)) && key(item.kind, &item.name) != key(item.kind, &local) {
            return self.fail(in_use);
        }
        if self.file.imports.insert(key(item.kind, alias), item.name.clone()).is_some() {
            return self.fail(in_use);
        }
        Ok(())
    }
}
