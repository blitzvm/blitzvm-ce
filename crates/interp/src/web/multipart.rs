//! `multipart/form-data`: fields and uploaded files.
//
// A close port of `rfc1867_post_handler` of `main/rfc1867.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Rasmus Lerdorf, Jani Taskinen and others.
// This product includes software developed by the Apache Group for use in the
// Apache HTTP server project (http://www.apache.org/).
// The body is in memory here, so no buffer is refilled.

use super::Request;
use crate::control::Result;
use crate::ext::mbstring::translate_input;
use crate::ext::session::{Part, Upload};
use crate::ext::standard::file::temporary_directory;
use crate::ext::standard::strings::encoding::query::register_variable;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use std::collections::HashSet;
use std::io::Write;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::OpenOptionsExt;

/// The values of `UPLOAD_ERR_*`.
const INI_SIZE: i64 = 1;
const FORM_SIZE: i64 = 2;
const PARTIAL: i64 = 3;
const NO_FILE: i64 = 4;
const CANT_WRITE: i64 = 7;

#[derive(Default)]
pub(crate) struct Parsed {
    pub post: Array,
    pub files: Array,
    /// The fields and files in order, for `session.upload_progress`.
    pub parts: Vec<Part>,
}

/// The limits of one parsing, and how it complains.
pub(crate) struct Limits {
    pub post_max_size: i64,
    pub max_input_vars: i64,
    pub max_body_parts: i64,
    pub max_file_uploads: i64,
    pub upload_max_filesize: i64,
    /// Begins a warning; empty when `request_parse_body` throws instead.
    pub at: &'static str,
}

impl Limits {
    pub fn configured(interp: &Interp, at: &'static str) -> Limits {
        let get = |name| interp.ini.get_int(name);
        Limits {
            post_max_size: get("post_max_size"),
            max_input_vars: get("max_input_vars"),
            max_body_parts: get("max_multipart_body_parts"),
            max_file_uploads: get("max_file_uploads"),
            upload_max_filesize: get("upload_max_filesize"),
            at,
        }
    }

    fn report(&self, interp: &Interp, message: String) -> Result<()> {
        if self.at.is_empty() {
            return Err(interp.throw_new("RequestParseBodyException", message));
        }
        interp.warning(format!("{}{message}", self.at))
    }

    pub fn post_too_large(&self, length: usize) -> bool {
        self.post_max_size > 0 && length as i64 > self.post_max_size
    }

    pub fn too_large(&self, interp: &Interp, length: usize) -> Result<()> {
        let limit = self.post_max_size;
        self.report(interp, format!("POST Content-Length of {length} bytes exceeds the limit of {limit} bytes"))
    }

    pub fn too_many(&self, interp: &Interp) -> Result<()> {
        let limit = self.max_input_vars;
        self.report(
            interp,
            format!("Input variables exceeded {limit}. To increase the limit change max_input_vars in php.ini."),
        )
    }
}

/// The body and how far it has been read.
struct Body<'a> {
    rest: &'a [u8],
}

