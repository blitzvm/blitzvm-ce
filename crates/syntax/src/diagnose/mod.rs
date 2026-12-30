//! PHP's verdict on a file: which error it reports first, and in what words.

mod context;
mod expected;
mod grammar;
mod scan;
mod special;
mod token_name;

use mago_span::HasSpan;
use mago_syntax::cst::{LiteralStringKind, Program};
use mago_syntax::error::{ParseError as MagoError, SyntaxError};
use mago_syntax::token::TokenKind;

pub(crate) use scan::{Lexeme, scan};

use crate::error::{ErrorKind, ParseError};
use crate::source::Source;

/// An error and the offset at which PHP would notice it.
pub(crate) struct Found {
    pub at: u32,
    pub error: ParseError,
}

/// Three sources of errors compete: PHP's scanner rules, what mago refuses,
/// and what PHP's grammar refuses that mago does not. The earliest in the file
/// wins; on a tie the one listed first.
pub(crate) fn first_error(
    source: Source<'_>,
    lexemes: &[Lexeme],
    scanned: Option<Found>,
    program: &Program<'_>,
) -> Option<ParseError> {
    let grammar = grammar::check(source, lexemes, program);
    // PHP's scanner rules are checked above. mago's lexer can report the same
    // place with an error of its own, which would hide PHP's message.
    let lexer_error = |error: &&MagoError| {
        matches!(error, MagoError::SyntaxError(SyntaxError::UnexpectedToken(..)))
    };
    let parser = program
        .errors
        .iter()
        .filter(|error| scanned.is_none() || !lexer_error(error))
        .min_by_key(|error| error.span().start.offset)
        .map(|error| mago_error(source, lexemes, error));
    [scanned, grammar, parser]
        .into_iter()
        .flatten()
        .min_by_key(|found| found.at)
        .map(|found| found.error)
}

/// "syntax error, unexpected ..." for the token at `index`; past the last
/// token that is the end of the file.
fn unexpected(
    source: Source<'_>,
    lexemes: &[Lexeme],
    index: usize,
    expected: Option<&str>,
) -> Found {
    let (at, line, name) = match lexemes.get(index) {
        Some(token) => {
            let text = &source.bytes[token.start as usize..token.end as usize];
            let next = lexemes.get(index + 1).map(|t| t.kind);
            // `enum` is a keyword only in front of the enum's name.
            let name = if text.eq_ignore_ascii_case(b"enum") && next == Some(TokenKind::Identifier)
            {
                b"token \"enum\"".to_vec()
            } else {
                token_name::describe(token.kind, text)
            };
            // PHP has read to the end of the token when it gives up.
            (token.start, source.line(token.end), name)
        }
        None => {
            let end = source.bytes.len() as u32;
            (end, source.line(end), b"end of file".to_vec())
        }
    };
    let mut message = [&b"syntax error, unexpected "[..], &name].concat();
    if let Some(expected) = expected {
        message.extend_from_slice(b", expecting ");
        message.extend_from_slice(expected.as_bytes());
    }
    let error = ParseError {
        kind: ErrorKind::Parse,
        message,
        line,
    };
    Found { at, error }
}

/// An error at a token that could also have ended the statement.
fn statement_end_error(source: Source<'_>, lexemes: &[Lexeme], index: usize) -> Found {
    let context = context::Context::new(lexemes, index);
    let expected = expected::statement_end(&context);
    unexpected(source, lexemes, index, expected.as_deref())
}

fn mago_error(source: Source<'_>, lexemes: &[Lexeme], error: &MagoError) -> Found {
    let end = source.bytes.len() as u32;
    let (at, wanted) = match error {
        MagoError::UnexpectedToken(expected, _, span) => (span.start.offset, expected.kinds()),
        MagoError::UnexpectedEndOfFile(expected, _, _) => (end, expected.kinds()),
        MagoError::UnclosedLiteralString(kind, span) => {
            return unclosed_string(source, *kind, span.start.offset);
        }
        MagoError::SyntaxError(SyntaxError::UnrecognizedToken(_, byte, position)) => {
            let message = format!("syntax error, unexpected character 0x{byte:02X}");
            return scan::found(source, position.offset, message);
        }
        MagoError::SyntaxError(SyntaxError::UnexpectedToken(_, _, position)) => {
            return scan::found(
                source,
                position.offset,
                "syntax error, unexpected character",
            );
        }
        MagoError::SyntaxError(_) => (end, &[][..]),
        // PHP's parser stack is bounded too, far deeper than mago's.
        MagoError::RecursionLimitExceeded(span) => {
            return scan::found(source, span.start.offset, "memory exhausted");
        }
    };
    let index = lexemes.partition_point(|t| t.start < at);
    special::special_case(source, lexemes, index, wanted).unwrap_or_else(|| {
        let context = context::Context::new(lexemes, index);
        let expected = expected::expected(&context, wanted);
        let mut found = unexpected(source, lexemes, index, expected.as_deref());
        let started = matches!(context.previous_kind(), Some(TokenKind::DocumentStart(_)));
        if at == end && context.inside_heredoc() && !started {
            found.error.message = b"syntax error, unexpected end of file, \
                expecting variable or heredoc end or \"${\" or \"{$\""
                .to_vec();
        }
        found
    })
}

/// A string that is never closed runs to the end of the file.
fn unclosed_string(source: Source<'_>, kind: LiteralStringKind, start: u32) -> Found {
    let end = source.bytes.len() as u32;
    let message = match kind {
        LiteralStringKind::DoubleQuoted => {
            b"syntax error, unexpected end of file, expecting variable or \"${\" or \"{$\"".to_vec()
        }
        LiteralStringKind::SingleQuoted => {
            let text = &source.bytes[start as usize..];
            let name =
                token_name::describe(TokenKind::StringPart, text.get(1..).unwrap_or_default());
            [b"syntax error, unexpected ".to_vec(), name].concat()
        }
    };
    let mut found = scan::found(source, end, message);
    if kind == LiteralStringKind::SingleQuoted {
        found.error.line = source.line(start);
    }
    found
}
