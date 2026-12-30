//! Class declarations, and the ways a class is named.

use super::calls::global_name;
use super::{Lowered, Lowering, unsupported};
use crate::bytecode::{ClassOperand, Instruction, Register};
use blitz_syntax::ast::*;
use std::rc::Rc;

impl Lowering<'_> {
    /// Gives a class declaration its index in the unit. A method is compiled
    /// when it is first called, as a program loads many more than it calls.
    /// Under `declare(ticks=N)` it is compiled here, where that is known.
    pub fn declare_class(&mut self, decl: &ClassDecl) -> Lowered<u32> {
        for member in &decl.members {
            match member {
                Member::Method(method) => {
                    if method.body.is_some() && (self.file.with_methods || self.file.ticks > 0) {
                        let function = self.method(method)?;
                        self.file.methods.push(function);
                    }
                }
                _ => {}
            }
        }
        self.file.classes.push(Rc::new(decl.clone()));
        Ok((self.file.classes.len() - 1) as u32)
    }

    pub fn class_operand(&mut self, class: &ClassRef) -> Lowered<ClassOperand> {
        Ok(match class {
            ClassRef::Name(name) => ClassOperand::Name(self.code.name(name)),
            // A `?->` before `::` skips what follows too.
            ClassRef::Expr(expr) => ClassOperand::Value(self.link(expr)?),
        })
    }

    pub fn new_object(&mut self, class: &NewClass, arguments: &[Argument], line: u32) -> Lowered<Register> {
        // PHP counts the line of `new` by where the class is named.
        let line = match class {
            NewClass::Ref(ClassRef::Name(name)) => name.span.line,
            NewClass::Ref(ClassRef::Expr(expr)) => expr.span.line,
            NewClass::Anonymous(_) => line,
        };
        let class = match class {
            // `new $a?->b` does not short-circuit.
            NewClass::Ref(ClassRef::Expr(expr)) => ClassOperand::Value(self.expression(expr)?),
            NewClass::Ref(class) => self.class_operand(class)?,
            NewClass::Anonymous(decl) => ClassOperand::Anonymous(self.declare_class(decl)?),
        };
        let dst = self.code.temporary();
        self.code.emit(Instruction::InitNew { dst, class }, line);
        for argument in arguments {
            self.send(argument)?;
        }
        self.code.emit(Instruction::Call { dst: None }, line);
        Ok(dst)
    }

    pub fn clone_object(&mut self, arguments: &[Argument], line: u32) -> Lowered<Register> {
        let simple = arguments
            .iter()
            .all(|a| matches!(a.kind, ArgumentKind::Positional(_) | ArgumentKind::Named { .. }));
        if !simple {
            // `clone(...)` and spread arguments go through the function.
            let name = self.code.name(&global_name(b"clone", Span::default()));
            self.code.emit(Instruction::InitFunction { name }, line);
            return self.finish_call(arguments, line);
        }
        let mut object = None;
        let mut with = None;
        for (i, argument) in arguments.iter().enumerate() {
            let (name, expr) = match &argument.kind {
                ArgumentKind::Positional(expr) => (None, expr),
                ArgumentKind::Named { name, value } => (Some(name.name.as_slice()), value),
                _ => return unsupported("this argument of clone", line),
            };
            let value = self.expression(expr)?;
            match name {
                Some(b"withProperties") => with = Some(value),
                None if i > 0 => with = Some(value),
                _ => object = Some(value),
            }
        }
        let Some(object) = object else {
            return unsupported("clone without an object", line);
        };
        let dst = self.code.temporary();
        self.code.emit(Instruction::Clone { dst, object, with }, line);
        Ok(dst)
    }
}
