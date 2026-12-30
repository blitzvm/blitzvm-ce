//! Closely follows parts of php-src's run-tests.php (PHP 8.6).
//! Copyright © The PHP Group and Contributors. Modified BSD License
//! (BSD-3-Clause). Authors: Ilia Alshanetsky, Preston L. Bannister,
//! Marcus Boerger, Derick Rethans, Sander Roobol, Andrea Faulds (based on
//! work by Stig Bakken and Rasmus Lerdorf). See THIRD_PARTY_NOTICES.md.
//!
//! Comparing a test's output with what it expects. The EXPECTF placeholders
//! are the table in run-tests.php's expectf_to_regex().

use pcre2::bytes::RegexBuilder;

use crate::phpt_file::PhptFile;

/// Does `output` (already normalised) satisfy the test's expectation?
pub fn output_matches(test: &PhptFile, output: &[u8]) -> Result<bool, String> {
    if test.has("EXPECTF") {
        let pattern = expectf_to_regex(&normalise(test.bytes("EXPECTF")));
        regex_matches(&pattern, output)
    } else if test.has("EXPECTREGEX") {
        let pattern = ascii_pattern(&normalise(test.bytes("EXPECTREGEX")));
        regex_matches(&pattern, output)
    } else {
        Ok(output == normalise(test.bytes("EXPECT")))
    }
}

/// The expected text as written in the test, whichever section holds it.
pub fn expected_text(test: &PhptFile) -> Vec<u8> {
    let section = ["EXPECTF", "EXPECTREGEX", "EXPECT"].into_iter().find(|s| test.has(s));
    normalise(test.bytes(section.unwrap_or("EXPECT")))
}

/// Line ends become "\n" and PHP's trim() is applied, to output and expectation alike.
pub fn normalise(text: &[u8]) -> Vec<u8> {
    let mut unix = Vec::with_capacity(text.len());
    for (i, &byte) in text.iter().enumerate() {
        if byte != b'\r' || text.get(i + 1) != Some(&b'\n') {
            unix.push(byte);
        }
    }
    let is_blank = |b: &u8| b" \t\n\r\0\x0B".contains(b);
    let start = unix.iter().position(|b| !is_blank(b)).unwrap_or(unix.len());
    let end = unix.iter().rposition(|b| !is_blank(b)).map_or(start, |i| i + 1);
    unix[start..end].to_vec()
}

/// Whether the pattern is found anywhere in `text`.
pub fn contains_match(pattern: &[u8], text: &[u8]) -> Result<bool, String> {
    let pattern = String::from_utf8_lossy(pattern);
    let regex = RegexBuilder::new().build(&pattern).map_err(|e| e.to_string())?;
    regex.is_match(text).map_err(|e| format!("pattern match failed: {e}"))
}

/// The whole output must match; "." also matches a newline.
pub fn regex_matches(pattern: &str, output: &[u8]) -> Result<bool, String> {
    let regex = RegexBuilder::new()
        .dotall(true)
        .build(&format!("^{pattern}$"))
        .map_err(|e| format!("bad expected pattern: {e}"))?;
    regex.is_match(output).map_err(|e| format!("pattern match failed: {e}"))
}

/// Turns EXPECTF text into a regular expression. Text between a pair of %r is
/// already a regular expression; everything else is literal except the
/// placeholders.
pub fn expectf_to_regex(wanted: &[u8]) -> String {
    let mut quoted = String::new();
    let mut rest = wanted;
    loop {
        let opening = find(rest, b"%r");
        let closing = opening.and_then(|start| find(&rest[start + 2..], b"%r"));
        let (Some(start), Some(length)) = (opening, closing) else {
            quoted.push_str(&quote(rest));
            break;
        };
        quoted.push_str(&quote(&rest[..start]));
        quoted.push('(');
        quoted.push_str(&ascii_pattern(&rest[start + 2..start + 2 + length]));
        quoted.push(')');
        rest = &rest[start + 2 + length + 2..];
    }
    replace_placeholders(&quoted)
}

fn replace_placeholders(pattern: &str) -> String {
    let mut result = String::new();
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        let replacement = match (c, chars.peek()) {
            ('%', Some('e')) => "/",
            ('%', Some('s')) => r"[^\r\n]+",
            ('%', Some('S')) => r"[^\r\n]*",
            ('%', Some('a')) => ".+?",
            ('%', Some('A')) => ".*?",
            ('%', Some('w')) => r"\s*",
            ('%', Some('i')) => r"[+-]?\d+",
            ('%', Some('d')) => r"\d+",
            ('%', Some('x')) => "[0-9a-fA-F]+",
            ('%', Some('f')) => r"[+-]?(?:\d+|(?=\.\d))(?:\.\d+)?(?:[Ee][+-]?\d+)?",
            ('%', Some('c')) => ".",
            ('%', Some('0')) => r"\x00",
            _ => {
                result.push(c);
                continue;
            }
        };
        chars.next();
        result.push_str(replacement);
    }
    result
}

/// Makes every byte literal, like preg_quote().
fn quote(literal: &[u8]) -> String {
    let mut quoted = String::new();
    for &byte in literal {
        match byte {
            b'%' | b'_' => quoted.push(char::from(byte)),
            0 => quoted.push_str(r"\x00"),
            _ if byte.is_ascii_punctuation() => {
                quoted.push('\\');
                quoted.push(char::from(byte));
            }
            _ if byte.is_ascii() => quoted.push(char::from(byte)),
            _ => quoted.push_str(&format!("\\x{byte:02x}")),
        }
    }
    quoted
}

/// Writes a regular expression taken from a test so that it is pure ASCII:
/// PCRE reads "\xNN" as the single byte NN.
fn ascii_pattern(regex: &[u8]) -> String {
    let mut pattern = String::new();
    for &byte in regex {
        match byte {
            0 => pattern.push_str(r"\x00"),
            _ if byte.is_ascii() => pattern.push(char::from(byte)),
            _ => pattern.push_str(&format!("\\x{byte:02x}")),
        }
    }
    pattern
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expectf(wanted: &str, output: &str) -> bool {
        regex_matches(&expectf_to_regex(wanted.as_bytes()), output.as_bytes()).unwrap()
    }

    #[test]
    fn placeholders() {
        assert!(expectf("int(%d) %s on line %i", "int(12) a.php on line -3"));
        assert!(expectf("a%wb%Sc %f %x %c", "a \n bc -1.5e+3 fF z"));
        assert!(expectf("%a|%A", "one\ntwo|"));
        assert!(!expectf("%s", "two\nlines"));
    }

    #[test]
    fn literal_text_is_not_a_pattern() {
        assert!(expectf("array(1) { [0]=> . * }", "array(1) { [0]=> . * }"));
        assert!(!expectf("a.c", "abc"));
    }

    #[test]
    fn regex_between_r_marks() {
        assert!(expectf("x %r(foo|bar)+%r y", "x foobar y"));
        assert!(expectf("50%r", "50%r"));
    }

    #[test]
    fn bytes_that_are_not_utf8() {
        let pattern = expectf_to_regex(b"\xff%c\0");
        assert!(regex_matches(&pattern, b"\xff\xfe\0").unwrap());
    }

    #[test]
    fn normalise_trims_and_joins_line_ends() {
        assert_eq!(normalise(b" \r\na\r\nb\n\n"), b"a\nb");
    }
}
