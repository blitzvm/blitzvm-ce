//! The sodium extension on the system's libsodium (`blitz-sodium`).
//!
//! Behaviour and messages follow php-src ext/sodium (BSD-3-Clause, Frank
//! Denis; see THIRD_PARTY_NOTICES.md).

mod hash;
mod public_key;
mod pwhash;
mod ristretto;
mod secret_key;
mod util;

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::Value;

pub const EXTENSION: Extension = Extension {
    name: "sodium",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("sodium.php"),
    constants: include_str!("constants.tsv"),
    ini: &[],
    owns: |name| name.starts_with("sodium_"),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

fn register(table: &mut Table) {
    hash::register(table);
    public_key::register(table);
    pwhash::register(table);
    ristretto::register(table);
    secret_key::register(table);
    util::register(table);
}

/// A `SodiumException` that is about no argument in particular.
fn failed(interp: &Interp, message: &str) -> Unwind {
    interp.throw_new("SodiumException", message)
}

/// `name(): Argument #n ($parameter) message`, counted from 0 here.
fn argument(args: &Args, index: usize, message: &str) -> String {
    let parameter = args.function.params.get(index).map_or("", |p| p.name.as_str());
    format!("{}(): Argument #{} (${parameter}) {message}", args.function.name, index + 1)
}

fn invalid(interp: &Interp, args: &Args, index: usize, message: &str) -> Unwind {
    interp.throw_new("SodiumException", argument(args, index, message))
}

/// A string argument of exactly the size a constant names.
fn fixed<const N: usize>(interp: &Interp, args: &Args, index: usize, constant: &str) -> Result<[u8; N]> {
    args.str(index).as_slice().try_into().map_err(|_| invalid(interp, args, index, &format!("must be {constant} bytes long")))
}

/// What the library computed; it says no only when something is badly wrong.
fn done<T>(interp: &Interp, result: Option<T>) -> Result<T> {
    result.ok_or_else(|| failed(interp, "internal error"))
}

fn string(bytes: impl AsRef<[u8]>) -> Value {
    Value::str(bytes.as_ref())
}

/// The string or `false`.
fn string_or_false(bytes: Option<impl AsRef<[u8]>>) -> Value {
    bytes.map_or(Value::Bool(false), string)
}

/// The string a by-reference argument holds.
fn held(args: &mut Args, index: usize) -> Option<Vec<u8>> {
    match &*args.cell(index).borrow() {
        Value::String(text) => Some(text.to_vec()),
        _ => None,
    }
}

fn hold(args: &mut Args, index: usize, value: Value) {
    let old = args.cell(index).replace(value);
    drop(old);
}
