//! The posix extension on the C library (`blitz-posix`): processes, users,
//! groups, terminals, special files and resource limits.
//!
//! Behaviour follows php-src ext/posix (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

mod files;
mod process;
mod users;

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::Value;
use std::cell::Cell;

pub const EXTENSION: Extension = Extension {
    name: "posix",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: "",
    constants: include_str!("constants.tsv"),
    ini: &[],
    owns: |name| name.starts_with("posix_"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

/// What the last call that failed left in `errno`.
#[derive(Default)]
struct LastError(Cell<i32>);

fn register(table: &mut Table) {
    files::register(table);
    process::register(table);
    users::register(table);
    table.add("posix_get_last_error", last_error);
    table.add("posix_errno", last_error);
    table.add("posix_strerror", strerror);
}

fn last_error(interp: &Interp, _: &mut Args) -> Result<Value> {
    Ok(Value::Int(i64::from(interp.state::<LastError>().0.get())))
}

fn strerror(_: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(blitz_posix::strerror(args.int(0) as i32)))
}

/// `false`, after keeping the error for `posix_get_last_error()`.
fn failed(interp: &Interp, error: i32) -> Result<Value> {
    interp.state::<LastError>().0.set(error);
    Ok(Value::Bool(false))
}

/// The result of a call that only succeeds or fails.
fn done(interp: &Interp, result: blitz_posix::Result<()>) -> Result<Value> {
    match result {
        Ok(()) => Ok(Value::Bool(true)),
        Err(error) => failed(interp, error),
    }
}

fn value_error(interp: &Interp, args: &Args, position: usize, message: &str) -> Unwind {
    let parameter = &args.function.params[position].name;
    let text = format!("{}(): Argument #{} (${parameter}) {message}", args.function.name, position + 1);
    interp.throw_new("ValueError", text)
}
