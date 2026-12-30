//! The tokenizer extension: `token_get_all`, `token_name`, `PhpToken` and
//! `php_strip_whitespace`.

mod lexer;
mod parsing;
pub(crate) mod tokens;

use crate::ext::standard::file::read_file;
use crate::ext::standard::output::check_not_in_handler;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

/// The flag that has the source parsed as well as cut up.
const TOKEN_PARSE: i64 = 1;

pub const PRELUDE: &str = include_str!("tokenizer.php");

pub fn register(table: &mut Table) {
    table.add("token_get_all", token_get_all);
    // What `PhpToken::tokenize` calls, which is no call of the script's.
    table.alias("__token_get_all", "token_get_all");
    table.add("token_name", token_name);
    table.add("php_strip_whitespace", php_strip_whitespace);
}

/// Every token of `source`, also past `__halt_compiler`.
pub(crate) fn lex_all(source: &[u8], short_tags: bool) -> Vec<lexer::Token<'_>> {
    lexer::lex(source, false, short_tags)
}

fn list(values: impl IntoIterator<Item = Value>) -> Value {
    Value::array(Array::from_values(values))
}

/// A token of one sign is just the sign.
fn token_get_all(interp: &Interp, args: &mut Args) -> Result<Value> {
    let source = args.str(0);
    let mut found = lexer::tokenize(&source, interp.short_open_tag());
    if args.int_or(1, 0) & TOKEN_PARSE != 0 {
        // The parser's arena (`zend_arena_create(1024 * 32)`).
        interp.check_room(32 * 1024)?;
        parsing::parse(interp, &source, &mut found)?;
    }
    let count = found.len();
    let tokens = list(found.into_iter().map(|token| {
        let text = Value::str(token.text.to_vec());
        if token.id < 256 {
            text
        } else {
            list([Value::Int(token.id), text, Value::Int(token.line)])
        }
    }));
    interp.check_result_size(count * std::mem::size_of::<Value>())?;
    Ok(tokens)
}

fn token_name(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::from(tokens::name(args.int(0)).unwrap_or("UNKNOWN")))
}

/// The source without comments and with each run of white space as one blank.
fn php_strip_whitespace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0).to_vec();
    check_not_in_handler(interp, "php_strip_whitespace")?;
    let Some(source) = read_file(interp, "php_strip_whitespace", &path, false)? else {
        return Ok(Value::str(""));
    };
    let mut out = Vec::new();
    let mut blank = false;
    let mut found = lexer::tokenize(&source, interp.short_open_tag()).into_iter();
    while let Some(token) = found.next() {
        match token.id {
            tokens::T_WHITESPACE => {
                if !blank {
                    out.push(b' ');
                    blank = true;
                }
                continue;
            }
            tokens::T_COMMENT | tokens::T_DOC_COMMENT => continue,
            tokens::T_END_HEREDOC => {
                out.extend_from_slice(token.text);
                if let Some(next) = found.next()
                    && next.id != tokens::T_WHITESPACE
                {
                    out.extend_from_slice(next.text);
                }
                out.push(b'\n');
                blank = true;
                continue;
            }
            _ => out.extend_from_slice(token.text),
        }
        blank = false;
    }
    Ok(Value::str(out))
}
