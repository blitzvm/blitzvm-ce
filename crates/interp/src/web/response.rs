//! The response's status and header lines.
//
// Follows `sapi_header_op` and `sapi_send_headers` of `main/SAPI.c` of
// php-src 8.6, Copyright (c) The PHP Group and Contributors, Modified BSD
// License (see THIRD_PARTY_NOTICES.md).

use super::{Head, Sapi};
use crate::control::Result;
use crate::interp::Interp;

/// Whether headers may still be changed; warns that they may not.
pub(crate) fn may_modify(interp: &Interp) -> Result<bool> {
    if !interp.output.sent.get() {
        return Ok(true);
    }
    let at = match interp.output.started.borrow().as_ref() {
        Some((file, line)) => format!(" by (output started at {}:{line})", String::from_utf8_lossy(file)),
        None => String::new(),
    };
    interp.warning(format!("Cannot modify header information - headers already sent{at}"))?;
    Ok(false)
}

pub(crate) fn named(line: &[u8], name: &[u8]) -> bool {
    line.len() > name.len() && line[name.len()] == b':' && line[..name.len()].eq_ignore_ascii_case(name)
}

/// The number after the first space of a status line.
fn status_of(line: &[u8]) -> i64 {
    line.iter().position(|&b| b == b' ').map_or(200, |space| {
        blitz_runtime::convert::str_to_number(&line[space + 1..]).to_f64() as i64
    })
}

/// A new status drops a status line given for another one.
pub(crate) fn set_status(interp: &Interp, code: i64) {
    if interp.output.response_code.replace(code) != code {
        interp.output.status_line.replace(None);
    }
}

/// Adds a header line, in place of those of the same name if `replace`.
pub(crate) fn add_line(interp: &Interp, line: Vec<u8>, replace: bool) {
    let mut headers = interp.output.headers.borrow_mut();
    if replace && let Some(colon) = line.iter().position(|&b| b == b':') {
        headers.retain(|held| !named(held, &line[..colon]));
    }
    headers.push(line);
}

/// `header()` and everything that sends a header the same way. `code` is the
/// status asked for with the line, or 0. False if the line was refused.
pub(crate) fn header(interp: &Interp, line: &[u8], replace: bool, code: i64) -> Result<bool> {
    if !may_modify(interp)? || line.is_empty() {
        return Ok(false);
    }
    let end = line.iter().rposition(|&b| !(b.is_ascii_whitespace() || b == 0x0B)).map_or(0, |i| i + 1);
    let line = &line[..end];
    // Whichever comes first is named.
    if let Some(&bad) = line.iter().find(|&&b| matches!(b, b'\n' | b'\r' | 0)) {
        interp.warning(match bad {
            0 => "Header may not contain NUL bytes",
            _ => "Header may not contain more than a single header, new line detected",
        })?;
        return Ok(false);
    }
    if line.len() >= 5 && line[..5].eq_ignore_ascii_case(b"HTTP/") {
        set_status(interp, status_of(line));
        interp.output.status_line.replace(Some(line.to_vec()));
        return Ok(true);
    }
    let mut stored = line.to_vec();
    if let Some(colon) = line.iter().position(|&b| b == b':') {
        let name = &line[..colon];
        let status = interp.output.response_code.get();
        if name.eq_ignore_ascii_case(b"Content-Type") {
            let value = &line[colon + 1..];
            let value = &value[value.iter().take_while(|&&b| b == b' ').count()..];
            let charset = interp.ini.get("default_charset").unwrap_or_default();
            if !charset.is_empty() && value.starts_with(b"text/") && !value.windows(8).any(|w| w == b"charset=") {
                stored = [b"Content-type: ".as_slice(), value, b";charset=", &charset].concat();
            }
            interp.output.default_type.set(false);
        } else if name.eq_ignore_ascii_case(b"Content-Length") {
            // The length of a compressed body cannot be told in advance.
            if crate::ext::optional::alter(interp, "zlib.output_compression", b"0")? {
                interp.ini.set("zlib.output_compression", b"0".to_vec());
            }
        } else if name.eq_ignore_ascii_case(b"Location") {
            if !(300..=399).contains(&status) && status != 201 {
                let request = interp.web.request.borrow().clone();
                // `php -S` counts protocol versions so that none passes this test.
                let other = interp.sapi != Sapi::CliServer && request.http11 && !matches!(request.method.as_slice(), b"" | b"GET" | b"HEAD");
                set_status(interp, if code != 0 { code } else if other { 303 } else { 302 });
            }
        } else if name.eq_ignore_ascii_case(b"WWW-Authenticate") {
            set_status(interp, 401);
        }
    }
    if code != 0 {
        set_status(interp, code);
    }
    add_line(interp, stored, replace);
    Ok(true)
}

