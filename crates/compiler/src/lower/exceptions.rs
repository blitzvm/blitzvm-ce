//! `try`, `catch` and `finally`.
//!
//! Follows `Zend/zend_compile.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{Lowered, Lowering};
use crate::bytecode::{Catch, Finally, Instruction, TryRange};
use crate::emit::PendingFinally;
use blitz_syntax::ast::{self, Stmt};

impl Lowering<'_> {
    pub fn try_statement(&mut self, body: &[Stmt], catches: &[ast::Catch], finally: Option<&[Stmt]>) -> Lowered {
        let line = body.first().map_or(0, |s| s.span.line);
        if finally.is_some() {
            let state = self.code.temporary();
            let loops = self.code.loops.len();
            let id = self.code.next_id();
            self.code.finallies.push(PendingFinally { id, state, loops, calls: Vec::new() });
        }
        let temporaries = self.code.mark();
        let start = self.code.here();
        self.statements(body)?;
        let body_end = self.code.here();
        let mut ends = vec![self.leave_try(finally.is_some(), line)];
        let mut clauses = Vec::new();
        for catch in catches {
            let target = self.code.here();
            let variable = match &catch.variable {
                Some(variable) => Some(self.variable(&variable.name, catch.span.line)?),
                None => None,
            };
            let classes = catch.types.iter().map(|name| name.resolved.clone()).collect();
            clauses.push(Catch { classes, variable, target, line: catch.span.line });
            self.statements(&catch.body)?;
            ends.push(self.leave_try(finally.is_some(), catch.span.end_line));
        }
        let catch_end = self.code.here();
        let finally = match finally {
            Some(statements) => {
                let pending = self.code.finallies.pop().expect("pushed above");
                let target = self.code.here();
                self.code.finally_targets.insert(pending.id, target);
                for call in pending.calls {
                    self.code.land_at(call, target);
                }
                // The block gets temporaries of its own: what the statements
                // that pass through it hold must survive.
                let after = self.code.mark();
                self.code.reserve_all();
                self.statements(statements)?;
                self.code.release(after);
                let at = statements.last().map_or(line, |s| s.span.end_line);
                self.code.emit(Instruction::EndFinally { state: pending.state }, at);
                Some(Finally { target, end: self.code.here(), state: pending.state })
            }
            None => None,
        };
        for end in ends {
            self.code.land(end);
        }
        self.code.try_ranges.push(TryRange { start, body_end, catch_end, catches: clauses, finally, temporaries });
        Ok(())
    }

    /// The end of the body or of a catch: through the finally block, past the
    /// whole statement.
    fn leave_try(&mut self, has_finally: bool, line: u32) -> usize {
        if has_finally {
            let pending = self.code.finallies.last().expect("inside a try with finally");
            let state = pending.state;
            let call = self.code.emit(Instruction::CallFinally { state, to: 0 }, line);
            self.code.finallies.last_mut().expect("still there").calls.push(call);
        }
        self.code.emit(Instruction::Jump { to: 0 }, line)
    }

    /// Runs the finally blocks that a jump out of all but `loops` open loops
    /// leaves, inner ones first.
    /// Leaves all but the outermost `loops` loops: what those left behind hold
    /// is freed and their `finally` blocks run, the innermost first. Freeing
    /// the iterator of a `foreach` may run a destructor, whose exception the
    /// `try` blocks around the loop catch.
    pub fn leave_loops(&mut self, loops: usize, line: u32) {
        let mut finallies = self.code.finallies.len();
        for depth in (loops..=self.code.loops.len()).rev() {
            while finallies > 0 && self.code.finallies[finallies - 1].loops >= depth {
                finallies -= 1;
                let state = self.code.finallies[finallies].state;
                let call = self.code.emit(Instruction::CallFinally { state, to: 0 }, line);
                self.code.finallies[finallies].calls.push(call);
            }
            if depth > loops
                && let Some(register) = self.code.loops[depth - 1].held
            {
                let loop_start = self.code.loops[depth - 1].start;
                self.code.emit(Instruction::FreeLeft { register, loop_start }, line);
            }
        }
    }
}
