//! Stream errors: what an operation on a stream reports is collected, and when
//! it ends it is warned about, thrown or kept, as the `stream` options of its
//! context say.
//!
//! Ported from php-src `main/streams/stream_errors.c` (PHP 8.6).
//! Author: Jakub Zelenka.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::context;
use crate::builtin::{callback_reason, Args, Table};
use crate::control::{Result, Unwind};
use crate::errors::E_WARNING;
use crate::interp::Interp;
use blitz_runtime::{Array, Object, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// `PHP_STREAM_ERROR_MAX_DEPTH`.
const MAX_DEPTH: usize = 1000;

#[derive(Clone)]
struct Entry {
    /// A case of `StreamErrorCode`.
    code: &'static str,
    wrapper: String,
    /// The function a warning names.
    function: String,
    message: String,
    terminating: bool,
}

#[derive(Default)]
struct State {
    /// The operations at work, the innermost last, each with its errors.
    operations: RefCell<Vec<Vec<Entry>>>,
    /// Operations below this are the ones whose errors are being reported.
    floor: Cell<usize>,
    /// Operations refused for nesting too deeply.
    refused: Cell<usize>,
    /// The errors kept by the last operation that kept any.
    stored: RefCell<Vec<Entry>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Error,
    Exception,
    Silent,
}

pub fn register(table: &mut Table) {
    table.add("stream_last_errors", stream_last_errors);
    table.add("stream_clear_errors", stream_clear_errors);
}

/// Starts an operation: what it reports waits for [`end`].
pub fn begin(interp: &Interp) -> Result<()> {
    let state = interp.state::<State>();
    let depth = state.operations.borrow().len();
    if depth >= MAX_DEPTH {
        state.refused.set(state.refused.get() + 1);
        return interp.warning(format!(
            "Stream error operation depth exceeded ({depth}), possible infinite recursion"
        ));
    }
    state.operations.borrow_mut().push(Vec::new());
    Ok(())
}

/// Ends the operation and deals with its errors.
pub fn end(interp: &Interp, context: &Value) -> Result<()> {
    let state = interp.state::<State>();
    if state.refused.get() > 0 {
        state.refused.set(state.refused.get() - 1);
        return Ok(());
    }
    let errors = state.operations.borrow_mut().pop().unwrap_or_default();
    match errors.is_empty() {
        true => Ok(()),
        false => finish(interp, context, errors),
    }
}

/// Runs PHP code called from within an operation: what it does with streams
/// is reported by operations of its own, or at once, not with the outer one.
pub fn outside<T>(interp: &Interp, run: impl FnOnce() -> T) -> T {
    let state = interp.state::<State>();
    let floor = state.floor.replace(state.operations.borrow().len());
    let done = run();
    state.floor.set(floor);
    done
}

/// One error of the operation at work, or of one of its own.
pub fn report(
    interp: &Interp,
    context: &Value,
    code: &'static str,
    wrapper: &str,
    function: &str,
    message: String,
    terminating: bool,
) -> Result<()> {
    let entry = Entry { code, wrapper: wrapper.to_string(), function: function.to_string(), message, terminating };
    let state = interp.state::<State>();
    let mut operations = state.operations.borrow_mut();
    let floor = state.floor.get();
    if operations.len() > floor
        && let Some(current) = operations.last_mut()
    {
        current.push(entry);
        return Ok(());
    }
    drop(operations);
    finish(interp, context, vec![entry])
}

/// The case of the enum that a context option names.
fn chosen(interp: &Interp, context: &Value, name: &str, class: &str) -> Result<Option<Vec<u8>>> {
    let Some(value) = context::option(context, "stream", name) else {
        return Ok(None);
    };
    if let Value::Object(object) = &value
        && interp.instance_of_name(object.class_id(), class.as_bytes())
        && let Some(Value::String(case)) = object.props.borrow().get_str("name")
    {
        return Ok(Some(case.to_vec()));
    }
    Err(interp.type_error(format!("stream context option '{name}' must be of type {class}")))
}

/// Warns or throws, tells the handler of the context, and keeps the errors.
fn finish(interp: &Interp, context: &Value, errors: Vec<Entry>) -> Result<()> {
    let context = context::or_default(interp, context);
    // A wrong option is complained about after the errors are dealt with.
    let mut wrong = None;
    let mode = match chosen(interp, &context, "error_mode", "StreamErrorMode") {
        Ok(Some(case)) if case == b"Exception" => Mode::Exception,
        Ok(Some(case)) if case == b"Silent" => Mode::Silent,
        Ok(_) => Mode::Error,
        Err(e) => {
            wrong = Some(e);
            Mode::Error
        }
    };
    let store = match chosen(interp, &context, "error_store", "StreamErrorStore") {
        Ok(store) => store,
        Err(e) => {
            wrong = Some(e);
            None
        }
    };
    let state = interp.state::<State>();
    let outer = state.floor.replace(state.operations.borrow().len());
    let reported = tell(interp, &context, mode, &errors);
    state.floor.set(outer);

    let kept: Vec<Entry> = errors
        .into_iter()
        .filter(|entry| match store.as_deref() {
            Some(b"None") => false,
            Some(b"NonTerminating") => !entry.terminating,
            Some(b"Terminating") => entry.terminating,
            Some(b"All") => true,
            _ => match mode {
                Mode::Error => false,
                Mode::Exception => !entry.terminating,
                Mode::Silent => true,
            },
        })
        .collect();
    if !kept.is_empty() {
        state.stored.replace(kept);
    }
    reported?;
    wrong.map_or(Ok(()), Err)
}

fn tell(interp: &Interp, context: &Value, mode: Mode, errors: &[Entry]) -> Result<()> {
    let mut thrown = Ok(());
    match mode {
        Mode::Error => {
            for entry in errors {
                interp.warning(format!("{}(): {}", entry.function, entry.message))?;
            }
        }
        Mode::Exception if errors.iter().any(|entry| entry.terminating) => thrown = Err(exception(interp, errors)?),
        Mode::Exception | Mode::Silent => {}
    }
    if let Some(handler) = context::option(context, "stream", "error_handler") {
        // An exception on its way waits while the handler runs.
        let target = match interp.resolve_callable(&handler)? {
            Ok(target) => target,
            Err(reason) => {
                let reason = callback_reason(&handler, &reason);
                return Err(interp.type_error(format!("stream error handler must be a valid callback, {reason}")));
            }
        };
        let objects = error_objects(interp, errors)?;
        interp.call_with_values(&target, vec![crate::call::Passed::value(objects)])?;
    }
    thrown
}

/// The number of a case of `StreamErrorCode`, and the case.
fn code_case(interp: &Interp, name: &str) -> Result<(i64, Value)> {
    let class = interp.require_class(b"StreamErrorCode")?;
    let number = class.constants.get_index_of(name.as_bytes()).map_or(0, |at| at as i64 + 1);
    Ok((number, interp.class_constant(&class, name.as_bytes())?))
}

fn set_inside(interp: &Interp, object: &Object, name: &str, value: Value) -> Result<()> {
    let scope = Some(object.class_id());
    let outer = interp.scope.replace((scope, None, scope));
    let written = interp.write_property(object, &Rc::new(name.as_bytes().to_vec()), value);
    drop(interp.scope.replace(outer));
    written
}

fn error_objects(interp: &Interp, errors: &[Entry]) -> Result<Value> {
    let class = interp.require_class(b"StreamError")?;
    let mut objects = Vec::new();
    for entry in errors {
        let object = interp.instantiate(&class)?;
        set_inside(interp, &object, "code", code_case(interp, entry.code)?.1)?;
        set_inside(interp, &object, "message", Value::from(entry.message.as_str()))?;
        set_inside(interp, &object, "wrapperName", Value::from(entry.wrapper.as_str()))?;
        set_inside(interp, &object, "severity", Value::Int(E_WARNING))?;
        set_inside(interp, &object, "terminating", Value::Bool(entry.terminating))?;
        objects.push(Value::Object(object));
    }
    Ok(Value::array(Array::from_values(objects)))
}

/// A `StreamException` with the message and code of the first error.
fn exception(interp: &Interp, errors: &[Entry]) -> Result<Unwind> {
    let class = interp.require_class(b"StreamException")?;
    let object = interp.instantiate(&class)?;
    let first = &errors[0];
    interp.set_throwable_property(&object, "message", Value::from(first.message.as_str()));
    interp.set_throwable_property(&object, "code", Value::Int(code_case(interp, first.code)?.0));
    set_inside(interp, &object, "errors", error_objects(interp, errors)?)?;
    Ok(Unwind::Throw(object))
}

fn stream_last_errors(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let stored = interp.state::<State>().stored.borrow().clone();
    error_objects(interp, &stored)
}

fn stream_clear_errors(interp: &Interp, _args: &mut Args) -> Result<Value> {
    interp.state::<State>().stored.borrow_mut().clear();
    Ok(Value::Null)
}
