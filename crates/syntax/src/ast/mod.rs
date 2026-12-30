//! The syntax tree. It follows the source closely: nothing is folded or
//! rewritten, so that compile-time checks see what was written.

mod decl;
mod expr;
mod name;
mod stmt;
mod types;

pub use decl::*;
pub use expr::*;
pub use name::*;
pub use stmt::*;
pub use types::*;

/// Where a node is in the source.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Span {
    /// The line the node starts on, counted from 1.
    pub line: u32,
    /// The line its last token is on.
    pub end_line: u32,
    /// Byte offset of its first byte.
    pub start: u32,
    /// Byte offset just past its last byte.
    pub end: u32,
}

/// One parsed file.
#[derive(Clone, Debug, Default)]
pub struct Program {
    /// The top-level statements. Inline HTML is among them.
    pub statements: Vec<Stmt>,
    /// Deprecations and warnings PHP raises while it reads the file.
    pub warnings: Vec<Warning>,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Warning {
    pub message: Vec<u8>,
    pub line: u32,
}
