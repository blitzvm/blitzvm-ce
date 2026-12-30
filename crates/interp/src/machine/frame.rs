//! One call's state, and reading and writing its registers.

use super::generators::Delegate;
use super::iteration::Iteration;
use crate::generator::Resume;
use crate::call::Function;
use crate::call::Passed;
use crate::call::callable::Target;
use crate::control::Result;
use crate::frame::Vars;
use crate::interp::Interp;
use crate::place::Place;
use blitz_compiler::bytecode::{self, Register};
use blitz_runtime::{Cell, Object, Slot, Str, Value};
use std::collections::HashSet;
use std::rc::Rc;

/// A variable register. It becomes a reference once something shares it.
pub enum Variable {
    Value(Value),
    Reference(Cell),
}

/// What a temporary register holds.
pub enum Temporary {
    Value(Value),
    /// Storage that reading leaves in the register, as a variable does.
    Reference(Cell),
    /// The place reached by the `Place…` instructions so far.
    Place(Box<Place>),
    /// The state of a `foreach`.
    Iteration(Box<Iteration>),
    /// Where a `finally` block goes on.
    After(After),
    /// What a `yield from` takes its values from.
    Delegate(Box<Delegate>),
    /// The error level `@` took away.
    Silence(i64),
}

pub enum After {
    At(usize),
    Throw(Object),
    /// The generator is being closed.
    Close,
}

/// A call between its `Init` and its `Call`.
pub struct PendingCall {
    /// `None` for `new` of a class without a constructor.
    pub target: Option<Target>,
    pub arguments: Vec<Passed>,
    /// The object `new` made.
    pub constructing: Option<Object>,
    /// The built-in function called is left out of traces.
    pub inlined: bool,
    /// A closure called through its `__invoke` method.
    pub invoked: bool,
}

impl PendingCall {
    pub fn new(target: Target) -> PendingCall {
        PendingCall { target: Some(target), arguments: Vec::new(), constructing: None, inlined: false, invoked: false }
    }
}

pub struct Frame {
    pub code: Rc<bytecode::Function>,
    /// All the functions and classes of the file the code is in.
    pub unit: Rc<bytecode::Unit>,
    /// `None` for the code of a file.
    pub function: Option<Rc<Function>>,
    /// The index of the next instruction.
    pub position: usize,
    /// `Value::Uninit` in a variable that was never written.
    pub variables: Vec<Variable>,
    pub temporaries: Vec<Temporary>,
    pub calls: Vec<PendingCall>,
    /// The arguments as passed, for `func_get_args()`.
    pub arguments: Vec<Slot>,
    /// Which parameters were given a value by the caller.
    pub passed: Vec<bool>,
    /// The named variables that have no register of their own.
    pub vars: Vars,
    /// The `Interp::globals_changes` this frame has taken up.
    pub globals_seen: u64,
    /// The code of an `include` or `eval`, which ends like a call does.
    pub included: bool,
    /// What a suspended generator was woken up with, until the instruction
    /// after the `yield` takes it.
    pub resumed: Option<Resume>,
    /// The generator is being destroyed: only `finally` blocks still run.
    pub closing: bool,
    /// The key the next `yield` without one gets.
    pub next_key: i64,
    /// The `static` variables a file's code has initialised; a function
    /// keeps its own.
    pub file_statics: Vec<(usize, Cell)>,
    /// The classes a file declared before it started.
    pub declared: HashSet<u32>,
    /// Where the caller wants the result.
    pub destination: Option<Register>,
    /// The object, if this is its constructor.
    pub constructing: Option<Object>,
    /// The closure being run, which lives at least as long as the call.
    pub closure: Option<Object>,
    /// Where the call was written, unless a built-in made it.
    pub call_site: Option<(Str, u32)>,
    /// The caller's file, line and class scope, to go back to.
    pub outer: (Str, u32),
    pub outer_scope: (Option<usize>, Option<Object>, Option<usize>),
}

impl Frame {
    pub fn new(code: Rc<bytecode::Function>, unit: Rc<bytecode::Unit>) -> Frame {
        Frame {
            variables: code.variables.iter().map(|_| Variable::Value(Value::Uninit)).collect(),
            temporaries: (0..code.temporaries).map(|_| Temporary::Value(Value::Null)).collect(),
            code,
            unit,
            function: None,
            position: 0,
            calls: Vec::new(),
            arguments: Vec::new(),
            passed: Vec::new(),
            vars: Vars::default(),
            globals_seen: 0,
            included: false,
            resumed: None,
            closing: false,
            next_key: 0,
            file_statics: Vec::new(),
            declared: HashSet::new(),
            destination: None,
            constructing: None,
            closure: None,
            call_site: None,
            outer: Default::default(),
            outer_scope: Default::default(),
        }
    }
}

