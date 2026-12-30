//! Fibers. A fiber's function runs on a stack of its own, and
//! `Fiber::suspend()` may be called any number of calls deep inside it.
//!
//! A generator needs none of this, being just its frame. A fiber needs
//! "suspend whatever fiber is running", which the `generator` crate offers.
//!
//! The functions of that crate used here are marked deprecated in favour of a
//! handle passed to the body, which is what a fiber cannot use.
#![allow(deprecated)]

use crate::control::{Result, Unwind};
use crate::interp::{Interp, StackEntry};
use crate::limits::{StackBounds, FIBER_STACK_ROOM};
use blitz_runtime::{Array, Object, Value};
use generator::{Generator, Gn};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What a suspended (or new) fiber is woken up with.
pub enum Resume {
    Value(Value),
    Throw(Object),
    /// The fiber is being destroyed: run the `finally` blocks and stop.
    Close,
}

/// What a fiber hands back when it stops.
pub enum Stopped {
    Suspended(Value),
    Ended(Result<Value>),
}

#[derive(Clone, Copy, PartialEq)]
enum Status {
    NotStarted,
    Suspended,
    Running,
    Returned,
    Threw,
    /// A fatal error inside it ended the script.
    Bailed,
}

type Body = Generator<'static, Resume, Stopped>;

/// What a new fiber's body picks up on its own stack. The crate asks for a
/// body that could move to another thread, so it may capture nothing that
/// cannot (the interpreter uses `Rc`); fibers never leave this thread.
struct Start {
    interp: Rc<Interp>,
    callback: Value,
    args: Vec<Value>,
}

thread_local! {
    static STARTING: RefCell<Option<Start>> = const { RefCell::new(None) };
}

fn body() -> Stopped {
    let start = STARTING.with(|s| s.borrow_mut().take()).expect("set by start_fiber");
    start.interp.limits.stack.set(StackBounds::here(FIBER_STACK_ROOM));
    let outcome = match generator::get_yield::<Resume>() {
        Some(Resume::Value(_)) => start.interp.call_value(&start.callback, start.args),
        Some(Resume::Throw(e)) => Err(Unwind::Throw(e)),
        Some(Resume::Close) | None => Ok(Value::Null),
    };
    Stopped::Ended(outcome)
}

pub struct Fiber {
    callback: Value,
    /// Taken out while the fiber runs.
    body: RefCell<Option<Body>>,
    status: Cell<Status>,
    closing: Cell<bool>,
    return_value: RefCell<Value>,
    /// Where the fiber was when it suspended.
    context: RefCell<Context>,
    /// Where its calls start in the stack while it runs.
    depth: Cell<usize>,
    /// The VM stack PHP gives a started fiber and frees when it ends. Nothing
    /// is kept in it here; it is what a fiber counts for against
    /// `memory_limit`. The `Rc` is one of the interpreter's, to count them.
    vm_stack: RefCell<Option<(Vec<u8>, Rc<()>)>>,
}

/// The parts of the interpreter's state that belong to the running code.
#[derive(Default)]
struct Context {
    /// The calls made inside the fiber.
    stack: Vec<StackEntry>,
    file: Rc<Vec<u8>>,
    line: u32,
    scope: (Option<usize>, Option<Object>, Option<usize>),
    /// `error_reporting` as the fiber left it, which `@` changes.
    error_reporting: Option<i64>,
    /// `None` until the body has run.
    stack_bounds: Option<StackBounds>,
}

/// The size of a fiber's stack in machine words (16 MB).
const STACK_WORDS: usize = 2 * 1024 * 1024;
const MINIMUM_STACK_BYTES: i64 = 2 * 4096;
/// ZEND_FIBER_VM_STACK_SIZE.
const VM_STACK_BYTES: usize = 16 * 1024;

impl Fiber {
    pub fn new(callback: Value) -> Fiber {
        Fiber {
            callback,
            body: RefCell::default(),
            status: Cell::new(Status::NotStarted),
            closing: Cell::new(false),
            return_value: RefCell::default(),
            context: RefCell::default(),
            depth: Cell::new(0),
            vm_stack: RefCell::default(),
        }
    }

    /// The callable and what it returned, for the collector.
    pub(crate) fn held_values(&self) -> [Value; 2] {
        [self.callback.clone(), self.return_value.borrow().clone()]
    }

    pub fn is_started(&self) -> bool {
        self.status.get() != Status::NotStarted
    }

    pub fn is_suspended(&self) -> bool {
        self.status.get() == Status::Suspended
    }

    pub fn is_running(&self) -> bool {
        self.status.get() == Status::Running
    }

