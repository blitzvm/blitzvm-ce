//! `declare`, `namespace`, `const` and `__halt_compiler`: where they may stand.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::Level;
use super::context::{Check, Checker, text};
use blitz_syntax::ast::*;

impl Checker {
    /// Whether only `declare` statements (and, with `allow_empty`, lone `;`)
    /// come before this statement of the file.
    fn is_first(file: &[Stmt], statement: &Stmt, allow_empty: bool) -> bool {
        for other in file {
            if std::ptr::eq(other, statement) {
                return true;
            }
            match other.kind {
                StmtKind::Declare { .. } => {}
                _ if allow_empty && is_nothing(other) => {}
                _ => break,
            }
        }
        false
    }

    pub fn declare(&mut self, file: &[Stmt], statement: &Stmt) -> Check {
        let StmtKind::Declare { directives, body } = &statement.kind else {
            return Ok(());
        };
        // PHP handles `encoding` while it is still parsing.
        for directive in directives {
            if directive.name.name.eq_ignore_ascii_case(b"encoding") {
                self.line = directive.value.span.line;
                if !is_literal(&directive.value) {
                    return self.fail("Encoding must be a literal");
                }
                if !self.multibyte {
                    self.warn(
                        Level::CompileWarning,
                        "declare(encoding=...) ignored because Zend multibyte feature is turned off by settings",
                    );
                }
            }
        }
        for directive in directives {
            self.at(statement.span);
            let name = &directive.name.name;
            if !is_literal(&directive.value) {
                return self.fail(format!("declare({}) value must be a literal", text(name)));
            }
            if name.eq_ignore_ascii_case(b"ticks") {
                continue;
            }
            if name.eq_ignore_ascii_case(b"encoding") {
                if !Self::is_first(file, statement, false) {
                    return self.fail("Encoding declaration pragma must be the very first statement in the script");
                }
            } else if name.eq_ignore_ascii_case(b"strict_types") {
                if !Self::is_first(file, statement, true) {
                    return self.fail("strict_types declaration must be the very first statement in the script");
                }
                if body.is_some() {
                    return self.fail("strict_types declaration must not use block mode");
                }
                if !matches!(directive.value.kind, ExprKind::Int(0 | 1)) {
                    return self.fail("strict_types declaration must have 0 or 1 as its value");
                }
            } else {
                self.warn(Level::CompileWarning, format!("Unsupported declare '{}'", text(name)));
            }
        }
        match body {
            Some(body) => self.statement(file, body),
            None => Ok(()),
        }
    }

    pub fn namespace(&mut self, file: &[Stmt], statement: &Stmt) -> Check {
        let StmtKind::Namespace { name, body } = &statement.kind else {
            return Ok(());
        };
        let bracketed = body.is_some();
        let mixed = "Cannot mix bracketed namespace declarations with unbracketed namespace declarations";
        if !self.file.bracketed {
            if self.file.namespace.is_some() && bracketed {
                return self.fail(mixed);
            }
        } else if !bracketed {
            return self.fail(mixed);
        } else if self.file.in_namespace {
            return self.fail("Namespace declarations cannot be nested");
        }
        let is_first = if bracketed { !self.file.bracketed } else { self.file.namespace.is_none() };
        if is_first && !Self::is_first(file, statement, true) {
            return self.fail(
                "Namespace declaration statement has to be the very first statement or after any declare call in the script",
            );
        }
        if let Some(name) = name
            && name.name.eq_ignore_ascii_case(b"namespace")
        {
            return self.fail(format!("Cannot use '{}' as namespace name", text(&name.name)));
        }
        self.file.namespace = name.as_ref().map(|n| n.name.clone());
        self.file.reset_imports();
        self.file.in_namespace = true;
        self.file.bracketed |= bracketed;
        if let Some(body) = body {
            for inner in body {
                self.top_statement(file, inner)?;
            }
            self.file.in_namespace = false;
            self.file.namespace = None;
            self.file.reset_imports();
        }
        Ok(())
    }

    pub fn constants(&mut self, constants: &[ConstElement], attributes: &[Attribute]) -> Check {
        for constant in constants {
            self.constant_expression(&constant.value, true)?;
            let name = &constant.name.name;
            if [&b"true"[..], b"false", b"null"].iter().any(|w| name.eq_ignore_ascii_case(w)) {
                return self.fail(format!("Cannot redeclare constant '{}'", text(name)));
            }
            if !self.declare_symbol(UseKind::Constant, name, &constant.full_name) {
                return self.fail(format!(
                    "Cannot declare const {} because the name is already in use",
                    text(&constant.full_name)
                ));
            }
        }
        if !attributes.is_empty() && constants.len() > 1 {
            return self.fail("Cannot apply attributes to multiple constants at once");
        }
        self.attributes(attributes, super::attributes::Target::Constant)
    }

    pub fn halt_compiler(&self) -> Check {
        if self.file.bracketed && self.file.in_namespace {
            return self.fail("__HALT_COMPILER() can only be used from the outermost scope");
        }
        Ok(())
    }
}

fn is_literal(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::Int(_) | ExprKind::String(_) | ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Null)
}

/// A lone `;`, or the closing tag, which PHP reads as one.
pub fn is_nothing(statement: &Stmt) -> bool {
    match &statement.kind {
        StmtKind::Empty => true,
        StmtKind::InlineHtml(text) => text.is_empty(),
        _ => false,
    }
}
