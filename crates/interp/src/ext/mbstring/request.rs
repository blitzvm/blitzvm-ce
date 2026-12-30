//! `mbstring.encoding_translation`: what a request brings is converted to the
//! internal encoding (`ext/mbstring/mb_gpc.c` of php-src).

use super::convert::{self, query_encoding};
use super::encoding;
use super::settings::{Source, internal_encoding, set_input_identified, set_source_identified, setting};
use crate::control::Result;
use crate::interp::Interp;
use crate::output::{Buffer, HANDLER_STDFLAGS};
use blitz_runtime::Value;

pub(crate) fn translates_input(interp: &Interp) -> bool {
    interp.ini.get_bool("mbstring.encoding_translation")
}

/// The names and values one source of a request brought, in the internal
/// encoding. The encoding they were in is told by `mb_http_input`.
/// (`_php_mb_encoding_handler_ex`.)
pub(crate) fn translate_pairs(interp: &Interp, source: Source, pairs: &mut [(Vec<u8>, Vec<u8>)]) -> Result<()> {
    if pairs.is_empty() {
        return Ok(());
    }
    let pieces: Vec<&[u8]> = pairs.iter().flat_map(|(name, value)| [name.as_slice(), value.as_slice()]).collect();
    let from = query_encoding(interp, &pieces, "PHP Request Startup")?;
    let name = from.map_or("pass", |encoding| encoding.name);
    set_input_identified(interp, Some(name));
    set_source_identified(interp, source, name);
    let to = internal_encoding(interp);
    if let Some(from) = from.filter(|from| from.name != to.name) {
        for piece in pairs.iter_mut().flat_map(|(name, value)| [name, value]) {
            *piece = convert::convert(interp, to, from, piece);
        }
    }
    Ok(())
}

/// A name, a value or a header of a multipart body, as the script is to see
/// it.
pub(crate) fn translate_input(interp: &Interp, bytes: Vec<u8>) -> Vec<u8> {
    if !translates_input(interp) {
        return bytes;
    }
    let named = setting(interp, &["mbstring.http_input", "input_encoding", "default_charset"]);
    let first = named.split(|&b| b == b',').next().unwrap_or_default().trim_ascii();
    let Some(from) = encoding::find(first) else { return bytes };
    let to = internal_encoding(interp);
    if from.name == to.name {
        return bytes;
    }
    convert::convert(interp, to, from, &bytes)
}

/// The buffer `output_handler=mb_output_handler` asks for at the start of a
/// request (`php_output_start_user` in `php_request_startup`).
pub(crate) fn start_output_handler(interp: &Interp) {
    if interp.ini.get("output_handler").is_none_or(|name| name != b"mb_output_handler") {
        return;
    }
    interp.output.buffers.borrow_mut().push(Buffer {
        data: Vec::new(),
        handler: Some(Value::str("mb_output_handler")),
        rewriter: None,
        native: None,
        name: b"mb_output_handler".to_vec(),
        chunk_size: 0,
        flags: HANDLER_STDFLAGS,
    });
}