/// "Thu, 19 Nov 1981 08:52:00 GMT"
pub(crate) fn http_date(seconds: i64) -> String {
    jiff::Timestamp::from_second(seconds)
        .map(|at| at.to_zoned(jiff::tz::TimeZone::UTC).strftime("%a, %d %b %Y %H:%M:%S GMT").to_string())
        .unwrap_or_default()
}

/// `default_mimetype` with `default_charset`.
fn default_content_type(interp: &Interp) -> Vec<u8> {
    let mimetype = interp.ini.get("default_mimetype").unwrap_or_default();
    let charset = interp.ini.get("default_charset").unwrap_or_default();
    let mut line = [b"Content-type: ".as_slice(), &mimetype].concat();
    if !charset.is_empty() && mimetype.len() >= 5 && mimetype[..5].eq_ignore_ascii_case(b"text/") {
        line.extend_from_slice(b"; charset=");
        line.extend(charset);
    }
    line
}

impl Interp {
    /// The status and headers a new request starts with.
    pub(crate) fn reset_response(&self) {
        let output = &self.output;
        output.buffers.borrow_mut().clear();
        output.started.replace(None);
        output.sent.set(false);
        output.header_callback.replace(None);
        output.headers.borrow_mut().clear();
        output.response_code.set(if self.sapi.is_web() { 200 } else { 0 });
        output.status_line.replace(None);
        output.default_type.set(self.sapi.is_web());
        self.aborted.set(false);
        if self.sapi.is_web() && self.ini.get_bool("expose_php") {
            output.headers.borrow_mut().push(b"X-Powered-By: PHP/8.6.1".to_vec());
        }
        self.open_configured_buffer();
    }

    /// Sends the status and headers, before the first byte of the body.
    pub fn send_headers(&self) -> Result<()> {
        if self.output.sent.get() {
            return Ok(());
        }
        if self.output.default_type.replace(false) && self.output.response_code.get() != 304 {
            add_line(self, default_content_type(self), false);
        }
        let callback = self.output.header_callback.borrow_mut().take();
        if let Some(callback) = callback {
            // What the callback prints goes out ahead of what was buffered.
            let buffers = self.output.buffers.take();
            let called = self.call_value(&callback, Vec::new());
            self.output.buffers.replace(buffers);
            called?;
            if self.output.sent.get() {
                return Ok(());
            }
        }
        self.output.sent.set(true);
        if self.sapi == Sapi::Cli {
            return Ok(());
        }
        let failed = self.web.client.borrow_mut().as_mut().is_some_and(|client| {
            let status_line = self.output.status_line.borrow();
            let lines = self.output.headers.borrow();
            let head = Head { status: self.output.response_code.get(), status_line: status_line.as_deref(), lines: &lines };
            client.send_head(&head).is_err()
        });
        if failed {
            // Headers that could not be sent are not sent (`sapi_send_headers`).
            self.output.sent.set(false);
            self.client_gone()?;
        }
        Ok(())
    }
}
