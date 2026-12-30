//! Closely follows the nesting checks of Zend/zend_language_scanner.l of PHP 8.6.
//! Copyright © The PHP Group and Contributors, Zend Technologies Ltd.;
//! authors Andi Gutmans, Zeev Suraski, Nikita Popov and others.
//! SPDX-License-Identifier: BSD-3-Clause (see THIRD_PARTY_NOTICES.md).

//! PHP's scanner matches brackets itself, so a mismatch is reported before the
//! parser sees it.

use mago_syntax::token::TokenKind;

use super::{Found, Lexeme, found};
use crate::source::Source;

/// The open brackets and where they are.
#[derive(Default)]
pub(super) struct Nesting {
    open: Vec<(u8, u32)>,
}

impl Nesting {
    pub(super) fn token(&mut self, source: Source<'_>, token: &Lexeme) -> Option<Found> {
        use TokenKind as K;
        let closing = match token.kind {
            K::LeftParenthesis => return self.enter(b'(', token),
            K::LeftBracket => {
                // Brackets inside a string's simple interpolation do not count.
                return self.enter(b'[', token);
            }
            K::HashLeftBracket => return self.enter(b'[', token),
            K::LeftBrace | K::DollarLeftBrace => return self.enter(b'{', token),
            K::RightParenthesis => b')',
            K::RightBracket => b']',
            K::RightBrace => b'}',
            _ => return None,
        };
        let Some(&(opening, start)) = self.open.last() else {
            let message = format!("Unmatched '{}'", closing as char);
            return Some(found(source, token.start, message));
        };
        let matching = match opening {
            b'{' => b'}',
            b'[' => b']',
            _ => b')',
        };
        if closing != matching {
            return Some(mismatch(source, opening, start, token.start, Some(closing)));
        }
        self.open.pop();
        None
    }

    fn enter(&mut self, opening: u8, token: &Lexeme) -> Option<Found> {
        self.open.push((opening, token.start));
        None
    }

    /// Whether nothing is open but, perhaps, the braces of a namespace.
    pub(super) fn only_namespace(&self, lexemes: &[Lexeme]) -> bool {
        let &[(b'{', brace)] = self.open.as_slice() else {
            return self.open.is_empty();
        };
        let header = lexemes.partition_point(|t| t.start < brace);
        lexemes[..header]
            .iter()
            .rev()
            .take(2)
            .any(|t| t.kind == TokenKind::Namespace)
    }

    /// `end` is where the scanner stops reading.
    pub(super) fn at_end(&self, source: Source<'_>, end: u32) -> Option<Found> {
        let &(opening, start) = self.open.last()?;
        Some(mismatch(source, opening, start, end, None))
    }
}

fn mismatch(source: Source<'_>, opening: u8, start: u32, at: u32, closing: Option<u8>) -> Found {
    let mut message = format!("Unclosed '{}'", opening as char);
    if source.line(start) != source.line(at) {
        message += &format!(" on line {}", source.line(start));
    }
    if let Some(closing) = closing {
        message += &format!(" does not match '{}'", closing as char);
    }
    found(source, at, message)
}