    pub fn is_terminated(&self) -> bool {
        matches!(self.status.get(), Status::Returned | Status::Threw | Status::Bailed)
    }
}

impl Interp {
    fn check_fiber_switching(&self) -> Result<()> {
        match self.fibers_blocked.get() {
            true => Err(self.fiber_error("Cannot switch fibers in current execution context")),
            false => Ok(()),
        }
    }

    pub fn start_fiber(&self, object: &Object, fiber: &Rc<Fiber>, args: Vec<Value>) -> Result<Value> {
        self.check_fiber_switching()?;
        if fiber.is_started() {
            return Err(self.fiber_error("Cannot start a fiber that has already been started"));
        }
        let interp = self.self_ref.upgrade().expect("the interpreter is running");
        let start = Start { interp, callback: fiber.callback.clone(), args };
        let stacks = self.fiber_stacks.clone();
        *fiber.vm_stack.borrow_mut() = Some((vec![0; VM_STACK_BYTES], stacks));
        // The stacks alone can be more than the script may have.
        let held = (Rc::strong_count(&self.fiber_stacks) - 1) * VM_STACK_BYTES;
        if let Ok(limit) = usize::try_from(self.ini.get_int("memory_limit"))
            && held > limit
        {
            return Err(self.memory_exhausted(limit, VM_STACK_BYTES));
        }
        // zend_fiber_stack_allocate refuses less than a page and its guard.
        let size = self.ini.get("fiber.stack_size").filter(|value| !value.is_empty());
        if size.is_some_and(|value| (0..MINIMUM_STACK_BYTES).contains(&crate::quantity::parse_quantity(&value))) {
            let message = format!("Fiber stack size is too small, it needs to be at least {MINIMUM_STACK_BYTES} bytes");
            return Err(self.throw_new("Exception", message));
        }
        STARTING.with(|s| *s.borrow_mut() = Some(start));
        *fiber.body.borrow_mut() = Some(Gn::<Resume>::new_opt(STACK_WORDS, body));
        fiber.context.borrow_mut().scope = self.scope.borrow().clone();
        fiber.context.borrow_mut().file = self.file.borrow().clone();
        fiber.context.borrow_mut().line = self.line.get();
        // A new fiber is not silenced by an `@` around `start`.
        let configured = self.ini.get("error_reporting").filter(|value| !value.is_empty());
        fiber.context.borrow_mut().error_reporting = configured.map(|value| crate::ini::parse_quantity(&value));
        self.switch_to_fiber(object, fiber, Resume::Value(Value::Null))
    }

    pub fn resume_fiber(&self, object: &Object, fiber: &Rc<Fiber>, input: Resume) -> Result<Value> {
        self.check_fiber_switching()?;
        if !fiber.is_suspended() {
            return Err(self.fiber_error("Cannot resume a fiber that is not suspended"));
        }
        self.switch_to_fiber(object, fiber, input)
    }

    /// Runs the fiber until it suspends (giving the value passed to
    /// `suspend`) or ends (giving null).
    fn switch_to_fiber(&self, object: &Object, fiber: &Rc<Fiber>, input: Resume) -> Result<Value> {
        let Some(mut body) = fiber.body.borrow_mut().take() else {
            return Err(self.fiber_error("Cannot resume a fiber that is not suspended"));
        };
        fiber.status.set(Status::Running);
        let depth = self.stack.borrow().len();
        fiber.depth.set(depth);
        let inside = std::mem::take(&mut *fiber.context.borrow_mut());
        self.stack.borrow_mut().extend(inside.stack);
        let outer_file = self.file.replace(inside.file);
        let outer_line = self.line.replace(inside.line);
        let outer_scope = self.scope.replace(inside.scope);
        let outer_bounds = self.limits.stack.get();
        if let Some(bounds) = inside.stack_bounds {
            self.limits.stack.set(bounds);
        }
        let outer_reporting = self.errors.reporting.get();
        if let Some(reporting) = inside.error_reporting {
            self.errors.reporting.set(reporting);
        }
        self.fibers.borrow_mut().push(object.clone());

        let stopped = body.send(input);

        let popped = self.fibers.borrow_mut().pop();
        let inside = Context {
            // A fatal error empties the stack.
            stack: {
                let mut stack = self.stack.borrow_mut();
                let depth = depth.min(stack.len());
                stack.split_off(depth)
            },
            file: self.file.replace(outer_file),
            line: self.line.replace(outer_line),
            scope: self.scope.replace(outer_scope),
            error_reporting: Some(self.errors.reporting.replace(outer_reporting)),
            stack_bounds: Some(self.limits.stack.replace(outer_bounds)),
        };
        drop(popped);
        match stopped {
            Stopped::Suspended(value) => {
                *fiber.context.borrow_mut() = inside;
                *fiber.body.borrow_mut() = Some(body);
                fiber.status.set(Status::Suspended);
                Ok(value)
            }
            Stopped::Ended(outcome) => {
                // Lets the coroutine finish, so that dropping it is quiet.
                while !body.is_done() {
                    body.resume();
                }
                drop(inside);
                *fiber.vm_stack.borrow_mut() = None;
                match outcome {
                    Ok(value) => {
                        fiber.status.set(Status::Returned);
                        *fiber.return_value.borrow_mut() = value;
                        Ok(Value::Null)
                    }
                    Err(e) => {
                        let bailed = matches!(e, Unwind::Exit) && self.errors.bailed.get();
                        fiber.status.set(if bailed { Status::Bailed } else { Status::Threw });
                        Err(e)
                    }
                }
            }
        }
    }

