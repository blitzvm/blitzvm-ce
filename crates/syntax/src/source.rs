//! The source bytes and the lines of their offsets.

use crate::ast::Span;

#[derive(Clone, Copy)]
pub(crate) struct Source<'s> {
    pub bytes: &'s [u8],
    /// Offsets of the bytes that end a line, in order.
    newlines: &'s [u32],
}

/// PHP ends a line at `\n`, and at a `\r` not followed by `\n`.
pub(crate) fn newline_offsets(bytes: &[u8]) -> Vec<u32> {
    let ends_line =
        |at: usize| bytes[at] == b'\n' || (bytes[at] == b'\r' && bytes.get(at + 1) != Some(&b'\n'));
    (0..bytes.len())
        .filter(|&at| ends_line(at))
        .map(|at| at as u32)
        .collect()
}

impl<'s> Source<'s> {
    pub(crate) fn new(bytes: &'s [u8], newlines: &'s [u32]) -> Self {
        Source { bytes, newlines }
    }

    /// The line of the byte at `offset`, counted from 1.
    pub(crate) fn line(&self, offset: u32) -> u32 {
        1 + self.newlines.partition_point(|&end| end < offset) as u32
    }

    pub(crate) fn span(&self, start: u32, end: u32) -> Span {
        Span {
            line: self.line(start),
            end_line: self.line(end.saturating_sub(1).max(start)),
            start,
            end,
        }
    }

    /// The offset of the next byte at or after `at` that is not whitespace or
    /// part of a comment.
    pub(crate) fn next_code(&self, at: u32) -> u32 {
        let bytes = self.bytes;
        let mut at = at as usize;
        while at < bytes.len() {
            let rest = &bytes[at..];
            if rest[0].is_ascii_whitespace() {
                at += 1;
            } else if rest.starts_with(b"/*") {
                let end = rest[2..].windows(2).position(|pair| pair == b"*/");
                at = end.map_or(bytes.len(), |end| at + end + 4);
            } else if rest.starts_with(b"//") || (rest[0] == b'#' && rest.get(1) != Some(&b'[')) {
                let end = rest.iter().position(|&b| b == b'\n' || b == b'\r');
                at = end.map_or(bytes.len(), |end| at + end);
            } else {
                break;
            }
        }
        at as u32
    }
}
