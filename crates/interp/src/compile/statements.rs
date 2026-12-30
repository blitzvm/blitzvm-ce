//! Statements: loops and jumps, `return`, and the statements that bind
//! variables.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::context::{Check, Checker, Loop, text};
use super::directives::is_nothing;
use super::write::Access;
use super::Level;
use blitz_syntax::ast::*;
use super::write::{is_call, is_short_circuited, is_writable_kind};
use std::collections::HashMap;

impl Checker {
    /// A statement of the file or of a namespace block, where functions and
    /// classes are declared unconditionally.
    pub fn top_statement(&mut self, file: &[Stmt], statement: &Stmt) -> Check {
        match &statement.kind {
            StmtKind::Namespace { .. } => {
                self.at(statement.span);
                self.namespace(file, statement)
            }
            _ => {
                self.statement(file, statement)?;
                let exempt = matches!(statement.kind, StmtKind::HaltCompiler(_)) || is_nothing(statement);
                if self.file.bracketed && !self.file.in_namespace && !exempt {
                    return self.fail("No code may exist outside of namespace {}");
                }
                Ok(())
            }
        }
    }

    pub fn statements(&mut self, file: &[Stmt], body: &[Stmt]) -> Check {
        body.iter().try_for_each(|s| self.statement(file, s))
    }

    pub fn statement(&mut self, file: &[Stmt], s: &Stmt) -> Check {
        self.at(s.span);
        match &s.kind {
            StmtKind::Expression(e) => self.expression_statement(e),
            StmtKind::Echo(list) => list.iter().try_for_each(|e| self.expr(e)),
            StmtKind::Block(body) => self.statements(file, body),
            StmtKind::If(branches) => {
                for branch in branches {
                    if let Some(condition) = &branch.condition {
                        self.expr(condition)?;
                    }
                    self.statement(file, &branch.body)?;
                }
                Ok(())
            }
            StmtKind::While { condition, body } => {
                self.loop_body(file, body, false)?;
                self.expr(condition)
            }
            StmtKind::DoWhile { condition, body } => {
                self.loop_body(file, body, false)?;
                self.expr(condition)
            }
            StmtKind::For { init, condition, step, body } => {
                init.iter().try_for_each(|e| self.expression_statement(e))?;
                condition.iter().try_for_each(|e| self.expr(e))?;
                self.loop_body(file, body, false)?;
                step.iter().try_for_each(|e| self.expression_statement(e))
            }
            StmtKind::Foreach { subject, key, value, by_ref, body } => {
                self.foreach(subject, key.as_deref(), value, *by_ref)?;
                self.loop_body(file, body, false)
            }
            StmtKind::Switch { subject, cases } => self.switch(file, subject, cases),
            StmtKind::Break(depth) => self.jump_out(depth.as_deref(), "break"),
            StmtKind::Continue(depth) => self.jump_out(depth.as_deref(), "continue"),
            StmtKind::Return(value) => self.return_statement(value.as_deref()),
            StmtKind::Global(list) => list.iter().try_for_each(|e| self.global(e)),
            StmtKind::Static(variables) => variables.iter().try_for_each(|v| self.static_variable(v)),
            StmtKind::Unset(list) => list.iter().try_for_each(|e| self.unset(e)),
            StmtKind::Declare { .. } => self.declare(file, s),
            StmtKind::Try { body, catches, finally } => self.try_statement(file, body, catches, finally.as_deref()),
            StmtKind::Function(decl) => self.function_declaration(decl),
            StmtKind::Class(decl) => self.class_declaration(decl),
            StmtKind::Const { constants, attributes } => self.constants(constants, attributes),
            StmtKind::Namespace { .. } => self.namespace(file, s),
            StmtKind::Use(items) => self.use_items(items),
            StmtKind::HaltCompiler(_) => self.halt_compiler(),
            // `goto` and labels are checked once the whole function is known.
            StmtKind::InlineHtml(_) | StmtKind::Empty | StmtKind::Goto(_) | StmtKind::Label(_) => Ok(()),
        }
    }

    /// An expression whose value is thrown away, where `(void)` may stand.
    fn expression_statement(&mut self, e: &Expr) -> Check {
        match &e.kind {
            ExprKind::Cast { kind: CastKind::Void, operand } => self.expr(operand),
            _ => self.expr(e),
        }
    }

