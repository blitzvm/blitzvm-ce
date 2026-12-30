//! `yield` and `yield from`. A generator is its frame: `yield` ends the loop
//! and gives the frame back to the generator object, which keeps it until it
//! is resumed.

use super::frame::{Frame, Temporary, index};
use super::{Next, Outcome};
use crate::control::{Result, Unwind};
use crate::generator::{Generator, Resume, Stop, Yielded};
use crate::interp::Interp;
use blitz_compiler::bytecode::Register;
use blitz_runtime::{Array, Cell, Object, Value, convert};
use std::rc::Rc;

/// What a `yield from` takes its values from.
pub enum Delegate {
    Array { array: Rc<Array>, position: usize },
    Iterator { object: Object, started: bool },
    Generator { object: Object },
}

impl Frame {
    /// The generator a suspended `yield from` takes its values from.
    pub(crate) fn delegate_generator(&self) -> Option<Object> {
        self.temporaries.iter().find_map(|t| match t {
            Temporary::Delegate(from) => match from.as_ref() {
                Delegate::Generator { object } => Some(object.clone()),
                _ => None,
            },
            _ => None,
        })
    }

    /// Whether this is suspended in a `yield from` of a generator that is
    /// running (in a fiber).
    pub(crate) fn delegates_to_running(&self) -> bool {
        self.temporaries.iter().any(|t| match t {
            Temporary::Delegate(from) => match from.as_ref() {
                Delegate::Generator { object } => {
                    object.internal::<Generator>().is_some_and(|g| g.is_running())
                }
                _ => false,
            },
            _ => false,
        })
    }
}

impl Interp {
    /// The key and value a suspended generator is at. One that delegates is at
    /// what the generator it delegates to is at, which another generator may
    /// have moved on.
    pub(crate) fn yielded_by(&self, generator: &Generator) -> (Value, Value) {
        let state = generator.state.borrow();
        let inner = state.suspended_frame().and_then(|frame| frame.delegate_generator());
        if let Some(inner) = inner.and_then(|object| object.internal::<Generator>())
            && !inner.state.borrow().finished
        {
            return self.yielded_by(&inner);
        }
        (state.key.clone(), state.value.clone())
    }

    /// Runs a generator's frame to its next `yield` or its end. A suspended
    /// frame comes back.
    pub(crate) fn run_generator_frame(
        &self,
        mut frame: Box<Frame>,
        input: Resume,
        first: bool,
    ) -> (Option<Box<Frame>>, Stop) {
        match input {
            // Nothing has run: there is nothing to close or to catch.
            Resume::Close if first => return (None, Stop::Return(Ok(Value::Null))),
            Resume::Throw(e) if first => return (None, Stop::Return(Err(Unwind::Throw(e)))),
            _ if first => {}
            input => frame.resumed = Some(input),
        }
        if let Err(unwind) = self.check_stack() {
            return (None, Stop::Return(Err(unwind)));
        }
        let (mut frame, outcome) = self.run_loop(*frame);
        let outcome = match outcome {
            Ok(Outcome::Yielded(yielded)) => {
                return (Some(Box::new(frame)), Stop::Yield(yielded));
            }
            Ok(Outcome::Returned(value, _)) => Ok(value),
            Err(unwind) => Err(unwind),
        };
        self.drop_live(&mut frame, 0);
        drop(frame);
        let destructed = self.run_destructors();
        // What a destructor throws while the frame goes is thrown by whatever
        // ended it, a forced close included.
        let outcome = match outcome {
            Ok(value) => destructed.map(|()| value),
            Err(unwind) => Err(self.thrown_on_the_way(unwind, destructed)),
        };
        (None, Stop::Return(outcome))
    }

    fn may_yield(&self, frame: &Frame, refusal: &str) -> Result<()> {
        match frame.closing {
            true => Err(self.error(refusal)),
            false => Ok(()),
        }
    }

    /// Without a key, keys count up from the largest integer key so far.
    fn yield_key(&self, frame: &mut Frame, key: Option<Register>) -> Result<Value> {
        let key = match key {
            Some(key) => Some(self.read(frame, key)?),
            None => None,
        };
        Ok(match key {
            Some(Value::Int(i)) => {
                if i >= frame.next_key {
                    frame.next_key = i.saturating_add(1);
                }
                Value::Int(i)
            }
            Some(key) => key,
            None => {
                frame.next_key += 1;
                Value::Int(frame.next_key - 1)
            }
        })
    }

    pub(super) fn yield_value(&self, frame: &mut Frame, key: Option<Register>, value: Option<Register>) -> Result<Next> {
        self.may_yield(frame, "Cannot yield from finally in a force-closed generator")?;
        // The key is computed first, so it is read first.
        let key = self.yield_key(frame, key)?;
        // A by-reference generator gets here with what has no place of its own.
        let by_reference = frame.function.as_ref().is_some_and(|f| f.decl.returns_ref);
        if by_reference && value.is_some() {
            self.notice("Only variable references should be yielded by reference")?;
        }
        let value = match value {
            Some(value) => self.read(frame, value)?,
            None => Value::Null,
        };
        let cell = by_reference.then(|| value.clone().cell());
        Ok(Next::Yield(Box::new(Yielded { key, value, cell })))
    }

