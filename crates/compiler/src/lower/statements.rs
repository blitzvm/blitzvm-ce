//! Statements other than the ones that jump around.

use super::{Lowered, Lowering, unsupported};
use crate::bytecode::Instruction;
use blitz_runtime::Value;
use blitz_syntax::ast::*;
use std::rc::Rc;

impl Lowering<'_> {
    /// The statements of a file or a namespace block: classes declared here
    /// may exist before the file runs.
    pub fn top_statements(&mut self, statements: &[Stmt]) -> Lowered {
        for statement in statements {
            match &statement.kind {
                StmtKind::Class(decl) => {
                    let index = self.declare_class(decl)?;
                    self.file.top_classes.push(index);
                    self.code.emit(Instruction::DeclareClass { index }, statement.span.line);
                }
                StmtKind::Namespace { name, body: Some(body) } => {
                    self.namespace = name.as_ref().map(|n| n.name.clone()).unwrap_or_default();
                    self.top_statements(body)?;
                }
                // Declared when the file is compiled, without a tick.
                StmtKind::Function(decl) => self.declare_function(decl)?,
                _ => self.statement(statement)?,
            }
        }
        Ok(())
    }

    pub fn statements(&mut self, statements: &[Stmt]) -> Lowered {
        for statement in statements {
            self.statement(statement)?;
        }
        Ok(())
    }

    pub fn statement(&mut self, statement: &Stmt) -> Lowered {
        let mark = self.code.mark();
        let line = statement.span.line;
        match &statement.kind {
            StmtKind::Expression(expr) => self.discard(expr)?,
            StmtKind::Echo(expressions) => {
                for expr in expressions {
                    let value = self.expression(expr)?;
                    self.code.emit(Instruction::Echo { value }, expr.span.line);
                    // PHP makes a statement of each of a list.
                    self.tick(expr.span.line);
                }
            }
            StmtKind::InlineHtml(text) => {
                let value = self.code.constant(Value::str(text.clone()), line);
                self.code.emit(Instruction::Echo { value }, line);
            }
            StmtKind::Block(statements) => self.statements(statements)?,
            // Top-level functions already exist when the file starts to run.
            StmtKind::Empty | StmtKind::Use(_) | StmtKind::HaltCompiler(_) => {}
            StmtKind::Namespace { name, body } => {
                self.namespace = name.as_ref().map(|n| n.name.clone()).unwrap_or_default();
                if let Some(body) = body {
                    self.statements(body)?;
                }
            }
            StmtKind::Function(decl) => self.declare_function(decl)?,
            StmtKind::If(branches) => self.if_statement(branches)?,
            StmtKind::While { condition, body } => self.while_loop(condition, body)?,
            StmtKind::DoWhile { body, condition } => self.do_while(body, condition)?,
            StmtKind::For { init, condition, step, body } => self.for_loop(init, condition, step, body)?,
            StmtKind::Switch { subject, cases } => self.switch(subject, cases)?,
            StmtKind::Break(levels) => self.jump_out(levels.as_deref(), true, line)?,
            StmtKind::Continue(levels) => self.jump_out(levels.as_deref(), false, line)?,
            StmtKind::Return(value) => self.return_statement(value.as_deref(), line)?,
            StmtKind::Global(variables) => {
                for variable in variables {
                    match &variable.kind {
                        ExprKind::Variable(name) => {
                            let variable = self.code.variable(name);
                            self.code.emit(Instruction::BindGlobal { variable }, line);
                        }
                        ExprKind::VariableVariable(inner) => {
                            let name = self.expression(inner)?;
                            self.code.emit(Instruction::BindGlobalNamed { name }, line);
                        }
                        _ => return unsupported("this global statement", line),
                    }
                    self.tick(line);
                }
            }
            StmtKind::Unset(targets) => {
                for target in targets {
                    self.unset(target)?;
                    self.tick(line);
                }
            }
            StmtKind::Declare { directives, body } => {
                let outer = self.file.ticks;
                self.declare(directives);
                if let Some(body) = body {
                    self.statement(body)?;
                    // A block's ticks end with it.
                    self.file.ticks = outer;
                }
            }
            StmtKind::Static(variables) => self.static_variables(variables, line)?,
            StmtKind::Foreach { subject, key, value, by_ref, body } => {
                self.foreach(subject, key.as_deref(), value, *by_ref, body)?
            }
            StmtKind::Try { body, catches, finally } => self.try_statement(body, catches, finally.as_deref())?,
            StmtKind::Label(label) => self.code.label(&label.name),
            StmtKind::Goto(label) => self.code.goto(&label.name, line),
            StmtKind::Class(decl) => {
                let index = self.declare_class(decl)?;
                self.code.emit(Instruction::DeclareClass { index }, line);
            }
            StmtKind::Const { constants, attributes } => {
                let attributes = (!attributes.is_empty()).then(|| {
                    self.code.attribute_lists.push(Rc::new(attributes.clone()));
                    (self.code.attribute_lists.len() - 1) as u32
                });
                for constant in constants {
                    self.constant = true;
                    let value = self.expression(&constant.value);
                    self.constant = false;
                    let value = value?;
                    let name = self.code.constant_index(Value::str(constant.full_name.clone()));
                    self.code.emit(Instruction::DeclareConstant { name, value, attributes }, constant.name.span.line);
                }
            }
        }
        self.code.release(mark);
        // Blocks and labels are no statements to PHP, and those of a list have
        // ticked one by one.
        if !matches!(
            statement.kind,
            StmtKind::Block(_)
                | StmtKind::Label(_)
                | StmtKind::Empty
                | StmtKind::Echo(_)
                | StmtKind::Global(_)
                | StmtKind::Unset(_)
        ) {
            self.tick(line);
        }
        Ok(())
    }

    fn tick(&mut self, line: u32) {
        let every = self.file.ticks;
        if every > 0 {
            self.code.emit(Instruction::Tick { every }, line);
        }
    }

    fn static_variables(&mut self, variables: &[StaticVar], line: u32) -> Lowered {
        for declared in variables {
            let variable = self.code.variable(&declared.name.name);
            let bind = self.code.emit(Instruction::BindStatic { variable, to: 0 }, line);
            let value = match &declared.default {
                Some(default) => self.expression(default)?,
                None => self.code.constant(Value::Null, line),
            };
            self.code.emit(Instruction::InitStatic { variable, value }, line);
            self.code.land(bind);
        }
        Ok(())
    }

    /// `encoding` changes nothing: source files are read as they are.
    fn declare(&mut self, directives: &[ConstElement]) {
        for directive in directives {
            if directive.name.name.eq_ignore_ascii_case(b"ticks") {
                // Other literals than integers are rare enough to mean none.
                self.file.ticks = match directive.value.kind {
                    ExprKind::Int(every) => u32::try_from(every).unwrap_or(0),
                    _ => 0,
                };
            }
            if directive.name.name.eq_ignore_ascii_case(b"strict_types") {
                self.file.strict_types = matches!(directive.value.kind, ExprKind::Int(1));
            }
        }
    }
}
