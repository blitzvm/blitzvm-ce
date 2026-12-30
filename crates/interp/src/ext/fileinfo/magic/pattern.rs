//! The regular expressions of magic rules, which are written for PCRE, turned
//! into those of `regex-automata`, matching bytes.

use super::parse::IGNORE_LOWERCASE;
use super::parse::IGNORE_UPPERCASE;
use regex_automata::meta::Regex;
use regex_automata::util::syntax;

/// `None` for an expression that cannot be used; its rule never matches.
pub fn compile(pattern: &[u8], flags: u32) -> Option<Regex> {
    let mut text = String::new();
    let mut class = false;
    let mut at = 0;
    while at < pattern.len() {
        let byte = pattern[at];
        match byte {
            b'\\' => {
                text.push('\\');
                if let Some(&next) = pattern.get(at + 1) {
                    at += 1;
                    push(&mut text, next);
                }
            }
            // Inside brackets `[`, `&` and `~` stand for themselves.
            b'[' if class => {
                let named = pattern.get(at + 1) == Some(&b':');
                match pattern[at..].windows(2).position(|w| w == b":]") {
                    Some(end) if named => {
                        text.push_str(std::str::from_utf8(&pattern[at..at + end + 2]).ok()?);
                        at += end + 1;
                    }
                    _ => text.push_str("\\["),
                }
            }
            b'[' => {
                class = true;
                text.push('[');
                if pattern.get(at + 1) == Some(&b'^') {
                    text.push('^');
                    at += 1;
                }
                // A `]` that comes first does too.
                if pattern.get(at + 1) == Some(&b']') {
                    text.push_str("\\]");
                    at += 1;
                }
            }
            b']' => {
                class = false;
                text.push(']');
            }
            b'&' | b'~' if class => {
                text.push('\\');
                text.push(char::from(byte));
            }
            _ => push(&mut text, byte),
        }
        at += 1;
    }
    let ignore = flags & (IGNORE_LOWERCASE | IGNORE_UPPERCASE) != 0;
    let config = syntax::Config::new().unicode(false).utf8(false).multi_line(true).case_insensitive(ignore);
    Regex::builder().syntax(config).configure(Regex::config().utf8_empty(false)).build(&text).ok()
}

/// A byte of a pattern: what does not print by its number.
fn push(text: &mut String, byte: u8) {
    if (0x20..0x7f).contains(&byte) {
        text.push(char::from(byte));
    } else {
        text.push_str(&format!("\\x{byte:02x}"));
    }
}
