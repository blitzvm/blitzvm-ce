//! Closely follows zend_scan_escape_string in Zend/zend_language_scanner.l of PHP 8.6.
//! Copyright © The PHP Group and Contributors, Zend Technologies Ltd.;
//! authors Andi Gutmans, Zeev Suraski, Nikita Popov and others.
//! SPDX-License-Identifier: BSD-3-Clause (see THIRD_PARTY_NOTICES.md).

//! Backslash escapes in double-quoted strings, backticks and heredocs.

/// A string's value, with anything PHP warns about.
pub(crate) struct Unescaped {
    pub value: Vec<u8>,
    /// Offset in the raw text and message of each warning.
    pub warnings: Vec<(usize, String)>,
}

/// `quote` is the delimiter, or 0 in a heredoc, where neither `"` nor
/// `` ` `` can be escaped. The error is an offset in `raw` and a message.
pub(crate) fn unescape(raw: &[u8], quote: u8) -> Result<Unescaped, (usize, &'static str)> {
    let at = |i: usize| raw.get(i).copied().unwrap_or(0);
    let mut out = Vec::with_capacity(raw.len());
    let mut warnings = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] != b'\\' || i + 1 == raw.len() {
            out.push(raw[i]);
            i += 1;
            continue;
        }
        i += 1;
        let escape = raw[i];
        match escape {
            b'n' => out.push(b'\n'),
            b'r' => out.push(b'\r'),
            b't' => out.push(b'\t'),
            b'f' => out.push(0x0c),
            b'v' => out.push(0x0b),
            b'e' => out.push(0x1b),
            b'"' | b'`' if escape != quote => out.extend([b'\\', escape]),
            b'"' | b'`' | b'\\' | b'$' => out.push(escape),
            b'x' | b'X' if at(i + 1).is_ascii_hexdigit() => {
                let mut value = 0;
                for _ in 0..2 {
                    if let Some(digit) = (at(i + 1) as char).to_digit(16) {
                        value = value * 16 + digit;
                        i += 1;
                    }
                }
                out.push(value as u8);
            }
            // `\u` without a brace is left alone, for JSON's sake.
            b'u' if at(i + 1) == b'{' => {
                let digits = raw[i + 2..]
                    .iter()
                    .take_while(|b| b.is_ascii_hexdigit())
                    .count();
                if digits == 0 || at(i + 2 + digits) != b'}' {
                    return Err((i, "Invalid UTF-8 codepoint escape sequence"));
                }
                let hex = String::from_utf8_lossy(&raw[i + 2..i + 2 + digits]);
                let code = u32::from_str_radix(&hex, 16)
                    .ok()
                    .filter(|&c| c <= 0x10ffff);
                let Some(code) = code else {
                    return Err((
                        i,
                        "Invalid UTF-8 codepoint escape sequence: Codepoint too large",
                    ));
                };
                push_utf8(&mut out, code);
                i += 2 + digits;
            }
            b'0'..=b'7' => {
                let start = i;
                let mut value = u32::from(escape - b'0');
                while i - start < 2 && matches!(at(i + 1), b'0'..=b'7') {
                    i += 1;
                    value = value * 8 + u32::from(raw[i] - b'0');
                }
                if value > 0xff {
                    let octal = String::from_utf8_lossy(&raw[start..=i]);
                    let message =
                        format!("Octal escape sequence overflow \\{octal} is greater than \\377");
                    warnings.push((start, message));
                }
                out.push(value as u8);
            }
            _ => out.extend([b'\\', escape]),
        }
        i += 1;
    }
    Ok(Unescaped {
        value: out,
        warnings,
    })
}

/// UTF-8 encoding of any code point up to 0x10FFFF, surrogates included.
fn push_utf8(out: &mut Vec<u8>, code: u32) {
    let tail = |shift: u32| 0x80 | ((code >> shift) & 0x3f) as u8;
    match code {
        0..0x80 => out.push(code as u8),
        0x80..0x800 => out.extend([0xc0 | (code >> 6) as u8, tail(0)]),
        0x800..0x10000 => out.extend([0xe0 | (code >> 12) as u8, tail(6), tail(0)]),
        _ => out.extend([0xf0 | (code >> 18) as u8, tail(12), tail(6), tail(0)]),
    }
}
