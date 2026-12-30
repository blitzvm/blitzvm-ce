//! An interpreter for PHP. `blitz_compiler` turns the syntax tree of
//! `blitz_syntax` into register bytecode, which this crate runs.
//!
//! The pieces:
//! - `interp`: the state of one run and how a script starts and ends;
//! - `machine`: the loop that runs the instructions, one function each;
//! - `ops`: operators;
//! - `place`: writing through variables, elements and properties;
//! - `call`: functions, arguments, callables and closures;
//! - `class`: classes, objects, properties and methods;
//! - `errors`, `exceptions`, `output`: what a script says;
//! - `ext`: the built-in functions, one folder per extension.

pub mod arrayaccess;
pub mod builtin;
pub mod call;
pub mod class;
pub mod compile;
pub mod constants;
pub mod control;
mod deprecation;
pub mod command_line;
pub mod convert;
pub mod errors;
pub mod exceptions;
pub mod fiber;
mod gc;
pub mod ext;
pub mod frame;
pub mod generator;
pub mod include;
mod typed_references;
pub mod ini;
mod quantity;
pub mod interp;
pub mod limits;
pub mod machine;
pub mod ops;
pub mod output;
pub mod place;
pub mod types;
pub mod web;

pub use control::Unwind;
pub use interp::{Interp, Options};
