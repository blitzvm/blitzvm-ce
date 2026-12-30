//! `if`, the loops, `switch`, `break` and `continue`.

use super::{Lowered, Lowering, unsupported};
use crate::bytecode::Instruction;
use crate::emit::Loop;
use blitz_syntax::ast::*;

impl Lowering<'_> {
    pub fn if_statement(&mut self, branches: &[IfBranch]) -> Lowered {
        let mut ends = Vec::new();
        for (i, branch) in branches.iter().enumerate() {
            let skip = match &branch.condition {
                Some(condition) => {
                    let condition_value = self.expression(condition)?;
                    let jump = Instruction::JumpIfFalse { condition: condition_value, to: 0 };
                    Some(self.code.emit(jump, condition.span.line))
                }
                None => None,
            };
            self.statement(&branch.body)?;
            if i + 1 < branches.len() {
                ends.push(self.code.emit(Instruction::Jump { to: 0 }, branch.span.line));
            }
            if let Some(skip) = skip {
                self.code.land(skip);
            }
        }
        for end in ends {
            self.code.land(end);
        }
        Ok(())
    }

    /// Lowers a loop body and gives back its `break`s and `continue`s.
    fn body(&mut self, body: &Stmt) -> Lowered<Loop> {
        let id = self.code.next_id();
        self.code.loops.push(Loop { id, ..Loop::default() });
        self.statement(body)?;
        Ok(self.code.loops.pop().unwrap_or_default())
    }

    fn close_loop(&mut self, jumps: Loop, continue_at: u32) {
        for jump in jumps.continues {
            self.code.land_at(jump, continue_at);
        }
        for jump in jumps.breaks {
            self.code.land(jump);
        }
    }

    pub fn while_loop(&mut self, condition: &Expr, body: &Stmt) -> Lowered {
        let start = self.code.here();
        let value = self.expression(condition)?;
        let out = self.code.emit(Instruction::JumpIfFalse { condition: value, to: 0 }, condition.span.line);
        let jumps = self.body(body)?;
        self.code.emit(Instruction::Jump { to: start }, condition.span.line);
        self.code.land(out);
        self.close_loop(jumps, start);
        Ok(())
    }

    pub fn do_while(&mut self, body: &Stmt, condition: &Expr) -> Lowered {
        let start = self.code.here();
        let jumps = self.body(body)?;
        let test = self.code.here();
        let value = self.expression(condition)?;
        self.code.emit(Instruction::JumpIfTrue { condition: value, to: start }, condition.span.line);
        self.close_loop(jumps, test);
        Ok(())
    }

    pub fn for_loop(&mut self, init: &[Expr], condition: &[Expr], step: &[Expr], body: &Stmt) -> Lowered {
        for expr in init {
            self.discard(expr)?;
        }
        let start = self.code.here();
        let mut out = None;
        // Of several conditions, the last one decides.
        if let Some((last, others)) = condition.split_last() {
            for expr in others {
                self.discard(expr)?;
            }
            let value = self.expression(last)?;
            out = Some(self.code.emit(Instruction::JumpIfFalse { condition: value, to: 0 }, last.span.line));
        }
        let jumps = self.body(body)?;
        let next = self.code.here();
        for expr in step {
            self.discard(expr)?;
        }
        self.code.emit(Instruction::Jump { to: start }, body.span.end_line);
        if let Some(out) = out {
            self.code.land(out);
        }
        self.close_loop(jumps, next);
        Ok(())
    }

    /// The cases are compared in order; the bodies follow each other, so that
    /// one falls through into the next.
    pub fn switch(&mut self, subject: &Expr, cases: &[SwitchCase]) -> Lowered {
        let subject = self.expression(subject)?;
        let mut tests = Vec::new();
        for case in cases {
            let Some(condition) = &case.condition else {
                tests.push(None);
                continue;
            };
            let value = self.expression(condition)?;
            let dst = self.code.temporary();
            self.code.emit(Instruction::CaseEqual { dst, subject, value }, condition.span.line);
            let jump = Instruction::JumpIfTrue { condition: dst, to: 0 };
            tests.push(Some(self.code.emit(jump, condition.span.line)));
        }
        let line = cases.first().map_or(0, |c| c.span.line);
        let otherwise = self.code.emit(Instruction::Jump { to: 0 }, line);
        let id = self.code.next_id();
        let start = self.code.here();
        self.code.loops.push(Loop { id, held: Some(subject), start, ..Loop::default() });
        let mut default = None;
        for (case, test) in cases.iter().zip(tests) {
            match test {
                Some(jump) => self.code.land(jump),
                None => default = Some(self.code.here()),
            }
            self.statements(&case.body)?;
        }
        let jumps = self.code.loops.pop().unwrap_or_default();
        match default {
            Some(position) => self.code.land_at(otherwise, position),
            None => self.code.land(otherwise),
        }
        // `continue` in a switch means `break`.
        let end = self.code.here();
        self.close_loop(jumps, end);
        self.code.emit(Instruction::Free { register: subject }, line);
        Ok(())
    }

    pub fn jump_out(&mut self, levels: Option<&Expr>, is_break: bool, line: u32) -> Lowered {
        let levels = match levels.map(|e| &e.kind) {
            None => 1,
            Some(ExprKind::Int(n)) if *n > 0 => *n as usize,
            Some(_) => return unsupported("break or continue with this operand", line),
        };
        let Some(target) = self.code.loops.len().checked_sub(levels) else {
            return unsupported("break or continue outside a loop", line);
        };
        // The loops inside the target are left for good.
        self.leave_loops(target + 1, line);
        let jump = self.code.emit(Instruction::Jump { to: 0 }, line);
        let target = &mut self.code.loops[target];
        if is_break {
            target.breaks.push(jump);
        } else {
            target.continues.push(jump);
        }
        Ok(())
    }
}
