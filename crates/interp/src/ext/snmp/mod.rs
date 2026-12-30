//! The snmp extension, on net-snmp loaded at run time.
//!
//! Behaviour follows php-src ext/snmp/snmp.c (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

mod object;
mod options;
mod query;
mod session;
mod value;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::{Str, Value};
use std::cell::Cell;
use std::ffi::CString;

pub use blitz_netsnmp::available;

pub const EXTENSION: Extension = Extension {
    name: "snmp",
    listed: true,
    functions: register,
    methods: object::methods,
    prelude: include_str!("snmp.php"),
    constants: include_str!("constants.tsv"),
    ini: &[],
    owns: |name| name.starts_with("snmp"),
    start: |_| {
        blitz_netsnmp::restore();
        Ok(())
    },
    alter: |_, _, _| Ok(true),
};

/// The setting of a request (the module globals of ext/snmp).
#[derive(Default)]
struct Globals {
    valueretrieval: Cell<i64>,
}

fn register(table: &mut Table) {
    query::register(table);
    options::register(table);
}

/// Text for the library, which ends at its first NUL.
fn c_string(bytes: &[u8]) -> CString {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    CString::new(&bytes[..end]).expect("cut at the first NUL")
}

/// A path or name argument: NUL bytes are refused.
fn without_nul(interp: &Interp, args: &Args, index: usize) -> Result<Str> {
    let text = args.str(index);
    if text.contains(&0) {
        return Err(interp.argument_value_error(args, index, "must not contain any null bytes"));
    }
    Ok(text)
}

/// The name of the enum case given as an argument.
fn case_name(value: &Value) -> Vec<u8> {
    let Value::Object(case) = value else { return Vec::new() };
    match case.props.borrow().get_str("name") {
        Some(Value::String(name)) => name.to_vec(),
        _ => Vec::new(),
    }
}

fn warning(interp: &Interp, args: &Args, message: &[u8]) -> Result<()> {
    let mut text = format!("{}(): ", args.function.name).into_bytes();
    text.extend_from_slice(message);
    interp.warning(text)
}
