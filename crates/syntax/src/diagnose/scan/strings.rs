//! Closely follows the string rules of Zend/zend_language_scanner.l of PHP 8.6.
//! Copyright © The PHP Group and Contributors, Zend Technologies Ltd.;
//! authors Andi Gutmans, Zeev Suraski, Nikita Popov and others.
//! SPDX-License-Identifier: BSD-3-Clause (see THIRD_PARTY_NOTICES.md).

//! Inside strings: bad escapes, the indentation of heredocs, and what may
//! stand between the brackets of `"$a[...]"`.

use mago_syntax::token::{DocumentKind, TokenKind};

use super::{Found, Lexeme, found};
use crate::ast::Warning;
use crate::escapes::unescape;
use crate::source::Source;

/// A string the scan is in the middle of.
struct Open {
    quote: Quote,
    /// Braces open inside an interpolated expression.
    braces: u32,
    /// Where a heredoc's text starts.
    body: u32,
    /// Offsets of the lines that start inside an expression.
    code_lines: Vec<(u32, u32)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Quote {
    Double,
    Backtick,
    Heredoc,
    Nowdoc,
}

/// Where the scan is in `$name[offset]`.
#[derive(Clone, Copy, PartialEq, Default)]
enum Offset {
    #[default]
    None,
    AfterVariable,
    AfterBracket,
}

/// The strings the scan is in, the innermost last.
#[derive(Default)]
pub(super) struct Strings {
    open: Vec<Open>,
    offset: Offset,
}

impl Strings {
    pub(super) fn token(
        &mut self,
        source: Source<'_>,
        token: &Lexeme,
        warnings: &mut Vec<Warning>,
    ) -> Option<Found> {
        use TokenKind as K;
        let text = &source.bytes[token.start as usize..token.end as usize];
        let offset = std::mem::take(&mut self.offset);
        let in_text = self.open.last().is_some_and(|s| s.braces == 0);
        if in_text {
            match (offset, token.kind) {
                (_, K::Variable) if offset != Offset::AfterBracket => {
                    self.offset = Offset::AfterVariable
                }
                (Offset::AfterVariable, K::LeftBracket) => self.offset = Offset::AfterBracket,
                (
                    Offset::AfterBracket,
                    K::LiteralString | K::PartialLiteralString | K::StringPart,
                ) => {
                    let message = "syntax error, unexpected string content \"\", \
                        expecting \"-\" or identifier or variable or number";
                    return Some(found(source, token.start, message));
                }
                _ => {}
            }
        }
        match token.kind {
            K::DoubleQuote => self.quote(Quote::Double, token),
            K::Backtick => self.quote(Quote::Backtick, token),
            K::DocumentStart(kind) => {
                let quote = match kind {
                    DocumentKind::Heredoc => Quote::Heredoc,
                    DocumentKind::Nowdoc => Quote::Nowdoc,
                };
                self.enter(quote, token.end);
                None
            }
            K::DocumentEnd => {
                let string = self.open.pop()?;
                check_indentation(source, &string, token)
            }
            K::LeftBrace | K::DollarLeftBrace => {
                if let Some(string) = self.open.last_mut() {
                    string.braces += 1;
                }
                None
            }
            K::RightBrace => {
                if let Some(string) = self.open.last_mut() {
                    string.braces = string.braces.saturating_sub(1);
                }
                None
            }
            K::LiteralString if text.starts_with(b"\"") || text.starts_with(b"b\"") => {
                check_escapes(source, token.start, text, b'"', warnings)
            }
            K::StringPart => {
                let quote = match self.open.last()?.quote {
                    Quote::Double => b'"',
                    Quote::Backtick => b'`',
                    Quote::Heredoc => 0,
                    Quote::Nowdoc => return None,
                };
                check_escapes(source, token.start, text, quote, warnings)
            }
            _ => {
                if let Some(string) = self.open.last_mut().filter(|s| s.braces > 0) {
                    string.code_lines.push((token.start, token.end));
                }
                None
            }
        }
    }

