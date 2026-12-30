//! `foreach`.

use super::places::is_writable;
use super::variables::has_references;
use super::{Lowered, Lowering, unsupported};
use crate::bytecode::Instruction;
use crate::emit::Loop;
use blitz_syntax::ast::*;

impl Lowering<'_> {
    pub fn foreach(&mut self, subject: &Expr, key: Option<&Expr>, value: &Expr, by_ref: bool, body: &Stmt) -> Lowered {
        let line = subject.span.line;
        // `as [&$a]` is by reference too.
        let by_ref = by_ref || matches!(&value.kind, ExprKind::Array { items, .. } if has_references(items));
        // Looping by reference works on the variable itself.
        let subject = match by_ref && is_writable(subject) {
            true => self.place(subject)?,
            false => self.expression(subject)?,
        };
        let iterator = self.code.temporary();
        let begins = self.code.here();
        let start = Instruction::IterateStart { iterator, subject, by_reference: by_ref, end: 0 };
        let start = self.code.emit(start, line);
        let next = self.code.here();
        let mark = self.code.mark();
        let element = self.code.temporary();
        let found_key = key.map(|_| self.code.temporary());
        let fetch = Instruction::IterateNext { iterator, value: element, key: found_key, end: 0 };
        let fetch = self.code.emit(fetch, line);
        let at = value.span.line;
        match &value.kind {
            ExprKind::Array { items, .. } => {
                self.destructure(items, element, by_ref.then_some(element), None, at)?;
                self.code.emit(Instruction::Free { register: element }, at);
            }
            _ => {
                let target = self.place(value)?;
                let write = match by_ref {
                    true => Instruction::AssignRef { target, source: element, dst: None },
                    false => Instruction::Assign { target, value: element, dst: None },
                };
                self.code.emit(write, at);
                // The temporary would count as one more holder of the reference.
                if by_ref {
                    self.code.emit(Instruction::Free { register: element }, at);
                }
            }
        }
        if let (Some(key), Some(found)) = (key, found_key) {
            if matches!(key.kind, ExprKind::Array { .. }) {
                return unsupported("a list as the key of foreach", line);
            }
            let target = self.place(key)?;
            self.code.emit(Instruction::Assign { target, value: found, dst: None }, key.span.line);
        }
        self.code.release(mark);
        let id = self.code.next_id();
        self.code.loops.push(Loop { id, held: Some(iterator), start: begins, ..Loop::default() });
        self.statement(body)?;
        let jumps = self.code.loops.pop().unwrap_or_default();
        self.code.emit(Instruction::Jump { to: next }, line);
        self.code.land(start);
        self.code.land(fetch);
        for jump in jumps.breaks {
            self.code.land(jump);
        }
        for jump in jumps.continues {
            self.code.land_at(jump, next);
        }
        self.code.emit(Instruction::Free { register: iterator }, line);
        Ok(())
    }
}
