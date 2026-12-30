//! `mail()`: the message goes to the program `sendmail_path` names.
//!
//! A close port of `ext/standard/mail.c` of php-src 8.6, Copyright (c) The PHP
//! Group and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
//! Author: Rasmus Lerdorf.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};

/// The exit status of a delivery that will be tried again.
const TEMPORARY_FAILURE: i32 = 75;

pub(super) fn register(table: &mut Table) {
    table.add("mail", mail);
}

/// What makes a header value end the header: the message of the error.
fn broken_value(value: &[u8]) -> Option<&'static str> {
    let folds = |at: usize| matches!(value.get(at), Some(b' ' | b'\t'));
    let mut at = 0;
    while at < value.len() {
        match value[at] {
            b'\r' if value.get(at + 1) != Some(&b'\n') => return Some("CR character that is"),
            b'\r' if value.len() - at >= 3 && folds(at + 2) => at += 3,
            b'\r' => return Some("CRLF characters that are used as a line separator and are"),
            b'\n' if folds(at + 1) => at += 2,
            b'\n' => return Some("LF character that is"),
            0 => return Some("NULL character that is"),
            _ => at += 1,
        }
    }
    None
}

fn header(interp: &Interp, out: &mut Vec<u8>, name: &[u8], value: &Value) -> Result<()> {
    let shown = String::from_utf8_lossy(name);
    match value {
        Value::String(text) => {
            if !name.iter().all(|&b| (33..=126).contains(&b) && b != b':') {
                return Err(interp.value_error(format!("Header name \"{shown}\" contains invalid characters")));
            }
            if let Some(what) = broken_value(text) {
                return Err(interp.value_error(format!("Header \"{shown}\" contains {what} not allowed in the header")));
            }
            out.extend([name, b": ", text, b"\r\n"].concat());
            Ok(())
        }
        Value::Array(list) => headers_of(interp, out, name, list),
        other => Err(interp.type_error(format!(
            "Header \"{shown}\" must be of type array|string, {} given",
            other.type_name()
        ))),
    }
}

/// Several headers of one name.
fn headers_of(interp: &Interp, out: &mut Vec<u8>, name: &[u8], list: &Array) -> Result<()> {
    let shown = String::from_utf8_lossy(name);
    for (key, slot) in list.iter() {
        if let Key::Str(key) = key {
            return Err(interp.type_error(format!(
                "Header \"{shown}\" must only contain numeric keys, \"{}\" found",
                String::from_utf8_lossy(&key)
            )));
        }
        let value = slot.get();
        if !matches!(value, Value::String(_)) {
            return Err(interp.type_error(format!(
                "Header \"{shown}\" must only contain values of type string, {} found",
                value.type_name()
            )));
        }
        header(interp, out, name, &value)?;
    }
    Ok(())
}

/// The header lines an array of them gives.
pub(crate) fn build_headers(interp: &Interp, headers: &Array) -> Result<Vec<u8>> {
    /// Headers that can be given only once.
    const SINGLE: [&str; 10] = [
        "orig-date", "from", "sender", "reply-to", "cc", "bcc", "message-id", "references", "in-reply-to", "date",
    ];
    let mut out = Vec::new();
    for (key, slot) in headers.iter() {
        let name = match key {
            Key::Str(name) => name,
            Key::Int(number) => {
                return Err(interp.type_error(format!("Header name cannot be numeric, {number} given")));
            }
        };
        let is = |wanted: &str| name.eq_ignore_ascii_case(wanted.as_bytes());
        for refused in ["To", "Subject"] {
            if is(refused) {
                return Err(interp.value_error(format!("The additional headers cannot contain the \"{refused}\" header")));
            }
        }
        let value = slot.get();
        if let Some(single) = SINGLE[..9].iter().find(|single| is(single))
            && matches!(value, Value::Array(_))
        {
            return Err(interp.type_error(format!("Header \"{single}\" must be of type string, array given")));
        }
        header(interp, &mut out, &name, &value)?;
    }
    out.truncate(out.len().saturating_sub(2));
    Ok(out)
}

