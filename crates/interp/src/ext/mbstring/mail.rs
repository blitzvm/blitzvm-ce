//! `mb_send_mail`: `mail()` with the subject and message encoded as the
//! language asks, translated from `ext/mbstring/mbstring.c` of php-src 8.6
//! (Copyright The PHP Group and Contributors), Modified BSD License
//! (BSD-3-Clause).

use super::convert::convert;
use super::encoding::{self, Encoding};
use super::mime::header_value;
use super::settings::{internal_encoding, language};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::{file, mail};
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("mb_send_mail", mb_send_mail);
}

/// The character set of a language's mail, and how its headers (base64 or
/// quoted-printable) and body are carried.
pub(super) fn carriage(language: &str) -> (&'static str, bool, &'static str) {
    match language {
        "Japanese" => ("ISO-2022-JP", true, "7bit"),
        "Korean" => ("ISO-2022-KR", true, "7bit"),
        "English" => ("ISO-8859-1", false, "8bit"),
        "German" => ("ISO-8859-15", false, "8bit"),
        "Simplified Chinese" => ("HZ", true, "7bit"),
        "Traditional Chinese" => ("BIG-5", true, "8bit"),
        "Russian" => ("KOI8-R", false, "8bit"),
        "Armenian" => ("ArmSCII-8", false, "8bit"),
        "Turkish" => ("ISO-8859-9", false, "8bit"),
        "Ukrainian" => ("KOI8-U", false, "8bit"),
        // `neutral` and `uni`.
        _ => ("UTF-8", true, "BASE64"),
    }
}

/// The header lines by lower-case name; a line starting with space goes on
/// from the one before.
fn parse_headers(text: &[u8]) -> Vec<(Vec<u8>, Vec<u8>)> {
    let mut fields: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    for line in text.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.starts_with(b" ") || line.starts_with(b"\t") {
            if let Some((_, value)) = fields.last_mut() {
                value.extend_from_slice(line);
            }
        } else if let Some(colon) = line.iter().position(|&b| b == b':') {
            fields.push((line[..colon].trim_ascii().to_ascii_lowercase(), line[colon + 1..].trim_ascii().to_vec()));
        }
    }
    fields
}

/// The charset a `Content-Type` names, if its first parameter does.
fn named_charset(content_type: &[u8]) -> Option<&[u8]> {
    let start = content_type.iter().position(|&b| b == b';')? + 1;
    let mut words = content_type[start..].split(|b| b" \t=\"".contains(b)).filter(|w| !w.is_empty());
    words.next().filter(|name| name.eq_ignore_ascii_case(b"charset"))?;
    words.next()
}

fn mb_send_mail(interp: &Interp, args: &mut Args) -> Result<Value> {
    for (position, name) in [(0, "to"), (1, "subject"), (2, "message"), (4, "additional_params")] {
        if args.len() > position {
            file::check_path(interp, "mb_send_mail", position as u32 + 1, name, &args.str(position))?;
        }
    }
    let mut headers = match args.get(3) {
        Value::Array(headers) => mail::build_headers(interp, &headers)?,
        Value::String(text) => {
            if text.contains(&0) {
                return Err(interp.value_error("mb_send_mail(): Argument #4 ($additional_headers) must not contain any null bytes"));
            }
            text.trim_ascii().to_vec()
        }
        _ => Vec::new(),
    };

    let (charset, base64_headers, body) = carriage(language(interp));
    let known = |name: &str| encoding::find(name.as_bytes()).unwrap_or(&encoding::UTF_8);
    let mut charset: &'static Encoding = known(charset);
    let mut body: &'static Encoding = known(body);
    let fields = parse_headers(&headers);
    let field = |name: &[u8]| fields.iter().find(|(n, _)| n == name).map(|(_, value)| value.as_slice());

    let content_type = field(b"content-type");
    if let Some(name) = content_type.and_then(named_charset) {
        charset = match encoding::find(name) {
            Some(found) => found,
            None => {
                let shown = String::from_utf8_lossy(name);
                interp.warning(format!("mb_send_mail(): Unsupported charset \"{shown}\" - will be regarded as ascii"))?;
                known("ASCII")
            }
        };
    }
    let transfer = field(b"content-transfer-encoding");
    if let Some(name) = transfer {
        body = match encoding::find(name).filter(|found| matches!(found.name, "BASE64" | "7bit" | "8bit")) {
            Some(found) => found,
            None => {
                let shown = String::from_utf8_lossy(name);
                interp.warning(format!(
                    "mb_send_mail(): Unsupported transfer encoding \"{shown}\" - will be regarded as 8bit"
                ))?;
                known("8bit")
            }
        };
    }

    let line_end: &[u8] = if interp.ini.get_bool("mail.mixed_lf_and_crlf") { b"\n" } else { b"\r\n" };
    let from = internal_encoding(interp);
    let indent = "Subject: [PHP-jp nnnnnnnn]".len() + line_end.len();
    let subject = header_value(&args.str(1), from, charset, base64_headers, line_end, indent);
    let text = convert(interp, charset, from, &args.str(2));
    let message = convert(interp, body, known("8bit"), &text);

    let has_version = field(b"mime-version").is_some();
    let mut add = |line: Vec<u8>| {
        if !headers.is_empty() {
            headers.extend_from_slice(line_end);
        }
        headers.extend(line);
    };
    if !has_version {
        add(b"MIME-Version: 1.0".to_vec());
    }
    if content_type.is_none() {
        let mut line = b"Content-Type: text/plain".to_vec();
        if !charset.mime.is_empty() {
            line.extend([b"; charset=".as_slice(), charset.mime.as_bytes()].concat());
        }
        add(line);
    }
    if transfer.is_none() {
        let name = if body.mime.is_empty() { "7bit" } else { body.mime };
        add(format!("Content-Transfer-Encoding: {name}").into_bytes());
    }

    let forced = interp.ini.get("mail.force_extra_parameters").unwrap_or_default();
    let extra = match args.non_null(4) {
        _ if !forced.is_empty() => forced.to_vec(),
        Some(_) => args.str(4).to_vec(),
        None => Vec::new(),
    };
    let extra = file::escaped_command(&extra, crate::ext::standard::strings::utf8_ctype(interp));
    let to = mail::one_line(&args.str(0));
    Ok(Value::Bool(mail::send(interp, &to, &subject, &message, &headers, &extra)?))
}
