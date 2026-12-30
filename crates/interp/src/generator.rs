//! Generator objects. A suspended generator is its frame; running it is in
//! `machine/generators.rs`.

use crate::call::callable::Target;
use crate::call::PassedValue;
use crate::control::{Result, Unwind};
use crate::interp::{Interp, StackEntry};
use crate::machine::{Delegate, Frame, Iteration, Temporary, Variable};
use blitz_runtime::{Cell, Object, Slot, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// What a suspended generator is woken up with.
pub enum Resume {
    /// The value of the `yield` expression (null, or what `send()` got).
    Send(Value),
    Throw(Object),
    /// The generator is being destroyed: run the `finally` blocks and stop.
    Close,
}

/// What a `yield` hands out.
pub struct Yielded {
    pub key: Value,
    pub value: Value,
    /// The variable yielded by a `&` generator.
    pub cell: Option<Cell>,
}

/// Why a generator's frame stopped running.
pub enum Stop {
    Yield(Yielded),
    Return(Result<Value>),
}

#[derive(Default)]
pub struct State {
    /// Taken out while the generator runs.
    frame: Option<Box<Frame>>,
    running: bool,
    /// The number of the fiber it was last resumed in, 0 outside any.
    fiber: u32,
    pub started: bool,
    pub finished: bool,
    /// The generator has moved past its first `yield`.
    advanced: bool,
    pub key: Value,
    pub value: Value,
    pub cell: Option<Cell>,
    pub return_value: Option<Value>,
}

impl State {
    pub(crate) fn suspended_frame(&self) -> Option<&Frame> {
        self.frame.as_deref()
    }
}

pub struct Generator {
    pub state: RefCell<State>,
    pub by_ref: bool,
    /// The function, for traces.
    name: Rc<Vec<u8>>,
    class: Option<(Rc<Vec<u8>>, bool)>,
    scope: (Option<usize>, Option<Object>, Option<usize>),
    file: Rc<Vec<u8>>,
    pub line: std::cell::Cell<u32>,
    /// The generator function, for reflection.
    function: Rc<crate::call::Function>,
    /// The property whose hook this is the body of: the property is the
    /// backing value while it runs (`zend_should_call_hook`).
    pub hook_of: std::cell::OnceCell<Vec<u8>>,
}

impl Generator {
    pub fn is_running(&self) -> bool {
        self.state.borrow().running
    }

    /// Running below the code that asks, which runs in `fiber`.
    pub fn is_running_in(&self, fiber: u32) -> bool {
        let state = self.state.borrow();
        state.running && state.fiber == fiber
    }

    /// Written as part of the interpreter: it stands for an iterator a class
    /// of PHP has inside.
    pub fn is_builtin(&self) -> bool {
        self.file.as_slice() == crate::interp::PRELUDE_FILE
    }

    /// What a suspended generator holds, for the cycle collector: `$this`,
    /// the closure it runs, its variables and its arguments. A handle left out
    /// only keeps what it refers to alive.
    pub(crate) fn held_slots(&self) -> Vec<Slot> {
        let mut held = Vec::new();
        held.extend(self.scope.1.clone().map(|this| Slot::Value(Value::Object(this))));
        let state = self.state.borrow();
        let Some(frame) = &state.frame else {
            return held;
        };
        held.extend(frame.closure.clone().map(|closure| Slot::Value(Value::Object(closure))));
        held.extend(frame.variables.iter().map(|variable| match variable {
            Variable::Value(value) => Slot::Value(value.clone()),
            Variable::Reference(cell) => Slot::Ref(cell.clone()),
        }));
        held.extend(frame.arguments.iter().cloned());
        // Calls interrupted between their arguments.
        held.extend(frame.temporaries.iter().filter_map(|temporary| match temporary {
            Temporary::Value(value) => Some(Slot::Value(value.clone())),
            Temporary::Reference(cell) => Some(Slot::Ref(cell.clone())),
            _ => None,
        }));
        // What a `foreach` walks over and what a `yield from` delegates to.
        for temporary in &frame.temporaries {
            let value = match temporary {
                Temporary::Iteration(iteration) => match iteration.as_ref() {
                    Iteration::Values { array, .. } => Value::Array(array.clone()),
                    Iteration::References { cell, .. } => {
                        held.push(Slot::Ref(cell.clone()));
                        continue;
                    }
                    Iteration::Iterator { object, .. } | Iteration::Properties { object, .. } => {
                        Value::Object(object.clone())
                    }
                },
                Temporary::Delegate(delegate) => match delegate.as_ref() {
                    Delegate::Array { array, .. } => Value::Array(array.clone()),
                    Delegate::Iterator { object, .. } | Delegate::Generator { object } => Value::Object(object.clone()),
                },
                _ => continue,
            };
            held.push(Slot::Value(value));
        }
        for call in &frame.calls {
            let object = match &call.target {
                Some(Target::Closure(object)) => Some(object),
                Some(Target::Method { this, .. } | Target::Magic { this, .. }) => this.as_ref(),
                _ => None,
            };
            let objects = object.into_iter().chain(&call.constructing);
            held.extend(objects.map(|object| Slot::Value(Value::Object(object.clone()))));
            held.extend(call.arguments.iter().map(|argument| match &argument.value {
                PassedValue::Value(value) => Slot::Value(value.clone()),
                PassedValue::Ref(cell) => Slot::Ref(cell.clone()),
            }));
        }
        for value in [&state.key, &state.value] {
            held.push(Slot::Value(value.clone()));
        }
        held
    }

    /// `name` or `Class::name`.
    pub fn function_name(&self) -> Vec<u8> {
        match &self.class {
            Some((class, _)) => [class.as_slice(), b"::", &self.name].concat(),
            None => self.name.to_vec(),
        }
    }

    /// The function, its file and `$this`.
    pub fn declaration(&self) -> (&Rc<crate::call::Function>, Rc<Vec<u8>>, Option<Object>) {
        (&self.function, self.file.clone(), self.scope.1.clone())
    }
}

impl Interp {
    /// The generator of a function whose frame the machine has made.
    pub fn frame_generator(&self, frame: Box<Frame>) -> Result<Value> {
        let function = frame.function.clone().expect("a generator is a function");
        let scope = self.calling_scope();
        let class = scope.0.map(|c| (self.class(c).name.clone(), scope.1.is_none()));
        self.new_generator(function, class, scope, frame)
    }

    fn new_generator(
        &self,
        function: Rc<crate::call::Function>,
        class: Option<(Rc<Vec<u8>>, bool)>,
        scope: (Option<usize>, Option<Object>, Option<usize>),
        frame: Box<Frame>,
    ) -> Result<Value> {
        let generator = Generator {
            state: RefCell::new(State { frame: Some(frame), ..State::default() }),
            by_ref: function.decl.returns_ref,
            name: function.name.clone(),
            class,
            scope,
            file: function.file.clone(),
            line: std::cell::Cell::new(function.decl.span.line),
            function,
            hook_of: std::cell::OnceCell::new(),
        };
        let class = self.require_class(b"Generator")?;
        let object = Object::new(&self.objects, class.id, class.name.clone(), blitz_runtime::Array::new(), true);
        self.destructible.borrow_mut().push(object.downgrade());
        object.set_internal(Rc::new(generator));
        Ok(Value::Object(object))
    }

    pub fn is_by_ref_generator(&self, object: &Object) -> bool {
        object.internal::<Generator>().is_some_and(|g| g.by_ref)
    }

    /// Runs the body up to its next `yield` or its end.
    /// The current fiber's object number, 0 outside any.
    pub(crate) fn current_fiber_number(&self) -> u32 {
        self.current_fiber().map_or(0, |fiber| fiber.id() as u32)
    }

    pub fn resume(&self, generator: &Generator, input: Resume) -> Result<()> {
        // What is thrown or sent to a generator goes to the one it delegates
        // to, which must not be running.
        if !matches!(input, Resume::Close)
            && generator.state.borrow().frame.as_ref().is_some_and(|f| f.delegates_to_running())
        {
            return Err(self.error("Cannot resume an already running generator"));
        }
        let fiber = self.current_fiber_number();
        let first;
        let mut frame = {
            let mut state = generator.state.borrow_mut();
            if state.running {
                return Err(self.error("Cannot resume an already running generator"));
            }
            let Some(frame) = state.frame.take() else {
                // Already finished: a thrown-in exception comes straight back.
                return match input {
                    Resume::Throw(e) => Err(Unwind::Throw(e)),
                    _ => Ok(()),
                };
            };
            state.running = true;
            state.fiber = fiber;
            first = !state.started;
            if state.started {
                state.advanced = true;
            }
            state.started = true;
            frame
        };
        frame.closing |= matches!(input, Resume::Close);
        let (file, line) = self.location();
        // Resumed by a built-in, such as `Generator::next()`, the generator
        // has no call site.
        let from_internal = self.stack.borrow().last().map_or(self.shutting_down.get(), |e| e.internal && !e.inlined);
        let depth = self.stack.borrow().len();
        self.stack.borrow_mut().push(StackEntry {
            function: generator.name.clone(),
            class: generator.class.clone(),
            object: generator.scope.1.clone(),
            args: frame.arguments.clone(),
            named_args: Vec::new(),
            sensitive: frame.function.clone().filter(|f| crate::compile::attributes::has_sensitive_parameters(f)),
            secret: 0,
            file: if from_internal { Default::default() } else { file.clone() },
            line,
            internal: false,
            inlined: false,
        });
        let outer_file = self.file.replace(generator.file.clone());
        let outer_line = self.line.replace(generator.line.get());
        let outer_scope = self.scope.replace(generator.scope.clone());

        let hook = generator.hook_of.get().zip(generator.scope.1.as_ref());
        let entered = hook.filter(|(name, object)| self.enter_hook(object, name));
        let (frame, stop) = self.run_generator_frame(frame, input, first);
        if let Some((name, object)) = entered {
            self.leave_hook(object, name);
        }

        generator.line.set(self.line.get());
        self.stack.borrow_mut().truncate(depth);
        *self.file.borrow_mut() = outer_file;
        self.line.set(outer_line);
        let inner = self.scope.replace(outer_scope);
        drop(inner);

        let mut state = generator.state.borrow_mut();
        state.running = false;
        match stop {
            Stop::Yield(yielded) => {
                state.frame = frame;
                let old = (
                    std::mem::replace(&mut state.key, yielded.key),
                    std::mem::replace(&mut state.value, yielded.value),
                    std::mem::replace(&mut state.cell, yielded.cell),
                );
                drop(state);
                drop(old);
                Ok(())
            }
            Stop::Return(outcome) => {
                state.finished = true;
                let old = (std::mem::take(&mut state.key), std::mem::take(&mut state.value), state.cell.take());
                drop(state);
                drop(old);
                match outcome {
                    Ok(value) => {
                        generator.state.borrow_mut().return_value = Some(value);
                        Ok(())
                    }
                    Err(e) => Err(e),
                }
            }
        }
    }

    /// Runs to the first `yield` if the generator has not started.
    pub fn ensure_started(&self, generator: &Generator) -> Result<()> {
        if !generator.state.borrow().started {
            self.resume(generator, Resume::Send(Value::Null))?;
        }
        Ok(())
    }

    pub fn rewind_generator(&self, generator: &Generator) -> Result<()> {
        self.ensure_started(generator)?;
        if generator.state.borrow().advanced {
            return Err(self.throw_new("Exception", "Cannot rewind a generator that was already run"));
        }
        Ok(())
    }

    /// Lets the `finally` blocks of an unfinished generator run when it is
    /// destroyed.
    pub fn close_generator(&self, generator: &Generator) -> Result<()> {
        let unfinished = {
            let state = generator.state.borrow();
            state.started && !state.finished && !state.running
        };
        if unfinished {
            match self.resume(generator, Resume::Close) {
                Err(Unwind::CloseGenerator) => {}
                other => other?,
            }
        }
        Ok(())
    }
}
