//! How execution leaves the normal path.

use blitz_runtime::{Object, Value};

/// Why execution stops and unwinds.
pub enum Unwind {
    /// A thrown exception or error, travelling to a `catch`.
    Throw(Object),
    /// `exit()`, or a fatal error that has already been reported. The exit
    /// status is in the interpreter.
    Exit,
    /// A generator is being destroyed; only `finally` blocks run.
    CloseGenerator,
}

pub type Result<T = Value> = std::result::Result<T, Unwind>;