impl<'a> Body<'a> {
    fn line(&mut self) -> Option<&'a [u8]> {
        let at = self.rest.iter().position(|&b| b == b'\n')?;
        let line = &self.rest[..at];
        self.rest = &self.rest[at + 1..];
        Some(line.strip_suffix(b"\r").unwrap_or(line))
    }

    /// The `Content-Disposition` and `Content-Type` of the next part.
    fn headers(&mut self, boundary: &[u8]) -> Option<[Option<Vec<u8>>; 2]> {
        while self.line()? != boundary {}
        let mut found: [Option<Vec<u8>>; 2] = [None, None];
        let mut current = None;
        while let Some(line) = self.line().filter(|line| !line.is_empty()) {
            let colon = line.iter().position(|&b| b == b':').filter(|_| !line[0].is_ascii_whitespace());
            match colon {
                Some(colon) => {
                    current = ["content-disposition", "content-type"]
                        .iter()
                        .position(|name| line[..colon].eq_ignore_ascii_case(name.as_bytes()))
                        .filter(|&which| found[which].is_none());
                    if let Some(which) = current {
                        found[which] = Some(line[colon + 1..].trim_ascii_start().to_vec());
                    }
                }
                None => {
                    if let Some(value) = current.and_then(|which: usize| found[which].as_mut()) {
                        value.extend_from_slice(line);
                    }
                }
            }
        }
        Some(found)
    }

    /// A part's content, and whether the boundary that ends it was there.
    fn content(&mut self, boundary: &[u8]) -> (&'a [u8], bool) {
        let end = [b"\n".as_slice(), boundary].concat();
        let found = self.rest.windows(end.len()).position(|w| w == end);
        // What may be the start of a boundary cut off is not content.
        let length = found.unwrap_or_else(|| {
            let tail = (1..end.len()).rev().find(|&n| self.rest.ends_with(&end[..n])).unwrap_or(0);
            self.rest.len() - tail
        });
        let content = &self.rest[..length];
        self.rest = &self.rest[if found.is_some() { length } else { self.rest.len() }..];
        let content = if found.is_some() { content.strip_suffix(b"\r").unwrap_or(content) } else { content };
        (content, found.is_some())
    }
}

/// Splits off the word before `stop`, keeping quoted text whole.
fn word<'a>(line: &mut &'a [u8], stop: u8) -> &'a [u8] {
    let text = *line;
    let mut at = 0;
    while at < text.len() && text[at] != stop {
        let quote = text[at];
        at += 1;
        if quote == b'"' || quote == b'\'' {
            while at < text.len() && text[at] != quote {
                at += if text[at] == b'\\' && text.get(at + 1) == Some(&quote) { 2 } else { 1 };
            }
            at = (at + 1).min(text.len());
        }
    }
    let found = &text[..at];
    while at < text.len() && text[at] == stop {
        at += 1;
    }
    *line = &text[at..];
    found
}

/// A parameter's value without its quotes and escapes.
fn unquoted(text: &[u8]) -> Vec<u8> {
    let text = text.trim_ascii_start();
    let (text, quote) = match text.first() {
        Some(&quote @ (b'"' | b'\'')) => (&text[1..], Some(quote)),
        _ => (&text[..text.iter().position(u8::is_ascii_whitespace).unwrap_or(text.len())], None),
    };
    let mut out = Vec::new();
    let mut bytes = text.iter().copied().peekable();
    while let Some(b) = bytes.next() {
        if Some(b) == quote {
            break;
        }
        if b == b'\\'
            && let Some(next) = bytes.next_if(|&next| next == b'\\' || Some(next) == quote)
        {
            out.push(next);
        } else {
            out.push(b);
        }
    }
    out
}

/// The boundary the content type names, with the two dashes before it.
fn boundary(content_type: &[u8]) -> std::result::Result<Vec<u8>, &'static str> {
    const MISSING: &str = "Missing boundary in multipart/form-data POST data";
    let lower = content_type.to_ascii_lowercase();
    let at = lower.windows(8).position(|w| w == b"boundary").ok_or(MISSING)?;
    let rest = &content_type[at..];
    let equals = rest.iter().position(|&b| b == b'=').ok_or(MISSING)?;
    let value = &rest[equals + 1..];
    let value = match value.strip_prefix(b"\"") {
        Some(quoted) => {
            let end = quoted.iter().position(|&b| b == b'"');
            &quoted[..end.ok_or("Invalid boundary in multipart/form-data POST data")?]
        }
        None => &value[..value.iter().position(|&b| b == b',' || b == b';').unwrap_or(value.len())],
    };
    Ok([b"--".as_slice(), value].concat())
}

/// A field name as `$_POST` has it, to tell whether two name the same.
fn normalized(name: &[u8]) -> Vec<u8> {
    let name = name.trim_ascii_start();
    let open = name.iter().position(|&b| b == b'[').unwrap_or(name.len());
    let mut out: Vec<u8> = name[..open].iter().map(|&b| if b == b' ' || b == b'.' { b'_' } else { b }).collect();
    out.extend_from_slice(&name[open..]);
    out
}

