//! What [`crate::parse`] reports when it cannot accept a file.

use std::fmt;

/// Which PHP exception class reports the problem. `php -l` prints "Parse
/// error" for one and "Fatal error" for the other.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ErrorKind {
    Parse,
    Compile,
}

/// A rejected file, with PHP's message and line.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ParseError {
    pub kind: ErrorKind,
    /// Bytes, because messages can quote pieces of the source.
    pub message: Vec<u8>,
    pub line: u32,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let message = String::from_utf8_lossy(&self.message);
        write!(f, "{message} on line {}", self.line)
    }
}

impl std::error::Error for ParseError {}