/// A recipient or subject on one line: trailing space goes, and control
/// characters that do not fold a long header become spaces.
pub(crate) fn one_line(text: &[u8]) -> Vec<u8> {
    let end = text.iter().rposition(|b| !b.is_ascii_whitespace() && *b != 0x0b).map_or(0, |at| at + 1);
    let mut out = text[..end].to_vec();
    let mut at = 0;
    while at < out.len() {
        if out[at].is_ascii_control() {
            if out[at..].starts_with(b"\r\n") && matches!(out.get(at + 2), Some(b' ' | b'\t')) {
                at += 2;
                while matches!(out.get(at + 1), Some(b' ' | b'\t')) {
                    at += 1;
                }
            } else {
                out[at] = b' ';
            }
        }
        at += 1;
    }
    out
}

/// Whether the headers have an empty line or end a line wrongly.
fn broken_lines(headers: &[u8]) -> bool {
    if headers.first().is_some_and(|&b| !(33..=126).contains(&b) || b == b':') {
        return true;
    }
    let at = |i: usize| headers.get(i).copied().unwrap_or(0);
    let mut i = 0;
    while i < headers.len() {
        match headers[i] {
            b'\r' if matches!(at(i + 1), 0 | b'\r') || at(i + 1) == b'\n' && matches!(at(i + 2), 0 | b'\n' | b'\r') => {
                return true;
            }
            b'\n' if matches!(at(i + 1), 0 | b'\r' | b'\n') => return true,
            b'\r' | b'\n' => i += 2,
            _ => i += 1,
        }
    }
    false
}

/// Adds a line about the message to the file `mail.log` names.
fn log(interp: &Interp, to: &[u8], subject: &[u8], headers: &[u8]) -> Result<()> {
    let target = interp.ini.get("mail.log").unwrap_or_default();
    if target.is_empty() || &target[..] == b"syslog" {
        return Ok(());
    }
    let file = interp.file.borrow().clone();
    let mut line = format!("mail() on [{}:{}]: To: ", String::from_utf8_lossy(&file), interp.line.get()).into_bytes();
    line.extend([to, b" -- Headers: ", headers, b" -- Subject: ", subject].concat());
    if !headers.is_empty() {
        line.iter_mut().filter(|b| matches!(b, b'\r' | b'\n')).for_each(|b| *b = b' ');
    }
    let now = interp.call_value(&Value::from("date"), vec![Value::from("d-M-Y H:i:s e")])?;
    let now = interp.to_string(&now)?;
    let entry = [b"[".as_slice(), &now, b"] ", &line, b"\n"].concat();
    let path = std::path::Path::new(std::ffi::OsStr::from_bytes(&target));
    let written = std::fs::OpenOptions::new().append(true).create(true).open(path).and_then(|mut f| f.write_all(&entry));
    if let Err(error) = written {
        let reason = super::file::reason(&error);
        interp.warning(format!("mail(): Failed to open stream: {reason}"))?;
    }
    Ok(())
}

