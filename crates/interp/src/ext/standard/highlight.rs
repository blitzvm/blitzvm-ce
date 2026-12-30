//! `highlight_string` and `highlight_file`: PHP source as coloured HTML
//! (Zend/zend_highlight.c).

use super::file::read_file;
use super::output::check_not_in_handler;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::tokenizer::{lex_all, tokens};
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("highlight_string", highlight_string);
    table.add("highlight_file", highlight_file);
    table.alias("show_source", "highlight_file");
}

/// The `highlight.*` setting that colours a token.
fn colour(id: i64) -> &'static str {
    match id {
        tokens::T_INLINE_HTML => "highlight.html",
        tokens::T_COMMENT | tokens::T_DOC_COMMENT => "highlight.comment",
        34 | tokens::T_ENCAPSED_AND_WHITESPACE | tokens::T_CONSTANT_ENCAPSED_STRING => "highlight.string",
        // Tags, magic constants and whatever has a value: names and numbers.
        tokens::T_OPEN_TAG
        | tokens::T_OPEN_TAG_WITH_ECHO
        | tokens::T_CLOSE_TAG
        | tokens::T_LINE
        | tokens::T_FILE
        | tokens::T_DIR
        | tokens::T_TRAIT_C
        | tokens::T_METHOD_C
        | tokens::T_FUNC_C
        | tokens::T_PROPERTY_C
        | tokens::T_NS_C
        | tokens::T_CLASS_C
        | tokens::T_STRING
        | tokens::T_VARIABLE
        | tokens::T_LNUMBER
        | tokens::T_DNUMBER
        | tokens::T_NAME_FULLY_QUALIFIED
        | tokens::T_NAME_RELATIVE
        | tokens::T_NAME_QUALIFIED
        | tokens::T_STRING_VARNAME
        | tokens::T_NUM_STRING => "highlight.default",
        _ => "highlight.keyword",
    }
}

fn escape(out: &mut Vec<u8>, text: &[u8]) {
    for &byte in text {
        match byte {
            b'<' => out.extend_from_slice(b"&lt;"),
            b'>' => out.extend_from_slice(b"&gt;"),
            b'&' => out.extend_from_slice(b"&amp;"),
            b'\t' => out.extend_from_slice(b"    "),
            _ => out.push(byte),
        }
    }
}

fn highlight(interp: &Interp, source: &[u8]) -> Vec<u8> {
    let value = |name: &str| interp.ini.get(name).unwrap_or_default();
    let html = value("highlight.html");
    let mut last = html.clone();
    let mut out = [&b"<pre><code style=\"color: "[..], &last, b"\">"].concat();
    for token in lex_all(source, interp.short_open_tag()) {
        if token.id != tokens::T_WHITESPACE {
            let next = value(colour(token.id));
            if next != last {
                if last != html {
                    out.extend_from_slice(b"</span>");
                }
                last = next;
                if last != html {
                    out.extend_from_slice(&[&b"<span style=\"color: "[..], &last, b"\">"].concat());
                }
            }
        }
        escape(&mut out, token.text);
    }
    if last != html {
        out.extend_from_slice(b"</span>");
    }
    out.extend_from_slice(b"</code></pre>");
    out
}

/// Printed, or returned if the second argument says so.
fn finish(interp: &Interp, args: &mut Args, html: Vec<u8>) -> Result<Value> {
    if args.bool(1) {
        return Ok(Value::str(html));
    }
    interp.echo(&html)?;
    Ok(Value::Bool(true))
}

fn highlight_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.bool(1) {
        check_not_in_handler(interp, "highlight_string")?;
    }
    let html = highlight(interp, &args.str(0));
    finish(interp, args, html)
}

fn highlight_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0);
    if args.bool(1) {
        check_not_in_handler(interp, "highlight_file")?;
    }
    let Some(source) = read_file(interp, "highlight_file", &path, false)? else {
        interp.warning(format!(
            "highlight_file(): Failed opening '{}' for highlighting",
            String::from_utf8_lossy(&path)
        ))?;
        return Ok(Value::Bool(false));
    };
    let html = highlight(interp, &source);
    finish(interp, args, html)
}
