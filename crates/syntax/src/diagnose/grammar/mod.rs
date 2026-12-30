//! Rules of PHP's grammar that mago does not enforce. Each check mirrors a
//! place where `zend_language_parser.y` accepts less than mago does, and
//! reports the token PHP's parser would stop at.

mod lists;
mod names;
mod statements;
mod types;
mod variables;
mod walk;

use mago_syntax::cst;
use mago_syntax::walker::MutWalker;

use super::{Found, Lexeme, scan::found};
use crate::error::ErrorKind;
use crate::source::Source;

/// Collects the violations of one file.
pub(super) struct Grammar<'a> {
    source: Source<'a>,
    lexemes: &'a [Lexeme],
    /// The violation nearest the start of the file.
    first: Option<Found>,
    /// Starts of the `const` and `__halt_compiler` allowed where they are.
    top_level: Vec<u32>,
    /// Starts of the `(void)` casts allowed where they are.
    void_casts: Vec<u32>,
    /// Starts of the `list(...)` that something is assigned to.
    targets: Vec<u32>,
    /// Whether the first namespace declaration used braces.
    braced_namespaces: Option<bool>,
}

pub(super) fn check(
    source: Source<'_>,
    lexemes: &[Lexeme],
    program: &cst::Program<'_>,
) -> Option<Found> {
    let mut grammar = Grammar {
        source,
        lexemes,
        first: None,
        top_level: Vec::new(),
        void_casts: Vec::new(),
        targets: Vec::new(),
        braced_namespaces: None,
    };
    grammar.walk_program(program, &mut ());
    grammar.first
}

impl Grammar<'_> {
    fn report(&mut self, found: Found) {
        if self.first.as_ref().is_none_or(|first| found.at < first.at) {
            self.first = Some(found);
        }
    }

    /// "syntax error, unexpected ..." at the token starting at or after `at`.
    fn unexpected(&mut self, at: u32, expected: Option<&str>) {
        let index = self.lexemes.partition_point(|t| t.start < at);
        let found = super::unexpected(self.source, self.lexemes, index, expected);
        self.report(found);
    }

    /// The same for the token after the one starting at or after `at`.
    fn unexpected_after(&mut self, at: u32, expected: Option<&str>) {
        let index = self.lexemes.partition_point(|t| t.start < at) + 1;
        let found = super::unexpected(self.source, self.lexemes, index, expected);
        self.report(found);
    }

    /// An error with its own message.
    fn fatal(&mut self, at: u32, message: &str) {
        let mut error = found(self.source, at, message);
        error.error.kind = ErrorKind::Compile;
        self.report(error);
    }
}