    /// `yield` in a generator declared `function &name()`.
    pub(super) fn yield_reference(&self, frame: &mut Frame, key: Option<Register>, place: Register) -> Result<Next> {
        self.may_yield(frame, "Cannot yield from finally in a force-closed generator")?;
        let key = self.yield_key(frame, key)?;
        let cell: Cell = match place {
            Register::Variable(i) => self.reference(frame, i as usize),
            // A call that returned no reference.
            Register::Temporary(i) if matches!(frame.temporaries[i as usize], Temporary::Value(_)) => {
                let value = self.read(frame, place)?;
                self.notice("Only variable references should be yielded by reference")?;
                value.cell()
            }
            Register::Temporary(_) => self.reference_of(frame, place)?,
        };
        let value = cell.borrow().clone();
        Ok(Next::Yield(Box::new(Yielded { key, value, cell: Some(cell) })))
    }

    /// The value of the `yield` expression: what `send()` got, or what
    /// `throw()` throws.
    pub(super) fn received(&self, frame: &mut Frame, dst: Register) -> Result<()> {
        match frame.resumed.take() {
            Some(Resume::Send(value)) => self.store(frame, dst, value),
            Some(Resume::Throw(exception)) => return Err(Unwind::Throw(exception)),
            Some(Resume::Close) => return Err(Unwind::CloseGenerator),
            None => self.store(frame, dst, Value::Null),
        }
        Ok(())
    }

    pub(super) fn delegate_start(&self, frame: &mut Frame, delegate: Register, source: Register) -> Result<()> {
        self.may_yield(frame, "Cannot use \"yield from\" in a force-closed generator")?;
        let from = match self.read(frame, source)? {
            Value::Array(array) => Delegate::Array { array, position: 0 },
            Value::Object(object) if object.internal::<Generator>().is_some() => {
                let inner = object.internal::<Generator>().expect("checked above");
                let aborted = {
                    let state = inner.state.borrow();
                    state.finished && state.return_value.is_none()
                };
                if aborted {
                    return Err(self.error(
                        "Generator passed to yield from was aborted without proper return and is unable to continue",
                    ));
                }
                if inner.is_running_in(self.current_fiber_number()) {
                    return Err(self.error("Impossible to yield from the Generator being currently run"));
                }
                self.ensure_started(&inner)?;
                Delegate::Generator { object }
            }
            Value::Object(object) if self.instance_of_name(object.class_id(), b"Traversable") => {
                let object = self.iterator_of(object)?;
                self.iterator_call(&object, "rewind")?;
                Delegate::Iterator { object, started: false }
            }
            _ => return Err(self.error("Can use \"yield from\" only with arrays and Traversables")),
        };
        self.hold(frame, delegate, Temporary::Delegate(Box::new(from)));
        Ok(())
    }

    /// Yields the next value of the delegate and stays at this instruction;
    /// goes on when there is none.
    pub(super) fn yield_from(&self, frame: &mut Frame, dst: Register, delegate: Register) -> Result<Next> {
        let resumed = frame.resumed.take();
        let slot = index(delegate);
        let Temporary::Delegate(mut from) =
            std::mem::replace(&mut frame.temporaries[slot], Temporary::Value(Value::Null))
        else {
            return Ok(Next::Continue);
        };
        let step = self.delegate_step(&mut from, resumed);
        frame.temporaries[slot] = Temporary::Delegate(from);
        match step? {
            Ok(yielded) => {
                frame.position -= 1;
                Ok(Next::Yield(Box::new(yielded)))
            }
            Err(result) => {
                self.free(frame, delegate);
                self.store(frame, dst, result);
                Ok(Next::Continue)
            }
        }
    }

    /// The next value, or the result of the `yield from`.
    fn delegate_step(
        &self,
        from: &mut Delegate,
        resumed: Option<Resume>,
    ) -> Result<std::result::Result<Yielded, Value>> {
        // What is sent or thrown in goes to a generator; other sources ignore
        // what is sent.
        let resumed = match (&*from, resumed) {
            (_, Some(Resume::Close)) => return Err(Unwind::CloseGenerator),
            (Delegate::Generator { object }, Some(resumed)) => {
                let inner = object.internal::<Generator>().expect("a generator");
                self.resume(&inner, resumed)?;
                None
            }
            (_, Some(Resume::Throw(exception))) => return Err(Unwind::Throw(exception)),
            (_, resumed) => resumed,
        };
        drop(resumed);
        Ok(match from {
            Delegate::Array { array, position } => match array.entry_from(*position) {
                Some((at, key, slot)) => {
                    *position = at + 1;
                    Ok(Yielded { key: key.to_value(), value: slot.get(), cell: None })
                }
                None => Err(Value::Null),
            },
            Delegate::Iterator { object, started } => {
                if *started {
                    self.iterator_call(object, "next")?;
                }
                *started = true;
                if !convert::to_bool(&self.iterator_call(object, "valid")?) {
                    return Ok(Err(Value::Null));
                }
                let value = self.iterator_call(object, "current")?;
                let key = self.iterator_call(object, "key")?;
                Ok(Yielded { key, value, cell: None })
            }
            Delegate::Generator { object } => {
                let inner = object.internal::<Generator>().expect("a generator");
                let state = inner.state.borrow();
                if state.finished {
                    let Some(result) = state.return_value.clone() else {
                        // Another generator ran it into an exception.
                        return Err(self.throw_new(
                            "ClosedGeneratorException",
                            "Generator yielded from aborted, no return value available",
                        ));
                    };
                    Err(result)
                } else {
                    Ok(Yielded { key: state.key.clone(), value: state.value.clone(), cell: state.cell.clone() })
                }
            }
        })
    }
}
