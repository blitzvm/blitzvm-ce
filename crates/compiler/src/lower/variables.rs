//! Reading variables, and assigning to them and to places.

use super::places::{is_globals, is_writable};
use super::{Lowered, Lowering};
use crate::bytecode::{Instruction, Register};
use blitz_runtime::Value;
use blitz_syntax::ast::*;

impl Lowering<'_> {
    pub fn variable(&mut self, name: &[u8], line: u32) -> Lowered<Register> {
        Ok(match name {
            b"this" => {
                let dst = self.code.temporary();
                self.code.emit(Instruction::LoadThis { dst }, line);
                dst
            }
            b"GLOBALS" => {
                let dst = self.code.temporary();
                self.code.emit(Instruction::FetchGlobals { dst }, line);
                dst
            }
            _ => self.code.variable(name),
        })
    }

    pub fn assign(&mut self, target: &Expr, value: &Expr, dst: Option<Register>) -> Lowered {
        let line = target.span.line;
        if let ExprKind::Array { items, .. } = &target.kind {
            return self.destructure_from(items, value, dst, line);
        }
        // In `$a[$i] = …`, `$a[] = …` and `$o->$p = …` PHP evaluates the value
        // before the variables of the target are read.
        let is_variable = |e: &Expr| matches!(&e.kind, ExprKind::Variable(name) if name != b"this" && name != b"GLOBALS");
        let late = match &target.kind {
            ExprKind::Index { base, index } => is_variable(base) && index.as_deref().is_none_or(is_variable),
            ExprKind::Property { object, name: MemberName::Expr(name), nullsafe: false } => {
                matches!(object.kind, ExprKind::Variable(_)) && is_variable(name)
            }
            _ => false,
        };
        let (target, value) = if late {
            let value = self.expression(value)?;
            (self.assigned_place(target)?, value)
        } else {
            let target = self.assigned_place(target)?;
            (target, self.expression(value)?)
        };
        self.code.emit(Instruction::Assign { target, value, dst }, line);
        Ok(())
    }

    /// `[$a, $b] = value`. The value is taken first, so that `[$a, $b] =
    /// [$b, $a]` swaps.
    fn destructure_from(&mut self, items: &[ArrayItem], source: &Expr, dst: Option<Register>, line: u32) -> Lowered {
        let value = self.code.temporary();
        if has_references(items) {
            // What cannot be written to is put somewhere first.
            let source = match is_writable(source) {
                true => self.place(source)?,
                false => self.expression(source)?,
            };
            // As in PHP the source becomes a reference first; it is used once
            // for every entry. It may turn out to be a value only (`__get`).
            let held = self.code.temporary();
            self.code.emit(Instruction::MakeReference { dst: held, place: source }, line);
            self.destructure(items, held, Some(held), Some(held), line)?;
            self.code.emit(Instruction::Copy { dst: value, source: held }, line);
            self.code.emit(Instruction::Free { register: held }, line);
        } else {
            let source = self.expression(source)?;
            self.code.emit(Instruction::Copy { dst: value, source }, line);
            self.destructure(items, value, None, None, line)?;
        }
        let end = match dst {
            Some(dst) => Instruction::Copy { dst, source: value },
            None => Instruction::Free { register: value },
        };
        self.code.emit(end, line);
        Ok(())
    }

    /// Writes the entries of the array in `base` to the targets. `place` is
    /// where the array is, when some target takes a reference into it;
    /// `called` holds the source if it is in a temporary, so may be a value only.
    pub fn destructure(
        &mut self,
        items: &[ArrayItem],
        base: Register,
        place: Option<Register>,
        called: Option<Register>,
        line: u32,
    ) -> Lowered {
        let mut position = 0;
        for item in items {
            let ArrayItem::Value { key, value: target, by_ref } = item else {
                position += 1;
                continue;
            };
            let at = target.span.line;
            let key = match key {
                Some(key) => self.expression(key)?,
                None => {
                    position += 1;
                    self.code.constant(Value::Int(position - 1), at)
                }
            };
            let nested = match &target.kind {
                ExprKind::Array { items, .. } => Some(items),
                _ => None,
            };
            if let Some(place) = place
                && (*by_ref || nested.is_some_and(|items| has_references(items)))
            {
                if let Some(register) = called {
                    self.code.emit(Instruction::ReferenceableSource { register }, at);
                }
                let element = self.code.temporary();
                self.code.emit(Instruction::PlaceElement { dst: element, base: place, key }, at);
                match nested {
                    Some(items) => {
                        // Fetched once, as a reference, for what the inner
                        // list takes from it.
                        let held = self.code.temporary();
                        self.code.emit(Instruction::MakeReference { dst: held, place: element }, at);
                        self.destructure(items, held, Some(held), called, line)?;
                        self.code.emit(Instruction::Free { register: held }, at);
                    }
                    None => {
                        let target = self.place(target)?;
                        self.code.emit(Instruction::AssignRef { target, source: element, dst: None }, at);
                    }
                }
                continue;
            }
            let element = self.code.temporary();
            self.code.emit(Instruction::FetchListElement { dst: element, base, key }, at);
            match nested {
                Some(items) => self.destructure(items, element, None, None, line)?,
                None => {
                    let target = self.assigned_place(target)?;
                    self.code.emit(Instruction::Assign { target, value: element, dst: None }, at);
                }
            }
        }
        Ok(())
    }

    pub fn assign_ref(&mut self, target: &Expr, source: &Expr, dst: Option<Register>, line: u32) -> Lowered {
        let source = match &source.kind {
            ExprKind::Variable(name) if name == b"this" => {
                let dst = self.code.temporary();
                self.code.emit(Instruction::ReferenceThis { dst }, line);
                dst
            }
            _ if is_writable(source) => self.place(source)?,
            _ => self.expression(source)?,
        };
        if let ExprKind::StaticProperty { class, property } = &target.kind {
            let class = self.class_operand(class)?;
            let member = self.static_member(property)?;
            self.code.emit(Instruction::BindStaticProperty { class, member, source, dst }, line);
            return Ok(());
        }
        let target = self.place(target)?;
        self.code.emit(Instruction::AssignRef { target, source, dst }, line);
        Ok(())
    }

    /// The place of what is read and written back.
    fn updated_place(&mut self, target: &Expr, line: u32) -> Lowered<Register> {
        let mut written = target;
        while let ExprKind::Parenthesized(inner) = &written.kind {
            written = inner;
        }
        let ExprKind::VariableVariable(inner) = &written.kind else {
            return self.place(target);
        };
        let name = self.expression(inner)?;
        let dst = self.code.temporary();
        self.code.emit(Instruction::PlaceVariableToUpdate { dst, name }, line);
        Ok(dst)
    }

    pub fn compound_assign(
        &mut self,
        operator: BinaryOp,
        target: &Expr,
        value: &Expr,
        dst: Option<Register>,
        line: u32,
    ) -> Lowered {
        self.warn_undefined_base(target, false, line)?;
        let target = self.updated_place(target, line)?;
        let value = self.expression(value)?;
        self.code.emit(Instruction::CompoundAssign { operator, target, value, dst }, line);
        Ok(())
    }

    /// `target ??= value`: the value is only evaluated when the target is
    /// unset or null, and the target's keys only once.
    pub fn coalesce_assign(&mut self, target: &Expr, value: &Expr, line: u32) -> Lowered<Register> {
        // In `$a[0] ??= $a` the place makes `$a` before it is read.
        let mut base = target;
        while let ExprKind::Index { base: inner, .. } = &base.kind {
            base = inner;
        }
        if let (ExprKind::Variable(written), ExprKind::Variable(read)) = (&base.kind, &value.kind)
            && written == read
            && !std::ptr::eq(base, target)
            && read != b"this"
            && read != b"GLOBALS"
        {
            let variable = self.variable(read, line)?;
            self.code.emit(Instruction::RequireVariable { variable }, line);
        }
        let target = self.place(target)?;
        let dst = self.code.temporary();
        let test = match target {
            Register::Variable(_) => Instruction::QuietVariable { dst, variable: target },
            Register::Temporary(_) => Instruction::QuietPlace { dst, place: target },
        };
        self.code.emit(test, line);
        let found = self.code.emit(Instruction::JumpIfNotNull { value: dst, to: 0 }, line);
        let value = self.expression(value)?;
        self.code.emit(Instruction::Assign { target, value, dst: Some(dst) }, line);
        let end = self.code.emit(Instruction::Jump { to: 0 }, line);
        self.code.land(found);
        if matches!(target, Register::Temporary(_)) {
            self.code.emit(Instruction::Free { register: target }, line);
        }
        self.code.land(end);
        Ok(dst)
    }

    /// PHP fetches `$a` in `$a[0] += 1`, `$a->p++` and `unset($a[0])` for
    /// its value, so one that was never written is warned of.
    pub(super) fn warn_undefined_base(&mut self, target: &Expr, elements_only: bool, line: u32) -> Lowered {
        let mut base = target;
        loop {
            base = match &base.kind {
                ExprKind::Index { base, .. } if !is_globals(base) => base,
                ExprKind::Property { object, .. } if !elements_only => object,
                _ => break,
            };
        }
        if !std::ptr::eq(base, target)
            && let ExprKind::Variable(name) = &base.kind
            && name != b"this"
            && name != b"GLOBALS"
        {
            let variable = self.variable(name, line)?;
            self.code.emit(Instruction::RequireVariable { variable }, line);
        }
        Ok(())
    }

    pub fn increment(&mut self, target: &Expr, up: bool, post: bool, dst: Option<Register>, line: u32) -> Lowered {
        self.warn_undefined_base(target, false, line)?;
        let target = self.updated_place(target, line)?;
        let instruction = match (up, post) {
            (true, false) => Instruction::PreIncrement { target, dst },
            (false, false) => Instruction::PreDecrement { target, dst },
            (true, true) => Instruction::PostIncrement { target, dst },
            (false, true) => Instruction::PostDecrement { target, dst },
        };
        self.code.emit(instruction, line);
        Ok(())
    }

    pub fn increment_value(&mut self, target: &Expr, up: bool, post: bool, line: u32) -> Lowered<Register> {
        let dst = self.code.temporary();
        self.increment(target, up, post, Some(dst), line)?;
        Ok(dst)
    }
}

pub(super) fn has_references(items: &[ArrayItem]) -> bool {
    items.iter().any(|item| match item {
        ArrayItem::Value { by_ref, value, .. } => {
            *by_ref || matches!(&value.kind, ExprKind::Array { items, .. } if has_references(items))
        }
        _ => false,
    })
}