    fn loop_body(&mut self, file: &[Stmt], body: &Stmt, is_switch: bool) -> Check {
        self.enter_loop(is_switch);
        let result = self.statement(file, body);
        self.function.loops.pop();
        result
    }

    fn enter_loop(&mut self, is_switch: bool) {
        let finally_depth = self.function.finally_depth;
        self.function.loops.push(Loop { is_switch, finally_depth });
    }

    fn foreach(&mut self, subject: &Expr, key: Option<&Expr>, value: &Expr, by_ref: bool) -> Check {
        if let Some(key) = key {
            match &key.kind {
                ExprKind::Array { .. } => return self.fail("Cannot use list as key element"),
                _ => {}
            }
        }
        if by_ref && is_writable_kind(subject) {
            self.write(subject, Access::Write)?;
        } else {
            self.expr(subject)?;
        }
        match &value.kind {
            ExprKind::Variable(name) if name == b"this" => return self.fail("Cannot re-assign $this"),
            ExprKind::Array { syntax, items } => self.destructure(*syntax, items)?,
            _ => {
                if is_writable_kind(value) {
                    self.ensure_writable(value)?;
                }
                self.write(value, Access::Write)?
            }
        }
        match key {
            Some(key) => self.assign_target(key),
            None => Ok(()),
        }
    }

    fn switch(&mut self, file: &[Stmt], subject: &Expr, cases: &[SwitchCase]) -> Check {
        self.expr(subject)?;
        self.enter_loop(true);
        let mut has_default = false;
        for case in cases {
            if case.semicolon {
                self.at(case.span);
                self.deprecated("Case statements followed by a semicolon (;) are deprecated, use a colon (:) instead");
            }
            match &case.condition {
                Some(condition) => self.expr(condition)?,
                None if has_default => {
                    self.at(case.span);
                    return self.fail("Switch statements may only contain one default clause");
                }
                None => has_default = true,
            }
        }
        for case in cases {
            self.statements(file, &case.body)?;
        }
        self.function.loops.pop();
        Ok(())
    }

    /// `break n` and `continue n`.
    fn jump_out(&mut self, depth: Option<&Expr>, word: &str) -> Check {
        let depth = match depth.map(|d| &d.kind) {
            None => 1,
            Some(ExprKind::Int(n)) if *n >= 1 => *n as usize,
            Some(ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::String(_)) => {
                return self.fail(format!("'{word}' operator accepts only positive integers"));
            }
            Some(_) => {
                return self.fail(format!("'{word}' operator with non-integer operand is no longer supported"));
            }
        };
        let loops = &self.function.loops;
        if loops.is_empty() {
            return self.fail(format!("'{word}' not in the 'loop' or 'switch' context"));
        }
        if depth > loops.len() {
            let plural = if depth == 1 { "" } else { "s" };
            return self.fail(format!("Cannot '{word}' {depth} level{plural}"));
        }
        let target = loops[loops.len() - depth];
        let outermost = depth == loops.len();
        if target.finally_depth < self.function.finally_depth {
            return self.fail("jump out of a finally block is disallowed");
        }
        if word == "continue" && target.is_switch {
            let shown = if depth == 1 { String::new() } else { format!(" {depth}") };
            let mut message = format!("\"continue{shown}\" targeting switch is equivalent to \"break{shown}\"");
            if !outermost {
                message += &format!(". Did you mean to use \"continue {}\"?", depth + 1);
            }
            self.warn(Level::Warning, message);
        }
        Ok(())
    }

    fn return_statement(&mut self, value: Option<&Expr>) -> Check {
        if let Some(value) = value {
            if self.function.returns_ref && !self.function.is_generator && is_writable_kind(value) {
                if is_short_circuited(value) {
                    return self.fail("Cannot take reference of a nullsafe chain");
                }
                // A call is compiled as any other; only what is taken out
                // of one is written to (zend_compile_return).
                if is_call(value) {
                    self.expr(value)?;
                } else {
                    self.write(value, Access::Write)?;
                }
            } else {
                self.expr(value)?;
            }
            if self.class.is_some() {
                let name = self.function.name.as_deref().unwrap_or_default();
                if name.eq_ignore_ascii_case(b"__construct") {
                    self.deprecated("Returning a value from a constructor is deprecated");
                } else if name.eq_ignore_ascii_case(b"__destruct") {
                    self.deprecated("Returning a value from a destructor is deprecated");
                }
            }
        }
        if self.function.finally_depth > 0 {
            self.deprecated("Returning from a finally block is deprecated");
        }
        if self.function.is_generator {
            return Ok(());
        }
        self.return_type_allows(value)
    }

