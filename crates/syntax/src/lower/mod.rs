//! From mago's syntax tree, which lives in an arena and borrows the source,
//! to our own owned tree. Names are resolved and doc comments attached here.

mod call;
mod class;
mod control;
mod decl;
mod expr;
mod literal;
mod modifiers;
mod names;
mod stmt;
mod strings;
mod types;

use mago_span::HasSpan;

use crate::ast::{Identifier, Program, Span};
use crate::error::{ErrorKind, ParseError};
use crate::source::Source;
use names::Scope;

pub(crate) struct Lowerer<'s> {
    source: Source<'s>,
    scope: Scope,
    doc_comments: DocComments,
    /// A `yield` was met in the function being lowered.
    has_yield: bool,
    /// The trait whose members are being lowered.
    trait_name: Option<Vec<u8>>,
    /// The property whose declaration is being lowered, for `__PROPERTY__`.
    property_name: Option<Vec<u8>>,
    /// The first thing found that PHP refuses to parse.
    error: Option<ParseError>,
}

/// Lowers a tree that mago parsed without errors.
pub(crate) fn lower(
    source: Source<'_>,
    doc_comments: DocComments,
    program: &mago_syntax::cst::Program<'_>,
) -> Result<Program, ParseError> {
    let mut lowerer = Lowerer {
        source,
        scope: Scope::default(),
        doc_comments,
        has_yield: false,
        trait_name: None,
        property_name: None,
        error: None,
    };
    let statements = lowerer.statements(program.statements.iter());
    match lowerer.error {
        Some(error) => Err(error),
        None => Ok(Program {
            statements,
            warnings: Vec::new(),
        }),
    }
}

impl Lowerer<'_> {
    fn span(&self, node: &impl HasSpan) -> Span {
        let span = node.span();
        self.source.span(span.start.offset, span.end.offset)
    }

    /// The span from the start of `first` to the end of `last`.
    fn span_between(&self, first: &impl HasSpan, last: &impl HasSpan) -> Span {
        self.source
            .span(first.span().start.offset, last.span().end.offset)
    }

    fn identifier(&self, name: &mago_syntax::cst::LocalIdentifier<'_>) -> Identifier {
        Identifier {
            name: name.value.to_vec(),
            span: self.span(name),
        }
    }

    /// A variable's name without its `$`.
    fn variable_name(&self, variable: &mago_syntax::cst::DirectVariable<'_>) -> Identifier {
        Identifier {
            name: variable.name[1..].to_vec(),
            span: self.span(variable),
        }
    }

    /// Records an error PHP raises while parsing; only the first is kept.
    fn reject(&mut self, kind: ErrorKind, message: impl Into<Vec<u8>>, line: u32) {
        self.error.get_or_insert(ParseError {
            kind,
            message: message.into(),
            line,
        });
    }

    /// The doc comment a declaration takes when PHP's parser reaches `node`.
    fn take_doc_comment(&mut self, node: &impl HasSpan) -> Option<Vec<u8>> {
        self.doc_comments.take(node.span().start.offset)
    }
}

/// PHP keeps the last `/** */` comment until a declaration takes it or a `}`
/// drops it.
pub(crate) struct DocComments {
    /// In source order: where a doc comment or a `}` ends, and the comment.
    events: Vec<(u32, Option<Vec<u8>>)>,
}

impl DocComments {
    pub(crate) fn new(events: Vec<(u32, Option<Vec<u8>>)>) -> Self {
        DocComments { events }
    }

    /// Hides the comment pending at `at`, to be given back by `restore`.
    fn set_aside(&mut self, at: u32) -> (usize, Option<Vec<u8>>) {
        let before = self.events.partition_point(|&(end, _)| end <= at);
        let comment = before.checked_sub(1).and_then(|last| self.events[last].1.take());
        (before, comment)
    }

    /// Makes the comment set aside the pending one again at `end`, dropping
    /// whatever was written in between.
    fn restore(&mut self, (before, comment): (usize, Option<Vec<u8>>), end: u32) {
        let inside = self.events.partition_point(|&(at, _)| at <= end);
        self.events.drain(before..inside.max(before));
        if let Some(last) = before.checked_sub(1) {
            self.events[last].1 = comment;
        }
    }

    fn take(&mut self, at: u32) -> Option<Vec<u8>> {
        let before = self.events.partition_point(|&(end, _)| end <= at);
        self.events.get_mut(before.checked_sub(1)?)?.1.take()
    }
}