    /// `Fiber::suspend()`: back to whoever started or resumed the fiber.
    pub fn suspend_fiber(&self, value: Value) -> Result<Value> {
        self.check_fiber_switching()?;
        let Some(current) = self.current_fiber() else {
            return Err(self.fiber_error("Cannot suspend outside of a fiber"));
        };
        if current.internal::<Fiber>().is_some_and(|f| f.closing.get()) {
            return Err(self.fiber_error("Cannot suspend in a force-closed fiber"));
        }
        drop(current);
        match generator::yield_::<Resume, Stopped>(Stopped::Suspended(value)) {
            Some(Resume::Value(value)) => Ok(value),
            Some(Resume::Throw(e)) => Err(Unwind::Throw(e)),
            Some(Resume::Close) | None => Err(Unwind::CloseGenerator),
        }
    }

    pub fn current_fiber(&self) -> Option<Object> {
        self.fibers.borrow().last().cloned()
    }

    pub fn fiber_return_value(&self, fiber: &Fiber) -> Result<Value> {
        let problem = match fiber.status.get() {
            Status::Returned => return Ok(fiber.return_value.borrow().clone()),
            Status::Threw => "The fiber threw an exception",
            Status::Bailed => "The fiber exited with a fatal error",
            Status::NotStarted => "The fiber has not been started",
            Status::Suspended | Status::Running => "The fiber has not returned",
        };
        Err(self.fiber_error(&format!("Cannot get fiber return value: {problem}")))
    }

    /// Lets the `finally` blocks of a suspended fiber run when it is
    /// destroyed.
    pub fn close_fiber(&self, object: &Object, fiber: &Rc<Fiber>) -> Result<()> {
        if !fiber.is_suspended() {
            return Ok(());
        }
        fiber.closing.set(true);
        match self.switch_to_fiber(object, fiber, Resume::Close) {
            Err(Unwind::CloseGenerator) => Ok(()),
            other => other.map(drop),
        }
    }

    /// What a fiber was made with, until it has ended.
    pub fn fiber_callable(&self, fiber: &Fiber) -> Option<Value> {
        (!fiber.is_terminated()).then(|| fiber.callback.clone())
    }

    /// The calls in progress inside a started fiber, for `ReflectionFiber`.
    pub fn fiber_trace(&self, fiber: &Rc<Fiber>) -> Option<Array> {
        match fiber.status.get() {
            // Its calls wait outside the stack.
            Status::Suspended => {
                let inside = std::mem::take(&mut fiber.context.borrow_mut().stack);
                let outer = self.stack.replace(inside);
                let trace = self.trace_array(true);
                fiber.context.borrow_mut().stack = self.stack.replace(outer);
                Some(trace)
            }
            // They are a part of the stack, up to a fiber it has switched to.
            Status::Running => {
                let start = fiber.depth.get();
                let end = self
                    .fibers
                    .borrow()
                    .iter()
                    .filter_map(|object| object.internal::<Fiber>())
                    .map(|other| other.depth.get())
                    .filter(|&depth| depth > start)
                    .min();
                let mut outer = self.stack.take();
                let after = outer.split_off(end.unwrap_or(outer.len()).min(outer.len()));
                let inside = outer.split_off(start.min(outer.len()));
                self.stack.replace(inside);
                let trace = self.trace_array(true);
                outer.extend(self.stack.take());
                outer.extend(after);
                self.stack.replace(outer);
                Some(trace)
            }
            _ => None,
        }
    }

    fn fiber_error(&self, message: &str) -> Unwind {
        self.throw_new("FiberError", message)
    }
}
