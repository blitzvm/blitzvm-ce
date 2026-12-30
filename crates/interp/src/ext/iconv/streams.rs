//! The `convert.iconv.*` stream filters and `ob_iconv_handler`, after
//! php-src `ext/iconv/iconv.c` (`php_iconv_stream_filter_*` and
//! `php_iconv_output_handler`).

use super::{append, configured, convert, open, report, NAME_LIMIT};
use crate::control::Result;
use crate::ext::standard::file::{write_seek_mode, Seekable, Transform};
use crate::interp::Interp;
use crate::output::{Handled, Handler, HANDLER_CLEAN, HANDLER_FINAL, HANDLER_START};
use crate::web::response::header;
use blitz_iconv::{Converter, Error};
use blitz_runtime::Array;

struct Conversion {
    converter: Converter,
    from: String,
    to: String,
    /// The start of a character whose end has not come yet.
    held: Vec<u8>,
    seeking: Seekable,
}

impl Conversion {
    fn failure(&self, what: &str) -> String {
        format!("iconv stream filter (\"{}\"=>\"{}\"): {what}", self.from, self.to)
    }
}

impl Transform for Conversion {
    fn transform(&mut self, input: &[u8], flush: bool, closing: bool) -> std::result::Result<Vec<u8>, String> {
        let mut data = std::mem::take(&mut self.held);
        data.extend_from_slice(input);
        let mut out = Vec::new();
        let mut buffer = vec![0; data.len() + 64];
        let mut rest = data.as_slice();
        while !rest.is_empty() {
            let step = self.converter.step(Some(rest), &mut buffer);
            out.extend_from_slice(&buffer[..step.written]);
            rest = &rest[step.read..];
            match step.result {
                Ok(()) => {}
                Err(Error::OutputFull) => buffer.resize(buffer.len() * 2, 0),
                Err(Error::Incomplete) => {
                    self.held = rest.to_vec();
                    break;
                }
                Err(Error::Illegal) => return Err(self.failure("invalid multibyte sequence")),
                Err(Error::Other(_)) => return Err(self.failure("unknown error")),
            }
        }
        if flush || closing {
            if !self.held.is_empty() || append(&mut self.converter, None, &mut out).is_err() {
                return Err(self.failure("invalid multibyte sequence"));
            }
        }
        Ok(out)
    }

    fn reset(&mut self) -> bool {
        self.held.clear();
        append(&mut self.converter, None, &mut Vec::new()).is_ok()
    }

    fn label(&self) -> &'static str {
        "convert.iconv.*"
    }

    fn seekable(&self, reading: bool) -> Seekable {
        if reading { Seekable::Start } else { self.seeking }
    }

    fn warns(&self) -> bool {
        true
    }
}

/// The filter `convert.iconv.FROM/TO` (or `FROM.TO`); `None` if there is no
/// such conversion (`php_iconv_stream_filter_factory_create`).
pub fn filter(interp: &Interp, name: &[u8], params: Option<&Array>) -> Result<Option<Box<dyn Transform>>> {
    let Some(seeking) = write_seek_mode(interp, params)? else {
        return Ok(None);
    };
    // PHP reads the name as a C string.
    if name.contains(&0) {
        return Ok(None);
    }
    let charsets = &name[b"convert.iconv.".len()..];
    let Some(at) = charsets.iter().position(|&b| b == b'/' || b == b'.') else {
        return Ok(None);
    };
    let (from, to) = (&charsets[..at], &charsets[at + 1..]);
    if from.len() >= NAME_LIMIT || to.len() >= NAME_LIMIT {
        return Ok(None);
    }
    let Ok(converter) = open(to, from) else {
        return Ok(None);
    };
    let shown = |name: &[u8]| String::from_utf8_lossy(name).into_owned();
    Ok(Some(Box::new(Conversion { converter, from: shown(from), to: shown(to), held: Vec::new(), seeking })))
}

/// The handler of `ob_start('ob_iconv_handler')`: output goes from the
/// internal encoding to the output encoding.
pub struct OutputHandler;

impl Handler for OutputHandler {
    fn handle(&mut self, interp: &Interp, data: &[u8], mode: i64) -> Result<Option<Handled>> {
        let first = mode & HANDLER_START != 0;
        let to = configured(interp, "output_encoding");
        let mut immutable = false;
        if first {
            if interp.output.sent.get() {
                return Ok(None);
            }
            let kept = mode & HANDLER_CLEAN == 0 || mode & HANDLER_FINAL == 0;
            if kept && let Some(kind) = text_type(interp) {
                let end = to.windows(2).position(|pair| pair == b"//").unwrap_or(to.len());
                let line = [b"Content-Type:", kind.as_slice(), b"; charset=", &to[..end]].concat();
                header(interp, &line, true, 0)?;
                immutable = true;
            }
        }
        let mut out = Vec::new();
        if !data.is_empty() {
            let from = configured(interp, "internal_encoding");
            let (converted, fault) = convert(data, &to, &from);
            if let Some(fault) = fault {
                report(interp, "ob_end_flush", fault, &to, &from)?;
            }
            out = converted;
        }
        Ok(Some(Handled { out, immutable }))
    }
}

/// The type the response is of, if that is a kind of text.
fn text_type(interp: &Interp) -> Option<Vec<u8>> {
    let set = interp.output.headers.borrow().iter().rev().find_map(|line| {
        let colon = line.iter().position(|&b| b == b':')?;
        line[..colon].eq_ignore_ascii_case(b"content-type").then(|| line[colon + 1..].trim_ascii().to_vec())
    });
    let kind = match set {
        Some(kind) if kind.to_ascii_lowercase().starts_with(b"text/") => kind,
        Some(_) => return None,
        None => interp.ini.get("default_mimetype").unwrap_or_else(|| b"text/html".to_vec()),
    };
    Some(kind.split(|&b| b == b';').next().unwrap_or_default().to_vec())
}