    /// What is wrong with the indentation of a heredoc or nowdoc in which
    /// mago's lexer gives up before it has reached the closing label.
    pub(super) fn unclosed_indentation(
        &self,
        source: Source<'_>,
        lexemes: &[Lexeme],
    ) -> Option<Found> {
        let string = self
            .open
            .iter()
            .rfind(|open| matches!(open.quote, Quote::Heredoc | Quote::Nowdoc))?;
        let opening = lexemes.iter().rfind(|lexeme| lexeme.end == string.body)?;
        let in_name = |b: &u8| b.is_ascii_alphanumeric() || *b == b'_' || !b.is_ascii();
        let text = &source.bytes[opening.start as usize..opening.end as usize];
        let arrows = text.iter().rposition(|&b| b == b'<')?;
        let after = text[arrows + 1..].iter().copied().skip_while(|b| !in_name(b));
        let label: Vec<u8> = after.take_while(in_name).collect();
        // The first line that starts with the label closes the string.
        let body = &source.bytes[string.body as usize..];
        let mut next = string.body;
        let lines = body.split_inclusive(|&b| matches!(b, b'\n' | b'\r')).map(|line| {
            let start = next;
            next += line.len() as u32;
            (start, line)
        });
        let (at, _) = lines.skip(1).find(|(_, line)| {
            let blank = line.iter().take_while(|b| matches!(b, b' ' | b'\t')).count();
            let rest = line[blank..].strip_prefix(&label[..]);
            rest.is_some_and(|rest| !rest.first().is_some_and(in_name))
        })?;
        let end = Lexeme {
            kind: TokenKind::DocumentEnd,
            start: at,
            end: at,
        };
        check_indentation(source, string, &end)
    }

    fn quote(&mut self, quote: Quote, token: &Lexeme) -> Option<Found> {
        match self.open.last() {
            Some(open) if open.quote == quote && open.braces == 0 => {
                self.open.pop();
            }
            _ => self.enter(quote, token.end),
        }
        None
    }

    fn enter(&mut self, quote: Quote, body: u32) {
        self.open.push(Open {
            quote,
            braces: 0,
            body,
            code_lines: Vec::new(),
        });
    }
}

fn check_escapes(
    source: Source<'_>,
    start: u32,
    text: &[u8],
    quote: u8,
    warnings: &mut Vec<Warning>,
) -> Option<Found> {
    match unescape(text, quote) {
        Ok(unescaped) => {
            warnings.extend(unescaped.warnings.into_iter().map(|(at, message)| Warning {
                message: message.into_bytes(),
                line: source.line(start + at as u32),
            }));
            None
        }
        Err((at, message)) => Some(found(source, start + at as u32, message)),
    }
}

/// Every line of a heredoc's text must be indented at least like the closing
/// label, with the same kind of blanks.
fn check_indentation(source: Source<'_>, string: &Open, end: &Lexeme) -> Option<Found> {
    const MIXED: &str = "Invalid indentation - tabs and spaces cannot be mixed";
    let bytes = source.bytes;
    let is_blank = |b: &u8| matches!(b, b' ' | b'\t');
    let line_start = |before: usize| {
        bytes[..before]
            .iter()
            .rposition(|&b| matches!(b, b'\n' | b'\r'))
            .map_or(0, |at| at + 1)
    };
    // The closing token may or may not include its indentation.
    let label = bytes[end.start as usize..]
        .iter()
        .position(|b| !b.is_ascii_whitespace())?;
    let closing = line_start(end.start as usize + label);
    let width = bytes[closing..].iter().take_while(|b| is_blank(b)).count();
    let indentation = &bytes[closing..closing + width];
    let spaces = indentation.contains(&b' ');
    if spaces && indentation.contains(&b'\t') {
        return Some(found(source, string.body, MIXED));
    }
    let mut at = string.body as usize;
    // The body starts on the line after the opening label.
    if at > 0 && !matches!(bytes[at - 1], b'\n' | b'\r') {
        at += bytes[at..].iter().position(|&b| b == b'\n' || b == b'\r')? + 1;
    }
    while at < closing {
        let in_code = string
            .code_lines
            .iter()
            .any(|&(start, end)| (start as usize) < at && at <= end as usize);
        let line = &bytes[at..closing];
        if !in_code {
            for i in 0..width {
                match line.get(i) {
                    // Lines holding only blanks need not be fully indented.
                    Some(b'\n' | b'\r') => break,
                    Some(b' ') if spaces => {}
                    Some(b'\t') if !spaces => {}
                    Some(b' ' | b'\t') => return Some(found(source, at as u32, MIXED)),
                    _ => {
                        let message = format!(
                            "Invalid body indentation level (expecting an indentation level of at least {width})"
                        );
                        return Some(found(source, at as u32, message));
                    }
                }
            }
        }
        match line.iter().position(|&b| b == b'\n') {
            Some(newline) => at += newline + 1,
            None => break,
        }
    }
    None
}