/// Brackets must pair up, with nothing but another after a closing one.
fn well_formed(name: &[u8]) -> bool {
    let mut depth = 0i32;
    for (at, &b) in name.iter().enumerate() {
        match b {
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth < 0 || name.get(at + 1).is_some_and(|&next| next != b'[') {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

/// Writes an upload to a temporary file only its owner can read.
fn temporary_file(interp: &Interp, content: &[u8]) -> Option<Vec<u8>> {
    let folder = interp.ini.get("upload_tmp_dir").filter(|d| !d.is_empty()).unwrap_or_else(temporary_directory);
    let folder = std::path::PathBuf::from(std::ffi::OsString::from_vec(folder));
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).ok()?;
    let name: String = random.iter().map(|b| format!("{b:02x}")).collect();
    let path = folder.join(format!("php{name}"));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).ok()?;
    if file.write_all(content).is_err() {
        let _ = std::fs::remove_file(&path);
        return None;
    }
    Some(path.into_os_string().into_vec())
}

struct Parser<'a> {
    interp: &'a Interp,
    limits: &'a Limits,
    parsed: Parsed,
    /// The names uploaded files took, which fields may not take over.
    protected: HashSet<Vec<u8>>,
    /// Fields taken.
    variables: i64,
    uploads_left: i64,
    anonymous: u32,
    /// The form's `MAX_FILE_SIZE`.
    max_file_size: i64,
}

impl Parser<'_> {
    fn field(&mut self, name: &[u8], value: &[u8]) -> Result<()> {
        self.parsed.parts.push(Part::Field { name: name.to_vec(), value: value.to_vec() });
        self.variables += 1;
        if self.variables <= self.limits.max_input_vars {
            if !self.protected.contains(&normalized(name)) {
                let value = Value::str(translate_input(self.interp, value.to_vec()));
                register_variable(self.interp, &mut self.parsed.post, name, value, false, "PHP Request Startup")?;
            }
        } else if self.variables == self.limits.max_input_vars + 1 {
            self.limits.too_many(self.interp)?;
        }
        if name.eq_ignore_ascii_case(b"MAX_FILE_SIZE") {
            self.max_file_size = blitz_runtime::convert::str_to_number(value).to_f64() as i64;
        }
        Ok(())
    }

    /// One entry of `$_FILES`: `field[key]`, or `field[key][index]`.
    fn entry(&mut self, field: &[u8], key: &str, value: Value) -> Result<()> {
        let open = field.iter().position(|&b| b == b'[').filter(|_| field.ends_with(b"]"));
        let name = match open {
            Some(open) => {
                let index = &field[open + 1..field.len() - 1];
                [&field[..open], b"[", key.as_bytes(), b"][", index, b"]"].concat()
            }
            None => [field, b"[", key.as_bytes(), b"]"].concat(),
        };
        if key == "tmp_name" {
            self.protected.insert(normalized(&name));
        }
        register_variable(self.interp, &mut self.parsed.files, &name, value, false, "PHP Request Startup")
    }

    fn file(&mut self, field: &[u8], filename: &[u8], content_type: Option<Vec<u8>>, content: &[u8], ended: bool) -> Result<()> {
        let mut error = 0;
        let mut path = Vec::new();
        let mut size = 0;
        let too_large = |limit: i64| limit > 0 && content.len() as i64 > limit;
        if filename.is_empty() {
            error = NO_FILE;
        } else if too_large(self.limits.upload_max_filesize) {
            error = INI_SIZE;
        } else if too_large(self.max_file_size) {
            error = FORM_SIZE;
        } else if !ended {
            error = PARTIAL;
        }
        if !filename.is_empty() {
            self.uploads_left -= 1;
        }
        if error == 0 {
            match temporary_file(self.interp, content) {
                Some(made) => {
                    self.interp.web.uploads.borrow_mut().insert(made.clone());
                    path = made;
                    size = content.len() as i64;
                }
                None => {
                    self.limits.report(self.interp, "File upload error - unable to create a temporary file".into())?;
                    error = CANT_WRITE;
                }
            }
        }
        self.parsed.parts.push(Part::File(Upload {
            field: field.to_vec(),
            filename: filename.to_vec(),
            path: path.clone(),
            error,
            length: content.len(),
        }));
        // Only the last part of a path the client sent counts as its name.
        let base = filename.rsplit(|&b| b == b'/' || b == b'\\').next().unwrap_or_default();
        let content_type = content_type.filter(|_| error == 0).unwrap_or_default();
        let content_type = content_type.split(|&b| b == b';').next().unwrap_or_default();
        self.entry(field, "name", Value::str(base.to_vec()))?;
        self.entry(field, "full_path", Value::str(filename.to_vec()))?;
        self.entry(field, "type", Value::str(content_type.to_vec()))?;
        self.protected.insert(normalized(field));
        self.entry(field, "tmp_name", Value::str(path))?;
        self.entry(field, "error", Value::Int(error))?;
        self.entry(field, "size", Value::Int(size))
    }
}

