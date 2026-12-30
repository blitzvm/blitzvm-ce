// From libmagic's funcs.c:
//
// Copyright (c) Christos Zoulas 2003.
// All Rights Reserved.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice immediately at the beginning of the file, without modification,
//    this list of conditions, and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
// ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
// ARE DISCLAIMED. IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE FOR
// ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
// DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
// OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
// HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
// LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
// OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
// SUCH DAMAGE.

// From libmagic's ascmagic.c:
//
// Copyright (c) Ian F. Darwin 1986-1995.
// Software written by Ian F. Darwin and others;
// maintained 1995-present by Christos Zoulas and others.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice immediately at the beginning of the file, without modification,
//    this list of conditions, and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
// ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
// ARE DISCLAIMED. IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE FOR
// ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
// DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
// OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
// HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
// LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
// OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
// SUCH DAMAGE.

//! What contents are by a database: the tests libmagic makes without one, its
//! rules for binary contents, then for text.
//!
//! Ported from `file_buffer` of libmagic's `funcs.c` and from `ascmagic.c`
//! (BSD-2-Clause, Copyright (c) Ian F. Darwin 1986-1995, maintained by
//! Christos Zoulas and others; see THIRD_PARTY_NOTICES.md).

use super::parse::Database;
use super::print;
use super::soft::{APPLE, CONTINUE, EXTENSIONS, Failure, MIME_ENCODING, MIME_TYPE, Matcher};
use crate::ext::fileinfo::detect;
use crate::ext::fileinfo::text::{self, Encoding};

const SEPARATOR: &[u8] = b"\n- ";
/// As much is looked at to tell the encoding.
const ENCODING_LIMIT: usize = 64 * 1024;

/// `json`: the whole is a JSON object or array.
pub fn identify(database: &Database, data: &[u8], flags: i64, json: bool) -> Result<Vec<u8>, Failure> {
    let start = &data[..data.len().min(ENCODING_LIMIT)];
    let encoding = match data.len() {
        0 | 1 => Encoding::Binary,
        _ => text::encoding(start),
    };
    let looks_text = text::is_readable(start, encoding);
    let mut matcher = Matcher::new(database, flags);
    let mut said = false;
    if data.len() > 1 {
        if let Some((mime, description)) = detect::builtin(data, encoding, json, flags & (APPLE | EXTENSIONS) == 0) {
            if flags & MIME_TYPE != 0 {
                matcher.out.extend(mime.bytes());
            } else if flags & (MIME_ENCODING | APPLE | EXTENSIONS) == 0 {
                matcher.out.extend(description.bytes());
            }
            said = finished(&mut matcher, flags);
        }
        if !said && matcher.run(data, true, looks_text)? {
            said = finished(&mut matcher, flags);
        }
        if !said {
            said = as_text(&mut matcher, data, flags)?;
        }
    }
    let mut out = matcher.out;
    if !said {
        let default: &[u8] = if flags & MIME_TYPE != 0 {
            if data.is_empty() { b"application/x-empty" } else { b"application/octet-stream" }
        } else if flags & MIME_ENCODING != 0 {
            b""
        } else if flags & APPLE != 0 {
            b"UNKNUNKN"
        } else if flags & EXTENSIONS != 0 {
            b"???"
        } else {
            match data.len() {
                0 => b"empty",
                1 => b"very short file (no magic)",
                _ => b"data",
            }
        };
        out.extend_from_slice(default);
    }
    if out.ends_with(SEPARATOR) {
        out.truncate(out.len() - SEPARATOR.len());
    }
    if flags & MIME_ENCODING != 0 {
        if flags & MIME_TYPE != 0 {
            out.extend_from_slice(b"; charset=");
        }
        out.extend(encoding.mime().bytes());
    }
    Ok(print::answer(&out, flags))
}

/// After something was said: whether that is all (`checkdone`).
fn finished(matcher: &mut Matcher, flags: i64) -> bool {
    if flags & CONTINUE == 0 {
        return true;
    }
    matcher.out.extend_from_slice(SEPARATOR);
    false
}

/// `file_ascmagic`: the rules for text, and what kind of text it is.
fn as_text(matcher: &mut Matcher, data: &[u8], flags: i64) -> Result<bool, Failure> {
    let end = data.iter().rposition(|&b| b != 0).map_or(0, |at| at + 1);
    let data = &data[..data.len().min(ENCODING_LIMIT)];
    let encoding = text::encoding(data);
    // In the wider encodings the NULs are parts of characters.
    let data = if encoding.is_wide() { data } else { &data[..data.len().min(end)] };
    if data.len() <= 1 || !text::is_readable(data, encoding) {
        return Ok(false);
    }
    let soft = matcher.run(&text::utf8(data, encoding), false, true)?;
    if flags & (APPLE | EXTENSIONS) != 0 {
        return Ok(soft);
    }
    let printed = !matcher.out.is_empty();
    if flags & MIME_TYPE != 0 {
        if printed {
            if flags & CONTINUE == 0 {
                return Ok(true);
            }
            if soft {
                matcher.out.extend_from_slice(SEPARATOR);
            }
        }
        matcher.out.extend_from_slice(b"text/plain");
    } else if flags & MIME_ENCODING == 0 {
        let mut executable = false;
        if printed {
            if matcher.out.ends_with(b" text") {
                matcher.out.truncate(matcher.out.len() - 5);
            } else if matcher.out.ends_with(b" text executable") {
                matcher.out.truncate(matcher.out.len() - 16);
                executable = true;
            }
            matcher.out.extend_from_slice(b", ");
        }
        matcher.out.extend(text::describe(data, encoding, executable).bytes());
    }
    Ok(true)
}