pub(crate) fn send(interp: &Interp, to: &[u8], subject: &[u8], message: &[u8], headers: &[u8], extra: &[u8]) -> Result<bool> {
    log(interp, to, subject, headers)?;
    let mode = interp.ini.get("mail.cr_lf_mode").unwrap_or_default();
    let lf_messages = &mode[..] == b"lf";
    let line_end: &[u8] = match &mode[..] {
        b"lf" | b"mixed" | b"os" => b"\n",
        _ if interp.ini.get_bool("mail.mixed_lf_and_crlf") => b"\n",
        _ => b"\r\n",
    };
    let mut headers = headers.to_vec();
    if interp.ini.get_bool("mail.add_x_header") {
        let file = interp.file.borrow().clone();
        let name = file.rsplit(|&b| b == b'/').next().unwrap_or_default().to_vec();
        let owner = std::fs::metadata("/proc/self").map_or(0, |m| std::os::unix::fs::MetadataExt::uid(&m));
        let mut origin = format!("X-PHP-Originating-Script: {owner}:").into_bytes();
        origin.extend(name);
        if !headers.is_empty() {
            origin.extend([line_end, &headers].concat());
        }
        headers = origin;
    }
    if !headers.is_empty() && broken_lines(&headers) {
        interp.warning("mail(): Multiple or malformed newlines found in additional_header")?;
        return Ok(false);
    }
    let sendmail = interp.ini.get("sendmail_path").unwrap_or_default();
    if sendmail.is_empty() {
        return Ok(false);
    }
    let mut command = sendmail.to_vec();
    if !extra.is_empty() {
        command.push(b' ');
        command.extend_from_slice(extra);
    }

    let mut text = [b"To: ".as_slice(), to, line_end, b"Subject: ", subject, line_end].concat();
    if !headers.is_empty() {
        text.extend([&headers[..], line_end].concat());
    }
    text.extend_from_slice(line_end);
    let mut rest = message;
    while lf_messages && let Some(at) = rest.windows(2).position(|pair| pair == b"\r\n") {
        text.extend_from_slice(&rest[..at]);
        rest = &rest[at + 1..];
    }
    text.extend([rest, line_end].concat());

    let child = std::process::Command::new("/bin/sh")
        .arg0("sh")
        .arg("-c")
        .arg(std::ffi::OsStr::from_bytes(&command))
        .stdin(std::process::Stdio::piped())
        .spawn();
    let Ok(mut child) = child else {
        let shown = String::from_utf8_lossy(&sendmail);
        interp.warning(format!("mail(): Could not execute mail delivery program '{shown}'"))?;
        return Ok(false);
    };
    if let Some(mut input) = child.stdin.take() {
        // A program that does not read it all answers with its status.
        let _ = input.write_all(&text);
    }
    let status = match child.wait() {
        Ok(status) => status,
        Err(error) => {
            interp.warning(format!("mail(): Sendmail pclose failed ({error})"))?;
            return Ok(false);
        }
    };
    match status.code() {
        Some(0 | TEMPORARY_FAILURE) => Ok(true),
        Some(code) => {
            interp.warning(format!("mail(): Sendmail exited with non-zero exit code {code}"))?;
            Ok(false)
        }
        None => {
            let signal = status.signal().unwrap_or(0);
            let name = String::from_utf8_lossy(&blitz_posix::signal_name(signal)).into_owned();
            interp.warning(format!("mail(): Sendmail killed by signal {signal} ({name})"))?;
            Ok(false)
        }
    }
}

fn mail(interp: &Interp, args: &mut Args) -> Result<Value> {
    for (position, name) in [(0, "to"), (1, "subject"), (2, "message"), (4, "additional_params")] {
        if args.len() > position {
            super::file::check_path(interp, "mail", position as u32 + 1, name, &args.str(position))?;
        }
    }
    let headers = match args.get(3) {
        Value::Array(headers) => build_headers(interp, &headers)?,
        Value::String(text) => {
            if text.contains(&0) {
                return Err(interp.value_error("mail(): Argument #4 ($additional_headers) must not contain any null bytes"));
            }
            let trimmed = |b: &u8| !b.is_ascii_whitespace() && *b != 0x0b && *b != 0;
            // Only the end is trimmed: a newline before the first header is
            // refused when the message is sent.
            let end = text.iter().rposition(trimmed).map_or(0, |at| at + 1);
            text[..end].to_vec()
        }
        _ => Vec::new(),
    };
    let forced = interp.ini.get("mail.force_extra_parameters").unwrap_or_default();
    let extra = if !forced.is_empty() { forced.to_vec() } else { args.str(4).to_vec() };
    let extra = super::file::escaped_command(&extra, super::strings::utf8_ctype(interp));
    let (to, subject) = (one_line(&args.str(0)), one_line(&args.str(1)));
    Ok(Value::Bool(send(interp, &to, &subject, &args.str(2), &headers, &extra)?))
}