pub(crate) fn parse(interp: &Interp, request: &Request, content_type: &[u8], limits: &Limits) -> Result<Parsed> {
    let mut parser = Parser {
        interp,
        limits,
        parsed: Parsed::default(),
        protected: HashSet::new(),
        variables: 0,
        uploads_left: limits.max_file_uploads,
        anonymous: 0,
        max_file_size: 0,
    };
    if limits.post_too_large(request.content_length) {
        limits.too_large(interp, request.content_length)?;
        return Ok(parser.parsed);
    }
    let boundary = match boundary(content_type) {
        Ok(boundary) => boundary,
        Err(message) => {
            limits.report(interp, message.into())?;
            return Ok(parser.parsed);
        }
    };
    let mut parts_left = limits.max_body_parts;
    if parts_left < 0 {
        parts_left = limits.max_input_vars + limits.max_file_uploads;
    }
    let part_limit = parts_left;
    let mut body = Body { rest: &request.body };
    while !body.rest.is_empty() {
        let Some([disposition, content_type]) = body.headers(&boundary) else { break };
        let Some(disposition) = disposition else { continue };
        // Converted before it is cut up, as a byte of a character may look
        // like a quote or a backslash.
        let disposition = translate_input(interp, disposition);
        parts_left -= 1;
        if parts_left < 0 {
            limits.report(
                interp,
                format!("Multipart body parts limit exceeded {part_limit}. To increase the limit change max_multipart_body_parts in php.ini."),
            )?;
            break;
        }
        let (mut field, mut filename) = (None, None);
        let mut rest = disposition.as_slice();
        while !rest.is_empty() {
            let mut pair = word(&mut rest, b';');
            rest = rest.trim_ascii_start();
            if pair.contains(&b'=') {
                let key = word(&mut pair, b'=');
                if key.eq_ignore_ascii_case(b"name") {
                    field = Some(unquoted(pair));
                } else if key.eq_ignore_ascii_case(b"filename") {
                    filename = Some(unquoted(pair));
                }
            }
        }
        if let (Some(field), None) = (&field, &filename) {
            let (content, _) = body.content(&boundary);
            parser.field(field, content)?;
            interp.check_result_size(content.len())?;
            continue;
        }
        let mut skip = !interp.ini.get_bool("file_uploads");
        if !skip && parser.uploads_left <= 0 {
            skip = true;
            if parser.uploads_left == 0 {
                parser.uploads_left -= 1;
                limits.report(interp, "Maximum number of allowable file uploads has been exceeded".into())?;
            }
        }
        if field.is_none() && filename.is_none() {
            limits.report(interp, "File Upload Mime headers garbled".into())?;
            break;
        }
        let field = field.unwrap_or_else(|| {
            parser.anonymous += 1;
            (parser.anonymous - 1).to_string().into_bytes()
        });
        if skip || !well_formed(&field) {
            continue;
        }
        let (content, ended) = body.content(&boundary);
        parser.file(&field, &filename.unwrap_or_default(), content_type, content, ended)?;
        // Many small parts together are held against `memory_limit`.
        interp.check_result_size(content.len())?;
    }
    Ok(parser.parsed)
}