    /// What `return` may look like given the declared return type.
    fn return_type_allows(&self, value: Option<&Expr>) -> Check {
        let Some(declared) = &self.function.return_type else {
            return Ok(());
        };
        let word = self.function_word();
        if declared.has(super::types::VOID) {
            return match value.map(|v| &v.kind) {
                None => Ok(()),
                Some(ExprKind::Null) => self.fail(format!(
                    "A void {word} must not return a value (did you mean \"return;\" instead of \"return null;\"?)"
                )),
                Some(_) => self.fail(format!("A void {word} must not return a value")),
            };
        }
        if declared.has(super::types::NEVER) {
            return self.fail(format!("A never-returning {word} must not return"));
        }
        if value.is_some() {
            return Ok(());
        }
        if declared.has(super::types::NULL) {
            self.fail(format!(
                "A {word} with return type must return a value (did you mean \"return null;\" instead of \"return;\"?)"
            ))
        } else {
            self.fail(format!("A {word} with return type must return a value"))
        }
    }

    fn try_statement(&mut self, file: &[Stmt], body: &[Stmt], catches: &[Catch], finally: Option<&[Stmt]>) -> Check {
        if catches.is_empty() && finally.is_none() {
            return self.fail("Cannot use try without catch or finally");
        }
        self.statements(file, body)?;
        for catch in catches {
            self.at(catch.span);
            for class in &catch.types {
                if class.written.eq_ignore_ascii_case(b"static") {
                    return self.fail("Bad class name in the catch statement");
                }
            }
            if catch.variable.as_ref().is_some_and(|v| v.name == b"this") {
                return self.fail("Cannot re-assign $this");
            }
            self.statements(file, &catch.body)?;
        }
        if let Some(finally) = finally {
            self.function.finally_depth += 1;
            self.statements(file, finally)?;
            self.function.finally_depth -= 1;
        }
        Ok(())
    }

    fn global(&mut self, e: &Expr) -> Check {
        match &e.kind {
            ExprKind::Variable(name) if name == b"this" => self.fail("Cannot use $this as global variable"),
            ExprKind::VariableVariable(inner) => self.expr(inner),
            _ => Ok(()),
        }
    }

    fn static_variable(&mut self, variable: &StaticVar) -> Check {
        let name = &variable.name.name;
        if name == b"this" {
            return self.fail("Cannot use $this as static variable");
        }
        if self.function.statics.contains(name) {
            return self.fail(format!("Duplicate declaration of static variable ${}", text(name)));
        }
        self.function.statics.push(name.clone());
        match &variable.default {
            Some(default) => self.expr(default),
            None => Ok(()),
        }
    }

    fn unset(&mut self, e: &Expr) -> Check {
        match &e.kind {
            ExprKind::Variable(name) if name == b"this" => self.fail("Cannot unset $this"),
            ExprKind::Variable(name) if name == b"GLOBALS" => self.ensure_writable(e),
            ExprKind::Call { .. } | ExprKind::MethodCall { .. } | ExprKind::StaticCall { .. } | ExprKind::Pipe { .. } => {
                self.ensure_writable(e)
            }
            _ if is_short_circuited(e) => self.ensure_writable(e),
            _ => self.write(e, Access::Unset),
        }
    }

    /// `goto` may not enter a loop, nor cross the border of a `finally` block.
    pub fn check_gotos(&mut self, body: &[Stmt]) -> Check {
        let mut jumps = super::jumps::Jumps::default();
        jumps.collect(body);
        if let Some((line, label)) = jumps.duplicate {
            self.line = line;
            return self.fail(format!("Label '{}' already defined", text(&label)));
        }
        let labels: HashMap<_, _> = jumps.labels.into_iter().collect();
        for (line, label, from_loops, from_finally) in jumps.gotos {
            self.line = line;
            let Some((to_loops, to_finally)) = labels.get(&label) else {
                return self.fail(format!("'goto' to undefined label '{}'", text(&label)));
            };
            if !from_loops.starts_with(to_loops) {
                return self.fail("'goto' into loop or switch statement is disallowed");
            }
            if *to_finally != from_finally {
                if from_finally.starts_with(to_finally) {
                    return self.fail("jump out of a finally block is disallowed");
                }
                return self.fail("jump into a finally block is disallowed");
            }
        }
        Ok(())
    }
}
