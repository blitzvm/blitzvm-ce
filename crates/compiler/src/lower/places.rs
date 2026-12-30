//! Places: what is written to, referred to or unset. Each step is one
//! instruction, so keys and names are evaluated once, left to right.

use super::{Lowered, Lowering, unsupported};
use crate::bytecode::{Instruction, Register};
use blitz_runtime::Value;
use blitz_syntax::ast::*;

pub fn is_globals(expr: &Expr) -> bool {
    matches!(&expr.kind, ExprKind::Variable(name) if name == b"GLOBALS")
}

/// Whether an expression names something that can be written to.
pub fn is_writable(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Variable(name) => name != b"this" && name != b"GLOBALS",
        ExprKind::Index { .. } | ExprKind::Property { .. } | ExprKind::StaticProperty { .. } => true,
        ExprKind::VariableVariable(_) => true,
        ExprKind::Parenthesized(inner) => is_writable(inner),
        _ => false,
    }
}

impl Lowering<'_> {
    fn static_property_place(&mut self, class: &ClassRef, property: &Expr, assigned: bool, line: u32) -> Lowered<Register> {
        let class = self.class_operand(class)?;
        let member = self.static_member(property)?;
        let dst = self.code.temporary();
        let unset = self.unsetting;
        self.code.emit(Instruction::PlaceStaticProperty { dst, class, member, assigned, unset }, line);
        Ok(dst)
    }

    /// The place `=` writes to.
    pub fn assigned_place(&mut self, target: &Expr) -> Lowered<Register> {
        match &target.kind {
            ExprKind::StaticProperty { class, property } => self.static_property_place(class, property, true, target.span.line),
            _ => self.place(target),
        }
    }

    /// The register to write to: a variable, or a temporary with the place. A
    /// call or `new` gives a value to write into.
    pub fn place(&mut self, expr: &Expr) -> Lowered<Register> {
        let line = expr.span.line;
        Ok(match &expr.kind {
            ExprKind::Variable(name) if name != b"GLOBALS" => self.variable(name, line)?,
            ExprKind::Index { base, index: Some(index) } if is_globals(base) => {
                let name = self.expression(index)?;
                let dst = self.code.temporary();
                self.code.emit(Instruction::PlaceGlobal { dst, name }, line);
                dst
            }
            ExprKind::Index { base, index } => {
                let base = self.place(base)?;
                let dst = self.code.temporary();
                match index {
                    Some(index) => {
                        let key = self.expression(index)?;
                        self.code.emit(Instruction::PlaceElement { dst, base, key }, line);
                    }
                    None => {
                        self.code.emit(Instruction::PlaceAppend { dst, base }, line);
                    }
                }
                dst
            }
            ExprKind::Property { object, name, nullsafe: false } => {
                let object = self.place(object)?;
                let member = self.member(name, line)?;
                let dst = self.code.temporary();
                self.code.emit(Instruction::PlaceProperty { dst, object, member }, line);
                dst
            }
            ExprKind::StaticProperty { class, property } => {
                self.static_property_place(class, property, false, line)?
            }
            ExprKind::Parenthesized(inner) => self.place(inner)?,
            ExprKind::VariableVariable(inner) => {
                let name = self.expression(inner)?;
                let dst = self.code.temporary();
                self.code.emit(Instruction::PlaceVariable { dst, name }, line);
                dst
            }
            ExprKind::Call { .. }
            | ExprKind::MethodCall { .. }
            | ExprKind::StaticCall { .. }
            | ExprKind::New { .. } => self.expression(expr)?,
            // A constant or another value: what is written goes nowhere.
            _ => self.expression(expr)?,
        })
    }

    /// The place an `unset` goes into.
    fn unset_place(&mut self, expr: &Expr) -> Lowered<Register> {
        let outer = std::mem::replace(&mut self.unsetting, true);
        let place = self.place(expr);
        self.unsetting = outer;
        place
    }

    /// The name after `->` or `::`, in a register.
    pub fn member(&mut self, name: &MemberName, line: u32) -> Lowered<Register> {
        match name {
            MemberName::Identifier(identifier) => Ok(self.code.constant(Value::str(identifier.name.clone()), line)),
            MemberName::Expr(expr) => self.expression(expr),
        }
    }

    /// The name of `X::$name`, in a register.
    pub fn static_member(&mut self, property: &Expr) -> Lowered<Register> {
        match &property.kind {
            ExprKind::Variable(name) => Ok(self.code.constant(Value::str(name.clone()), property.span.line)),
            ExprKind::VariableVariable(inner) => self.expression(inner),
            _ => self.expression(property),
        }
    }

    pub fn unset(&mut self, target: &Expr) -> Lowered {
        let line = target.span.line;
        match &target.kind {
            ExprKind::Variable(name) => {
                let variable = self.variable(name, line)?;
                self.code.emit(Instruction::UnsetVariable { variable }, line);
            }
            ExprKind::Index { base, index: Some(index) } if is_globals(base) => {
                let name = self.expression(index)?;
                self.code.emit(Instruction::UnsetGlobal { name }, line);
            }
            ExprKind::Index { base, index: Some(index) } => {
                self.warn_undefined_base(target, true, line)?;
                let base = self.unset_place(base)?;
                let key = self.expression(index)?;
                self.code.emit(Instruction::UnsetElement { base, key }, line);
            }
            ExprKind::Property { object, name, nullsafe: false } => {
                let object = self.unset_place(object)?;
                let member = self.member(name, line)?;
                self.code.emit(Instruction::UnsetProperty { object, member }, line);
            }
            ExprKind::VariableVariable(inner) => {
                let name = self.expression(inner)?;
                self.code.emit(Instruction::UnsetNamed { name }, line);
            }
            ExprKind::StaticProperty { class, property } => {
                let class = self.class_operand(class)?;
                let name = self.static_member(property)?;
                self.code.emit(Instruction::UnsetStaticProperty { class, name }, line);
            }
            _ => return unsupported("unset of this expression", line),
        }
        Ok(())
    }

    /// An expression read for `??`, `isset` and `empty`: nothing undefined is
    /// reported.
    pub fn quiet(&mut self, expr: &Expr) -> Lowered<Register> {
        self.chain(Value::Null, expr.span.line, |lowering| lowering.quiet_link(expr))
    }

    /// The base of an element that is asked about, and its key. A variable is
    /// read once the key has been computed (`ZEND_FETCH_DIM_IS` on a CV).
    fn quiet_base_and_key(&mut self, base: &Expr, index: &Expr) -> Lowered<(Register, Register)> {
        if matches!(&base.kind, ExprKind::Variable(name) if name != b"this" && name != b"GLOBALS") {
            let key = self.expression(index)?;
            Ok((self.quiet_link(base)?, key))
        } else {
            let base = self.quiet_container(base)?;
            Ok((base, self.expression(index)?))
        }
    }

    /// What an element or property is asked of. `$this` must be there, also
    /// where nothing undefined is reported (`ZEND_FETCH_THIS`).
    fn quiet_container(&mut self, expr: &Expr) -> Lowered<Register> {
        match &expr.kind {
            ExprKind::Variable(name) if name == b"this" => self.variable(name, expr.span.line),
            _ => self.quiet_link(expr),
        }
    }

    fn quiet_link(&mut self, expr: &Expr) -> Lowered<Register> {
        let line = expr.span.line;
        let dst;
        let instruction = match &expr.kind {
            ExprKind::Variable(name) if name != b"this" && name != b"GLOBALS" => {
                let variable = self.variable(name, line)?;
                dst = self.code.temporary();
                Instruction::QuietVariable { dst, variable }
            }
            ExprKind::Variable(name) if name == b"this" => {
                dst = self.code.temporary();
                Instruction::QuietThis { dst }
            }
            ExprKind::Index { base, index: Some(index) } if is_globals(base) => {
                let name = self.expression(index)?;
                dst = self.code.temporary();
                Instruction::QuietGlobal { dst, name }
            }
            ExprKind::VariableVariable(inner) => {
                let name = self.expression(inner)?;
                dst = self.code.temporary();
                Instruction::QuietNamed { dst, name }
            }
            ExprKind::Index { base, index: Some(index) } => {
                let (base, key) = self.quiet_base_and_key(base, index)?;
                dst = self.code.temporary();
                Instruction::QuietElement { dst, base, key }
            }
            ExprKind::Property { object, name, nullsafe } => {
                let object = self.quiet_container(object)?;
                if *nullsafe {
                    self.skip_if_null(object, line);
                }
                let member = self.member(name, line)?;
                dst = self.code.temporary();
                Instruction::QuietProperty { dst, object, member }
            }
            ExprKind::StaticProperty { class, property } => {
                let class = self.class_operand(class)?;
                let member = self.static_member(property)?;
                dst = self.code.temporary();
                Instruction::QuietStaticProperty { dst, class, member }
            }
            _ => return self.link(expr),
        };
        self.code.emit(instruction, line);
        Ok(dst)
    }

    /// `isset($a, $b)` is true when all are.
    pub fn isset(&mut self, targets: &[Expr], line: u32) -> Lowered<Register> {
        let result = self.code.temporary();
        let mut ends = Vec::new();
        for (i, target) in targets.iter().enumerate() {
            let value = self.chain(Value::Bool(false), line, |lowering| lowering.isset_one(target))?;
            self.code.emit(Instruction::Copy { dst: result, source: value }, line);
            if i + 1 < targets.len() {
                let next = self.code.here() + 2;
                self.code.emit(Instruction::JumpIfTrueKeep { value: result, to: next }, line);
                ends.push(self.code.emit(Instruction::Jump { to: 0 }, line));
            }
        }
        for end in ends {
            self.code.land(end);
        }
        Ok(result)
    }

    fn isset_one(&mut self, target: &Expr) -> Lowered<Register> {
        let line = target.span.line;
        let dst;
        let instruction = match &target.kind {
            ExprKind::Variable(name) if name != b"this" && name != b"GLOBALS" => {
                let variable = self.variable(name, line)?;
                dst = self.code.temporary();
                Instruction::IssetVariable { dst, variable }
            }
            ExprKind::Index { base, index: Some(index) } if !is_globals(base) => {
                let (base, key) = self.quiet_base_and_key(base, index)?;
                dst = self.code.temporary();
                Instruction::IssetElement { dst, base, key }
            }
            ExprKind::Property { object, name, nullsafe } => {
                let object = self.quiet_container(object)?;
                if *nullsafe {
                    self.skip_if_null(object, line);
                }
                let member = self.member(name, line)?;
                dst = self.code.temporary();
                Instruction::IssetProperty { dst, object, member }
            }
            // What is left is set when its value is not null.
            _ => {
                let value = self.quiet_link(target)?;
                let null = self.code.constant(Value::Null, line);
                dst = self.code.temporary();
                Instruction::NotIdentical { dst, left: value, right: null }
            }
        };
        self.code.emit(instruction, line);
        Ok(dst)
    }

    pub fn empty(&mut self, target: &Expr, line: u32) -> Lowered<Register> {
        // A property asks its class first (`__isset`).
        if let ExprKind::Property { object, name, nullsafe } = &target.kind {
            return self.chain(Value::Bool(true), line, |lowering| {
                let object = lowering.quiet_container(object)?;
                if *nullsafe {
                    lowering.skip_if_null(object, line);
                }
                let member = lowering.member(name, line)?;
                let dst = lowering.code.temporary();
                lowering.code.emit(Instruction::EmptyProperty { dst, object, member }, line);
                Ok(dst)
            });
        }
        if let ExprKind::Index { base, index: Some(index) } = &target.kind
            && !is_globals(base)
        {
            return self.chain(Value::Bool(true), line, |lowering| {
                let base = lowering.quiet_container(base)?;
                let key = lowering.expression(index)?;
                let dst = lowering.code.temporary();
                lowering.code.emit(Instruction::EmptyElement { dst, base, key }, line);
                Ok(dst)
            });
        }
        let value = self.quiet(target)?;
        let dst = self.code.temporary();
        self.code.emit(Instruction::Not { dst, value }, line);
        Ok(dst)
    }
}
