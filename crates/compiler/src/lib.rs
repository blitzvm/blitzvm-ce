//! The compiler turns one file's syntax tree into a **unit** of bytecode for a
//! register machine. The machine is in `blitz-interp`, folder `machine/`.
//!
//! # Modules
//!
//! - `bytecode`: the unit, its functions and the instructions;
//! - `emit`: the one place an instruction is added to a function;
//! - `lower`: from the syntax tree to instructions, one file per family;
//! - `dump`: a unit as text, for `blitz-core --dump`.
//!
//! The files in `tests/dump/` are kept with their `--dump` text, so that a
//! change of the instructions is visible as a test failure.
//!
//! # Registers
//!
//! Every named variable of a function has a register of its own; the
//! parameters come first. Temporaries are a second set. An instruction that
//! reads a temporary takes it, so that a value goes when PHP would free it;
//! `CaseEqual`, `CaseIdentical`, `FetchListElement`, `JumpIfNotNull` and
//! `JumpIfTrueKeep` leave their operand. Reading a variable that was never
//! written warns `Undefined variable` at the instruction that reads it.
//!
//! # Writing
//!
//! A write into something nested is a chain of `Place…` instructions, one a
//! step, so that keys and names are evaluated once and from left to right.
//! The last instruction writes, refers or unsets.
//!
//! # Calls
//!
//! One `Init…` instruction finds what is called, a `Send…` instruction for
//! each argument adds it, and `Call` runs it. Whether an argument goes by
//! value or by reference is the callee's choice, known once `Init…` has run.
//!
//! # Names
//!
//! A function or constant name in a namespace is kept with its global
//! fallback; which one is meant is decided when the instruction runs.
//!
//! # Exceptions
//!
//! `catch` and `finally` blocks are found through a function's table of
//! `try` ranges. `CallFinally` enters a `finally` block and remembers where to
//! go on; `EndFinally` goes there, or goes on throwing.

pub mod bytecode;
pub mod dump;
mod emit;
mod lower;

pub use lower::{Unsupported, compile_eval, compile_expression, compile_file, compile_function, compile_listing};
