//! The ffi extension: C declarations, C data and calls into libraries
//! through libffi (`blitz-ffi`).
//!
//! Behaviour and messages follow php-src ext/ffi/ffi.c (BSD-3-Clause, The PHP
//! Group and Contributors; see THIRD_PARTY_NOTICES.md).

mod calls;
mod data;
mod objects;
mod operators;
mod parser;
mod types;

use crate::builtin::Table;
use crate::ext::optional::Extension;

pub use objects::{callable, check_clone, class_name, clone_state};
pub use operators::operate;

pub const EXTENSION: Extension = Extension {
    name: "FFI",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("ffi.php"),
    constants: "",
    ini: &[("ffi.enable", "preload"), ("ffi.preload", "")],
    owns: |_| false,
    start: |_| Ok(()),
    alter: |_, name, _| Ok(!name.starts_with("ffi.")),
};

fn register(table: &mut Table) {
    objects::register(table);
}
