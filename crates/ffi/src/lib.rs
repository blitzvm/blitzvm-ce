//! C libraries, memory and calls for the ffi extension, over libffi.

mod call;
pub mod memory;
mod sys;

pub use call::{Closure, Handler, Layout, Signature, call, preparable, size_of};
pub use blitz_library::Library;
