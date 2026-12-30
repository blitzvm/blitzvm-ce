//! Closely follows the error cases of Zend/zend_language_scanner.l of PHP 8.6.
//! Copyright © The PHP Group and Contributors, Zend Technologies Ltd.;
//! authors Andi Gutmans, Zeev Suraski, Nikita Popov and others.
//! SPDX-License-Identifier: BSD-3-Clause (see THIRD_PARTY_NOTICES.md).

//! One pass over mago's tokens for what PHP's scanner reports and mago does
//! not, and to keep the doc comments and the tokens for error messages.

mod nesting;
mod strings;

use mago_database::file::FileId;
use mago_syntax::lexer::Lexer;
use mago_syntax::settings::LexerSettings;
use mago_syntax::token::TokenKind;
use mago_syntax_core::input::Input;

use super::Found;
use crate::ast::Warning;
use crate::error::{ErrorKind, ParseError};
use crate::source::Source;

/// A token other than whitespace and comments.
#[derive(Clone, Copy)]
pub(crate) struct Lexeme {
    pub kind: TokenKind,
    pub start: u32,
    pub end: u32,
}

pub(crate) struct Scan {
    pub error: Option<Found>,
    pub warnings: Vec<Warning>,
    pub doc_events: Vec<(u32, Option<Vec<u8>>)>,
    pub lexemes: Vec<Lexeme>,
    /// Where `__halt_compiler();` ends the code.
    pub halt: Option<u32>,
}

/// An error at `at`, reported on the line of that offset.
pub(super) fn found(source: Source<'_>, at: u32, message: impl Into<Vec<u8>>) -> Found {
    let error = ParseError {
        kind: ErrorKind::Parse,
        message: message.into(),
        line: source.line(at),
    };
    Found { at, error }
}

pub(crate) fn scan(source: Source<'_>, settings: LexerSettings) -> Scan {
    let mut scan = Scan {
        error: None,
        warnings: Vec::new(),
        halt: None,
        doc_events: Vec::new(),
        lexemes: Vec::new(),
    };
    let mut lexer = Lexer::new(
        Input::new(FileId::zero(), source.bytes),
        settings,
    );
    let mut nesting = nesting::Nesting::default();
    let mut strings = strings::Strings::default();
    loop {
        let token = match lexer.advance() {
            None => {
                scan.error = nesting.at_end(source, source.bytes.len() as u32);
                break;
            }
            Some(Err(error)) => {
                scan.error = lexical_error(source, &error)
                    .or_else(|| strings.unclosed_indentation(source, &scan.lexemes));
                break;
            }
            Some(Ok(token)) => token,
        };
        let start = token.start.offset;
        let end = start + token.value.len() as u32;
        match token.kind {
            TokenKind::Whitespace
            | TokenKind::SingleLineComment
            | TokenKind::HashComment
            | TokenKind::MultiLineComment => {
                if token.value.starts_with(b"/*")
                    && !(token.value.len() >= 4 && token.value.ends_with(b"*/"))
                {
                    scan.error = Some(unterminated_comment(source, start));
                    break;
                }
                continue;
            }
            // An unclosed comment the lexer took for two operators.
            TokenKind::Slash if source.bytes[start as usize..].starts_with(b"/*") => {
                scan.error = Some(unterminated_comment(source, start));
                break;
            }
            TokenKind::DocBlockComment => {
                if !token.value.ends_with(b"*/") {
                    scan.error = Some(unterminated_comment(source, start));
                    break;
                }
                if token.value.get(3).is_some_and(u8::is_ascii_whitespace) {
                    scan.doc_events.push((end, Some(token.value.to_vec())));
                }
                continue;
            }
            TokenKind::RightBrace => scan.doc_events.push((end, None)),
            _ => {}
        }
        let lexeme = Lexeme {
            kind: token.kind,
            start,
            end,
        };
        let problem = nesting
            .token(source, &lexeme)
            .or_else(|| strings.token(source, &lexeme, &mut scan.warnings))
            .or_else(|| literal_problem(source, &lexeme, token.value, &mut scan.warnings))
            .or_else(|| delete_in_name(source, &lexeme, token.value));
        scan.lexemes.push(lexeme);
        if problem.is_some() {
            scan.error = problem;
            break;
        }
        // What follows `__halt_compiler();` is data.
        if ends_program(&scan.lexemes) {
            scan.halt = Some(end);
            scan.error = if nesting.only_namespace(&scan.lexemes) {
                nesting.at_end(source, end)
            } else {
                Some(halt_inside_something(
                    source,
                    scan.lexemes[scan.lexemes.len() - 4].start,
                ))
            };
            break;
        }
    }
    scan
}