pub fn index(register: Register) -> usize {
    match register {
        Register::Variable(i) | Register::Temporary(i) => i as usize,
    }
}

impl Interp {
    /// The value in a register. A temporary value is taken out; reading a
    /// variable that was never written warns.
    pub(super) fn read(&self, frame: &mut Frame, register: Register) -> Result<Value> {
        let Register::Temporary(i) = register else {
            return self.peek(frame, register);
        };
        let slot = &mut frame.temporaries[i as usize];
        match slot {
            Temporary::Value(value) => Ok(std::mem::take(value)),
            // The reference goes too: holding on to it would keep what it
            // names looking shared.
            Temporary::Reference(_) => {
                let Temporary::Reference(cell) = std::mem::replace(slot, Temporary::Value(Value::Null)) else {
                    unreachable!("matched above");
                };
                Ok(cell.borrow().clone())
            }
            _ => Ok(Value::Null),
        }
    }

    /// Like `read`, but a temporary stays.
    pub(super) fn peek(&self, frame: &mut Frame, register: Register) -> Result<Value> {
        let i = match register {
            Register::Temporary(i) => {
                return Ok(match &frame.temporaries[i as usize] {
                    Temporary::Value(value) => value.clone(),
                    Temporary::Reference(cell) => cell.borrow().clone(),
                    _ => Value::Null,
                });
            }
            Register::Variable(i) => i as usize,
        };
        let value = self.quietly(frame, i);
        if !matches!(value, Value::Uninit) {
            return Ok(value);
        }
        let name = String::from_utf8_lossy(&frame.code.variables[i]).into_owned();
        // A superglobal is a global variable in every scope.
        let superglobal = matches!(name.as_str(), "_SESSION" | "_SERVER" | "_ENV" | "_GET" | "_POST" | "_COOKIE" | "_FILES" | "_REQUEST");
        let kind = if superglobal { "global variable" } else { "variable" };
        self.warning(format!("Undefined {kind} ${name}"))?;
        Ok(Value::Null)
    }

    /// A string from a register: a name.
    pub(super) fn read_name(&self, frame: &mut Frame, register: Register) -> Result<Str> {
        let value = self.read(frame, register)?;
        self.to_string(&value)
    }

    /// A variable's value, `Uninit` if it was never written.
    pub(super) fn quietly(&self, frame: &Frame, index: usize) -> Value {
        match &frame.variables[index] {
            Variable::Value(value) => value.clone(),
            Variable::Reference(cell) => cell.borrow().clone(),
        }
    }

    /// Writes to a variable, or puts a value in a temporary.
    pub(super) fn store(&self, frame: &mut Frame, register: Register, value: Value) {
        match register {
            Register::Temporary(_) => self.hold(frame, register, Temporary::Value(value)),
            // The old value goes after the new one is in place, for destructors.
            Register::Variable(i) => {
                let old = match &mut frame.variables[i as usize] {
                    Variable::Value(current) => std::mem::replace(current, value),
                    Variable::Reference(cell) => return self.write_reference(cell, value),
                };
                drop(old);
            }
        }
    }

    pub(super) fn hold(&self, frame: &mut Frame, register: Register, temporary: Temporary) {
        let old = std::mem::replace(&mut frame.temporaries[index(register)], temporary);
        drop(old);
    }

    pub(super) fn free(&self, frame: &mut Frame, register: Register) {
        if let Register::Temporary(_) = register {
            self.hold(frame, register, Temporary::Value(Value::Null));
        }
    }

    /// The variable's storage as a reference, shared from now on.
    pub(super) fn reference(&self, frame: &mut Frame, index: usize) -> Cell {
        if let Variable::Reference(cell) = &frame.variables[index] {
            if matches!(*cell.borrow(), Value::Uninit) {
                *cell.borrow_mut() = Value::Null;
            }
            return cell.clone();
        }
        let value = match self.quietly(frame, index) {
            Value::Uninit => Value::Null,
            value => value,
        };
        let cell = value.cell();
        frame.variables[index] = Variable::Reference(cell.clone());
        cell
    }

    /// Makes a variable refer to other storage (`=&`, `global`, `static`). The
    /// name moves in the scope's table too.
    pub(super) fn bind_variable(&self, frame: &mut Frame, index: usize, cell: Cell) {
        let name = &frame.code.variables[index];
        if self.is_global_scope(frame) || frame.vars.borrow().contains_key(name) {
            let old = frame.vars.borrow_mut().insert(name.clone(), cell.clone());
            drop(old);
        }
        let old = std::mem::replace(&mut frame.variables[index], Variable::Reference(cell));
        drop(old);
    }
}
