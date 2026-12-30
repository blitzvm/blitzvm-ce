//! Throwing, finding the `catch` or `finally` that takes over, and what a
//! frame drops on the way there.

use super::frame::{After, Frame, Temporary, Variable, index};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_compiler::bytecode::{Instruction, Register};
use blitz_runtime::{Object, Value};

impl Interp {
    pub(super) fn throw(&self, frame: &mut Frame, value: Register) -> Result<()> {
        let value = self.read(frame, value)?;
        Err(self.throw_value(value))
    }

    pub(super) fn fail(&self, frame: &Frame, message: u32) -> Unwind {
        match &frame.code.constants[message as usize] {
            Value::String(message) => {
                let message = String::from_utf8_lossy(message).into_owned();
                // PHP refuses this when compiling if it knows the callee by
                // then: a function declared earlier in the same file.
                let known = frame.calls.last().and_then(|c| c.target.as_ref()).is_some_and(|t| {
                    matches!(t, crate::call::callable::Target::Function(f)
                        if f.file == *self.file.borrow() && f.decl.span.line < self.line.get())
                });
                match known {
                    true => self.fatal(message),
                    false => self.error(message),
                }
            }
            _ => Unwind::Exit,
        }
    }

    pub(super) fn call_finally(&self, frame: &mut Frame, state: Register, to: u32) {
        let back = Temporary::After(After::At(frame.position));
        self.hold(frame, state, back);
        frame.position = to as usize;
    }

    pub(super) fn end_finally(&self, frame: &mut Frame, state: Register) -> Result<()> {
        let slot = &mut frame.temporaries[index(state)];
        match std::mem::replace(slot, Temporary::Value(Value::Null)) {
            Temporary::After(After::At(position)) => frame.position = position,
            Temporary::After(After::Throw(exception)) => return Err(Unwind::Throw(exception)),
            Temporary::After(After::Close) => return Err(Unwind::CloseGenerator),
            _ => {}
        }
        Ok(())
    }

    /// Looks for what takes over an exception thrown by the instruction before
    /// the frame's position, and goes there.
    pub(super) fn handle(&self, frame: &mut Frame, exception: &Object) -> Result<bool> {
        let code = frame.code.clone();
        let mut at = (frame.position.saturating_sub(1)) as u32;
        if let Some(&Instruction::FreeLeft { loop_start, .. }) = code.instructions.get(at as usize) {
            at = loop_start;
        }
        for range in &code.try_ranges {
            if range.start <= at && at < range.body_end {
                let catch = range.catches.iter().find(|catch| {
                    catch.classes.iter().any(|name| self.instance_of_name(exception.class_id(), name))
                });
                if let Some(catch) = catch {
                    self.drop_live(frame, range.temporaries);
                    frame.position = catch.target as usize;
                    if let Some(variable) = catch.variable {
                        let mut value = Value::Object(exception.clone());
                        // A typed property behind the variable may refuse it,
                        // which is thrown inside the `catch` block.
                        if let Register::Variable(i) = variable
                            && let Variable::Reference(cell) = &frame.variables[i as usize]
                        {
                            frame.position += 1;
                            value = self.reference_value_as(cell, value, true)?;
                            frame.position -= 1;
                        }
                        self.store(frame, variable, value);
                        // What the variable held goes now, and what its
                        // destructor throws is thrown inside the block.
                        if self.objects.has_pending_destructors() {
                            self.line.set(catch.line);
                            frame.position += 1;
                            self.run_destructors()?;
                            frame.position -= 1;
                        }
                    }
                    return Ok(true);
                }
            }
            let Some(finally) = &range.finally else {
                continue;
            };
            if range.start <= at && at < range.catch_end {
                self.drop_live(frame, range.temporaries);
                self.hold(frame, finally.state, Temporary::After(After::Throw(exception.clone())));
                frame.position = finally.target as usize;
                return Ok(true);
            }
            // Thrown by the finally block itself: it carries what it replaces.
            if finally.target <= at
                && at < finally.end
                && let Temporary::After(After::Throw(replaced)) = &frame.temporaries[index(finally.state)]
            {
                self.chain_previous(exception, replaced.clone());
            }
        }
        Ok(false)
    }

    /// A generator that is closed before its end runs the `finally` blocks
    /// around its `yield`.
    pub(super) fn close_into_finally(&self, frame: &mut Frame) -> bool {
        let code = frame.code.clone();
        let at = (frame.position.saturating_sub(1)) as u32;
        for range in &code.try_ranges {
            let Some(finally) = &range.finally else {
                continue;
            };
            if range.start <= at && at < range.catch_end {
                self.drop_live(frame, range.temporaries);
                self.hold(frame, finally.state, Temporary::After(After::Close));
                frame.position = finally.target as usize;
                return true;
            }
        }
        false
    }

    /// Drops what the statements left behind were working on: temporaries from
    /// `from` on, calls being prepared, objects half made and `@`.
    pub(super) fn drop_live(&self, frame: &mut Frame, from: u32) {
        for call in frame.calls.drain(..).rev() {
            if let Some(object) = &call.constructing {
                object.disable_destructor();
            }
        }
        for slot in frame.temporaries.iter_mut().skip(from as usize).rev() {
            if let Temporary::Silence(level) = std::mem::replace(slot, Temporary::Value(Value::Null)) {
                self.restore_reporting(level);
            }
        }
    }

    pub(super) fn begin_silence(&self, frame: &mut Frame, saved: Register) {
        let level = self.quiet_reporting();
        self.hold(frame, saved, Temporary::Silence(level));
    }

    pub(super) fn end_silence(&self, frame: &mut Frame, saved: Register) {
        if let Temporary::Silence(level) = frame.temporaries[index(saved)] {
            self.restore_reporting(level);
            frame.temporaries[index(saved)] = Temporary::Value(Value::Null);
        }
    }
}
