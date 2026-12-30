//! What `TOKEN_PARSE` adds: the source has to parse, and a reserved word the
//! parser takes as a name is a plain `T_STRING`.

use super::lexer::Token;
use super::tokens::*;
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::Value;
use blitz_syntax::ErrorKind;

/// The scanner's notice for a cast written in one of the longer ways.
fn cast_deprecation(token: &Token) -> Option<String> {
    let short = match token.id {
        T_INT_CAST => "int",
        T_BOOL_CAST => "bool",
        T_DOUBLE_CAST => "float",
        T_STRING_CAST => "string",
        _ => return None,
    };
    let inner = token.text.get(1..token.text.len() - 1)?.trim_ascii().to_ascii_lowercase();
    let long = ["integer", "boolean", "double", "binary"].into_iter().find(|long| long.as_bytes() == inner)?;
    Some(format!("Non-canonical cast ({long}) is deprecated, use the ({short}) cast instead"))
}

pub fn parse(interp: &Interp, source: &[u8], tokens: &mut [Token]) -> Result<()> {
    for token in tokens.iter() {
        if let Some(message) = cast_deprecation(token) {
            // The scanner's notice comes while compiling a string with no
            // file name, at the token's line.
            let line = u32::try_from(token.line).unwrap_or(0);
            interp.diagnose_at(crate::errors::E_DEPRECATED, message.as_bytes(), Default::default(), line)?;
        }
    }
    if let Err(error) = blitz_syntax::parse_with(source, interp.short_open_tag())
        && error.kind == ErrorKind::Parse
    {
        let thrown = interp.throw_new("ParseError", &error.message);
        if let Unwind::Throw(object) = &thrown {
            interp.set_throwable_property(object, "line", Value::Int(i64::from(error.line)));
        }
        return Err(thrown);
    }
    names(tokens);
    Ok(())
}

/// Turns the reserved words that stand where the grammar asks for an
/// `identifier` into `T_STRING`.
fn names(tokens: &mut [Token]) {
    let significant: Vec<usize> = (0..tokens.len())
        .filter(|&at| !matches!(tokens[at].id, T_WHITESPACE | T_COMMENT | T_DOC_COMMENT))
        .collect();
    let mut in_constants = false;
    for (place, &at) in significant.iter().enumerate() {
        let before = |back: usize| place.checked_sub(back).map(|place| &tokens[significant[place]]);
        let previous = before(1).map_or(0, |token| token.id);
        let next = significant.get(place + 1).map(|&at| &tokens[at]);
        let next_text = next.map_or(&b""[..], |token| token.text);
        match tokens[at].id {
            T_CONST => in_constants = true,
            id if id == i64::from(b';') => in_constants = false,
            _ => {}
        }
        let text = tokens[at].text;
        if tokens[at].id == T_STRING || !text.first().is_some_and(|&b| b.is_ascii_alphabetic() || b == b'_') {
            continue;
        }
        if !text.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'_') {
            continue;
        }
        let is_name = previous == T_DOUBLE_COLON
            || previous == T_FUNCTION
            || (before(1).is_some_and(|token| token.text == b"&") && before(2).is_some_and(|t| t.id == T_FUNCTION))
            || (in_constants && next_text == b"=")
            || (previous == T_CASE && matches!(next_text, b";" | b"="))
            || (previous == T_AS && next_text == b";")
            || matches!(next.map_or(0, |token| token.id), T_AS | T_INSTEADOF)
                && before(1).is_some_and(|token| matches!(token.text, b"{" | b";"))
            || next_text == b":" && before(1).is_some_and(|token| matches!(token.text, b"(" | b","));
        if is_name {
            tokens[at].id = T_STRING;
        }
    }
}
