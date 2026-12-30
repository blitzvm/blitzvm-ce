//! The pcntl extension on the C library (`blitz-pcntl`): copying and replacing
//! the process, waiting for children, signals, priorities and processors.
//!
//! Behaviour follows php-src ext/pcntl (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

mod process;
mod signals;

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

pub(crate) use signals::{deliver, dispatch_queued};

pub const EXTENSION: Extension = Extension {
    name: "pcntl",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("pcntl.php"),
    constants: include_str!("constants.tsv"),
    ini: &[],
    owns: |name| name.starts_with("pcntl_"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

#[derive(Default)]
struct Pcntl {
    /// What `pcntl_signal` was given, by signal.
    handlers: RefCell<HashMap<i32, Value>>,
    /// A handler is running; others wait for it.
    delivering: Cell<bool>,
    last_error: Cell<i32>,
}

impl Drop for Pcntl {
    /// The request ends: signals do again what they did before it.
    fn drop(&mut self) {
        for (&signal, handler) in self.handlers.get_mut().iter() {
            if !matches!(handler, Value::Int(0)) {
                // It was set once, so it can be set back.
                let _ = blitz_pcntl::set_action(signal, blitz_pcntl::Action::Default, false);
            }
        }
        blitz_pcntl::set_asynchronous(false);
        blitz_pcntl::forget_signals();
    }
}

fn register(table: &mut Table) {
    process::register(table);
    signals::register(table);
    table.add("pcntl_get_last_error", last_error);
    table.add("pcntl_errno", last_error);
    table.add("pcntl_strerror", strerror);
}

fn last_error(interp: &Interp, _: &mut Args) -> Result<Value> {
    Ok(Value::Int(i64::from(interp.state::<Pcntl>().last_error.get())))
}

fn strerror(_: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(blitz_pcntl::error_text(args.int(0) as i32)))
}

fn keep_error(interp: &Interp, error: i32) {
    interp.state::<Pcntl>().last_error.set(error);
}

/// A warning that names the function.
fn warn(interp: &Interp, args: &Args, message: impl std::fmt::Display) -> Result<()> {
    interp.warning(format!("{}(): {message}", args.function.name))
}

/// Keeps the error, warns of it in the system's words and answers `false`.
fn failed(interp: &Interp, args: &Args, error: i32) -> Result<Value> {
    keep_error(interp, error);
    warn(interp, args, String::from_utf8_lossy(&blitz_pcntl::error_text(error)))?;
    Ok(Value::Bool(false))
}

fn argument(args: &Args, position: usize, message: &str) -> String {
    let parameter = &args.function.params[position].name;
    format!("{}(): Argument #{} (${parameter}) {message}", args.function.name, position + 1)
}

fn value_error(interp: &Interp, args: &Args, position: usize, message: &str) -> Unwind {
    interp.value_error(argument(args, position, message))
}

fn type_error(interp: &Interp, args: &Args, position: usize, message: &str) -> Unwind {
    interp.type_error(argument(args, position, message))
}