/// PHP's LABEL has the bytes from 0x80 up but not DEL, which mago takes as
/// part of a name.
fn delete_in_name(source: Source<'_>, lexeme: &Lexeme, value: &[u8]) -> Option<Found> {
    if !matches!(
        lexeme.kind,
        TokenKind::Identifier
            | TokenKind::QualifiedIdentifier
            | TokenKind::FullyQualifiedIdentifier
            | TokenKind::Variable
    ) {
        return None;
    }
    let at = value.iter().position(|&byte| byte == 0x7f)?;
    Some(found(source, lexeme.start + at as u32, "syntax error, unexpected character 0x7F"))
}

fn ends_program(lexemes: &[Lexeme]) -> bool {
    matches!(lexemes, [.., halt, open, close, end]
        if halt.kind == TokenKind::HaltCompiler
            && open.kind == TokenKind::LeftParenthesis
            && close.kind == TokenKind::RightParenthesis
            && matches!(end.kind, TokenKind::Semicolon | TokenKind::CloseTag))
}

fn halt_inside_something(source: Source<'_>, at: u32) -> Found {
    let mut halt = found(
        source,
        at,
        "__HALT_COMPILER() can only be used from the outermost scope",
    );
    halt.error.kind = ErrorKind::Compile;
    halt
}

fn unterminated_comment(source: Source<'_>, start: u32) -> Found {
    let message = format!("Unterminated comment starting line {}", source.line(start));
    found(source, start, message)
}

fn lexical_error(source: Source<'_>, error: &mago_syntax::error::SyntaxError) -> Option<Found> {
    use mago_span::HasSpan;
    let at = error.span().start.offset.min(source.bytes.len() as u32);
    let before = &source.bytes[..at as usize];
    let word_start = before
        .iter()
        .rposition(|b| !b.is_ascii_alphanumeric() && *b != b'_')
        .map_or(0, |i| i + 1);
    let comment = before.windows(2).rposition(|pair| pair == b"/*");
    if source.bytes[at as usize..].starts_with(b"/*") {
        return Some(unterminated_comment(source, at));
    }
    if let Some(comment) = comment.filter(|&c| !before[c..].windows(2).any(|p| p == b"*/"))
        && at as usize == source.bytes.len()
    {
        return Some(unterminated_comment(source, comment as u32));
    }
    // A digit 8 or 9 in a number with a leading zero.
    if before[word_start..].first() == Some(&b'0')
        && matches!(source.bytes.get(at as usize), Some(b'8' | b'9'))
    {
        return Some(found(source, at, "Invalid numeric literal"));
    }
    None
}

/// Numbers and casts that mago reads and PHP does not.
fn literal_problem(
    source: Source<'_>,
    token: &Lexeme,
    text: &[u8],
    warnings: &mut Vec<Warning>,
) -> Option<Found> {
    match token.kind {
        TokenKind::LiteralInteger => {
            let octal =
                text.len() > 1 && text[0] == b'0' && (text[1].is_ascii_digit() || text[1] == b'_');
            if octal && text.iter().any(|&b| b == b'8' || b == b'9') {
                return Some(found(source, token.start, "Invalid numeric literal"));
            }
            None
        }
        // To PHP `100._0` is the number `100.` followed by the name `_0`.
        TokenKind::LiteralFloat => {
            let dot = text.windows(2).position(|pair| pair == b"._")?;
            let name = String::from_utf8_lossy(&text[dot + 1..]);
            let message = format!("syntax error, unexpected identifier \"{name}\"");
            Some(found(source, token.start + dot as u32 + 1, message))
        }
        TokenKind::RealCast => Some(found(
            source,
            token.start,
            "The (real) cast has been removed, use (float) instead",
        )),
        TokenKind::IntegerCast => deprecated_cast(source, token, "integer", "int", warnings),
        TokenKind::DoubleCast => deprecated_cast(source, token, "double", "float", warnings),
        TokenKind::BooleanCast => deprecated_cast(source, token, "boolean", "bool", warnings),
        TokenKind::BinaryCast => deprecated_cast(source, token, "binary", "string", warnings),
        _ => None,
    }
}

fn deprecated_cast(
    source: Source<'_>,
    token: &Lexeme,
    old: &str,
    new: &str,
    warnings: &mut Vec<Warning>,
) -> Option<Found> {
    warnings.push(Warning {
        message: format!("Non-canonical cast ({old}) is deprecated, use the ({new}) cast instead")
            .into_bytes(),
        line: source.line(token.start),
    });
    None
}
