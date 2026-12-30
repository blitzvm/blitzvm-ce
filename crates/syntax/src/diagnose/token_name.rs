//! What PHP calls a token in a syntax error.
//!
//! Follows `zend_yytnamerr` and the token descriptions of
//! Zend/zend_language_parser.y in PHP 8.6.
//! Copyright (c) The PHP Group and Zend Technologies Ltd.,
//! Modified BSD License (BSD-3-Clause).

use mago_syntax::token::TokenKind;

/// Words PHP's scanner reserves, lowercased. Messages show them as tokens.
const RESERVED: &[&str] = &[
    "abstract",
    "and",
    "array",
    "as",
    "break",
    "callable",
    "case",
    "catch",
    "class",
    "clone",
    "const",
    "continue",
    "declare",
    "default",
    "do",
    "echo",
    "else",
    "elseif",
    "empty",
    "enddeclare",
    "endfor",
    "endforeach",
    "endif",
    "endswitch",
    "endwhile",
    "eval",
    "exit",
    "extends",
    "final",
    "finally",
    "fn",
    "for",
    "foreach",
    "function",
    "global",
    "goto",
    "if",
    "implements",
    "include",
    "include_once",
    "instanceof",
    "insteadof",
    "interface",
    "isset",
    "list",
    "match",
    "namespace",
    "new",
    "or",
    "print",
    "private",
    "protected",
    "public",
    "readonly",
    "require",
    "require_once",
    "return",
    "static",
    "switch",
    "throw",
    "trait",
    "try",
    "unset",
    "use",
    "var",
    "while",
    "xor",
    "yield",
    "__halt_compiler",
];

const MAGIC: &[&str] = &[
    "__CLASS__",
    "__TRAIT__",
    "__FUNCTION__",
    "__PROPERTY__",
    "__METHOD__",
    "__LINE__",
    "__FILE__",
    "__DIR__",
    "__NAMESPACE__",
];

/// The description of a token from its kind and source text.
pub(super) fn describe(kind: TokenKind, text: &[u8]) -> Vec<u8> {
    if text.is_empty() {
        return b"end of file".to_vec();
    }
    match kind {
        TokenKind::StringPart => return with_content("string content", text),
        TokenKind::InlineText => return with_content("T_INLINE_HTML", text),
        TokenKind::DocumentStart(_) => return with_content("heredoc start", text),
        TokenKind::DocumentEnd => return with_content("heredoc end", text.trim_ascii()),
        TokenKind::CloseTag => return token(b";"),
        TokenKind::EchoTag => return token(b"echo"),
        _ => {}
    }
    let first = text[0];
    let second = text.get(1).copied().unwrap_or(0);
    match first {
        b'$' if text.len() > 1 => with_content("variable", text),
        b'0'..=b'9' => number(text),
        b'.' if second.is_ascii_digit() => number(text),
        b'\'' => with_content("single-quoted string", text),
        b'"' if text.len() == 1 => b"double-quote mark".to_vec(),
        b'"' => with_content("double-quoted string", text),
        b'b' | b'B' if second == b'\'' => with_content("single-quoted string", text),
        b'b' | b'B' if second == b'"' => with_content("double-quoted string", text),
        b'\\' if text.len() > 1 => with_content("fully qualified name", text),
        _ if first.is_ascii_alphabetic() || first == b'_' || first >= 0x80 => word(text),
        b'(' if text.len() > 1 => cast(text),
        _ if text == b"<>" => token(b"!="),
        _ => token(text),
    }
}

/// Whether PHP's scanner makes this word a token of its own.
pub(super) fn is_reserved(word: &[u8]) -> bool {
    let is = |spelling: &&str| word.eq_ignore_ascii_case(spelling.as_bytes());
    word.eq_ignore_ascii_case(b"die") || RESERVED.iter().any(is) || MAGIC.iter().any(is)
}

fn token(spelling: &[u8]) -> Vec<u8> {
    [b"token \"", spelling, b"\""].concat()
}

/// A name of the token followed by its text: cut at the first newline,
/// without its quotes, and at most 30 bytes.
fn with_content(name: &str, text: &[u8]) -> Vec<u8> {
    let mut content = text.split(|&b| b == b'\n').next().unwrap_or_default();
    if let [b'\'' | b'"', rest @ ..] = content {
        content = rest;
    }
    if let [rest @ .., b'\'' | b'"'] = content {
        content = rest;
    }
    let mut out = [name.as_bytes(), b" \""].concat();
    if content.len() > 33 {
        out.extend_from_slice(&content[..30]);
        out.extend_from_slice(b"...");
    } else {
        out.extend_from_slice(content);
    }
    out.push(b'"');
    out
}

fn number(text: &[u8]) -> Vec<u8> {
    let based = text.len() > 1 && matches!(text[1], b'x' | b'X' | b'b' | b'B');
    let float = !based && text.iter().any(|b| matches!(b, b'.' | b'e' | b'E'));
    with_content(
        if float {
            "floating-point number"
        } else {
            "integer"
        },
        text,
    )
}

fn word(text: &[u8]) -> Vec<u8> {
    if text.contains(&b'\\') {
        let relative = text.len() > 10 && text[..10].eq_ignore_ascii_case(b"namespace\\");
        let name = if relative {
            "namespace-relative name"
        } else {
            "namespaced name"
        };
        return with_content(name, text);
    }
    let is = |spelling: &str| text.eq_ignore_ascii_case(spelling.as_bytes());
    if let Some(&magic) = MAGIC.iter().find(|m| is(m)) {
        return token(magic.as_bytes());
    }
    if is("die") {
        return token(b"exit");
    }
    if let Some(&reserved) = RESERVED.iter().find(|r| is(r)) {
        return token(reserved.as_bytes());
    }
    if text.len() > 5 && text[..5].eq_ignore_ascii_case(b"yield") && text[5].is_ascii_whitespace() {
        return token(b"yield from");
    }
    with_content("identifier", text)
}

/// Casts are shown in their fixed spelling.
fn cast(text: &[u8]) -> Vec<u8> {
    let word = text[1..text.len() - 1].trim_ascii().to_ascii_lowercase();
    let canonical: &[u8] = match word.as_slice() {
        b"int" | b"integer" => b"(int)",
        b"float" | b"double" | b"real" => b"(float)",
        b"string" | b"binary" => b"(string)",
        b"bool" | b"boolean" => b"(bool)",
        b"array" => b"(array)",
        b"object" => b"(object)",
        b"unset" => b"(unset)",
        b"void" => b"(void)",
        _ => text,
    };
    token(canonical)
}
