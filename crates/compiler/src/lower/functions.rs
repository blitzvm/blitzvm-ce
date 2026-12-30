//! Function declarations, parameters' defaults and `return`.

use super::places::is_writable;
use super::{FileLowering, Lowered, Lowering};
use crate::bytecode::{Capture, Function, Instruction, Register};
use crate::emit::Builder;
use blitz_runtime::Value;
use blitz_syntax::ast::*;
use std::rc::Rc;

/// Compiles the functions that exist before the file runs: those written
/// directly at its top level.
pub fn hoist(file: &mut FileLowering, statements: &[Stmt]) -> Lowered<Vec<u32>> {
    let mut declarations = Vec::new();
    top_level(statements, &mut Vec::new(), &mut declarations);
    let mut hoisted = Vec::new();
    for (namespace, decl) in &declarations {
        let function = lower_function(file, decl, namespace)?;
        hoisted.push(file.functions.len() as u32);
        file.functions.push(function);
    }
    Ok(hoisted)
}

/// The function takes the first place in the unit; its closures follow.
pub fn lower_alone(file: &mut FileLowering, decl: &Rc<FunctionDecl>, namespace: &[u8]) -> Lowered {
    // The closures inside are numbered while it is lowered, after its place.
    let placeholder = Builder::default().finish(None, Vec::new());
    file.functions.push(Rc::new(placeholder));
    file.functions[0] = lower_function(file, decl, namespace)?;
    Ok(())
}

fn top_level<'a>(statements: &'a [Stmt], namespace: &mut Vec<u8>, out: &mut Vec<(Vec<u8>, &'a Rc<FunctionDecl>)>) {
    for statement in statements {
        match &statement.kind {
            StmtKind::Function(decl) => out.push((namespace.clone(), decl)),
            StmtKind::Namespace { name, body } => {
                *namespace = name.as_ref().map(|n| n.name.clone()).unwrap_or_default();
                if let Some(body) = body {
                    top_level(body, namespace, out);
                }
            }
            _ => {}
        }
    }
}

fn lower_function(file: &mut FileLowering, decl: &Rc<FunctionDecl>, namespace: &[u8]) -> Lowered<Rc<Function>> {
    let mut function = Lowering { file, code: Builder::default(), namespace: namespace.to_vec(), short: Vec::new(), by_reference: decl.returns_ref, generator: decl.is_generator, constant: false, unsetting: false };
    // The parameters are the first variables, in order.
    for parameter in &decl.parameters {
        function.code.variable(&parameter.name.name);
    }
    for (index, parameter) in decl.parameters.iter().enumerate() {
        if let Some(default) = &parameter.default {
            let index = index as u32;
            let jump = Instruction::JumpIfPassed { parameter: index, to: 0 };
            let passed = function.code.emit(jump, parameter.span.line);
            function.constant = true;
            let value = function.expression(default)?;
            function.constant = false;
            function.code.emit(Instruction::SetDefault { parameter: index, value }, parameter.span.line);
            function.code.land(passed);
        }
    }
    function.statements(decl.body.as_deref().unwrap_or_default())?;
    let value = function.code.constant(Value::Null, decl.span.end_line);
    function.code.emit(Instruction::ReturnNone { value }, decl.span.end_line);
    Ok(Rc::new(function.code.finish(Some(decl.clone()), namespace.to_vec())))
}

impl Lowering<'_> {
    pub fn method(&mut self, decl: &Rc<FunctionDecl>) -> Lowered<Rc<Function>> {
        lower_function(self.file, decl, &self.namespace)
    }

    /// `function () use (…) {}` and `fn () => …`. An arrow function takes
    /// with it every variable it mentions.
    pub fn closure(&mut self, decl: &Rc<FunctionDecl>, arrow: bool) -> Lowered<Register> {
        let line = decl.span.line;
        let function = lower_function(self.file, decl, &self.namespace)?;
        let mut captures = Vec::new();
        for used in &decl.uses {
            let variable = self.variable(&used.name.name, line)?;
            captures.push(Capture { variable, by_ref: used.by_ref, written: true });
        }
        if arrow {
            for name in function.variables.iter().skip(decl.parameters.len()) {
                let variable = self.variable(name, line)?;
                captures.push(Capture { variable, by_ref: false, written: false });
            }
        }
        let index = self.file.functions.len() as u32;
        self.file.functions.push(function);
        let dst = self.code.temporary();
        self.code.emit(Instruction::MakeClosure { dst, function: index, captures }, line);
        Ok(dst)
    }

    /// A function declared inside a block or a function exists once the
    /// statement has run. The top-level ones are already there.
    pub fn declare_function(&mut self, decl: &Rc<FunctionDecl>) -> Lowered {
        if self.file.functions.iter().any(|f| f.decl.as_ref().is_some_and(|d| Rc::ptr_eq(d, decl))) {
            return Ok(());
        }
        let function = lower_function(self.file, decl, &self.namespace)?;
        let index = self.file.functions.len() as u32;
        self.file.functions.push(function);
        self.code.emit(Instruction::DeclareFunction { index }, decl.span.line);
        Ok(())
    }

    /// `return value` of a function that hands out the storage.
    fn return_reference(&mut self, value: &Expr, line: u32) -> Lowered {
        // `$this` is a variable too, so nothing is remarked on it.
        let this = matches!(&value.kind, ExprKind::Variable(name) if name == b"this");
        let mut place = match is_writable(value) {
            true => self.place(value)?,
            false if this => {
                let held = self.code.temporary();
                self.code.emit(Instruction::ReferenceThis { dst: held }, line);
                held
            }
            false => self.expression(value)?,
        };
        if self.code.finallies.is_empty() {
            self.leave_loops(0, line);
        } else {
            // The storage is taken before the finally blocks run.
            let held = self.code.temporary();
            self.code.emit(Instruction::MakeReference { dst: held, place }, line);
            self.leave_loops(0, line);
            place = held;
        }
        self.code.emit(Instruction::ReturnReference { place }, line);
        Ok(())
    }

    pub fn return_statement(&mut self, value: Option<&Expr>, line: u32) -> Lowered {
        let by_reference = self.by_reference && !self.generator;
        match value {
            Some(expr) if by_reference => self.return_reference(expr, line)?,
            Some(expr) => {
                let value = self.expression(expr)?;
                if self.code.finallies.is_empty() {
                    self.leave_loops(0, line);
                    self.code.emit(Instruction::Return { value }, line);
                } else {
                    // The value is taken before the finally blocks run.
                    let held = self.code.temporary();
                    self.code.emit(Instruction::Copy { dst: held, source: value }, line);
                    // A wrong type is thrown where the `return` stands.
                    self.code.emit(Instruction::VerifyReturn { value: held }, line);
                    self.leave_loops(0, line);
                    self.code.emit(Instruction::Return { value: held }, line);
                }
            }
            None => {
                if by_reference {
                    // PHP returns a null of its own, which it remarks on.
                    let null = self.code.constant(Value::Null, line);
                    let held = self.code.temporary();
                    self.code.emit(Instruction::Copy { dst: held, source: null }, line);
                    self.leave_loops(0, line);
                    self.code.emit(Instruction::ReturnReference { place: held }, line);
                    return Ok(());
                }
                self.leave_loops(0, line);
                self.return_constant(Value::Null, line);
            }
        }
        Ok(())
    }

    pub fn return_constant(&mut self, value: Value, line: u32) {
        let value = self.code.constant(value, line);
        self.code.emit(Instruction::Return { value }, line);
    }
}
