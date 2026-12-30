//! One request described by the environment and standard input, answered on
//! standard output, as `php-cgi` does.
//
// Follows `sapi/cgi/cgi_main.c` of php-src 8.6, Copyright (c) The PHP Group
// and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).

use crate::status::reason;
use blitz_interp::web::{Client, Ending, Head, Request, Sapi};
use blitz_interp::Interp;
use std::io::{self, Read, Write};
use std::os::unix::ffi::OsStringExt;
use std::process::ExitCode;

struct Output {
    /// php-cgi's `-q`: no headers.
    quiet: bool,
}

impl Client for Output {
    fn send_head(&mut self, head: &Head) -> io::Result<()> {
        if self.quiet {
            return Ok(());
        }
        let mut out = io::stdout().lock();
        let is_status = |line: &[u8]| line.len() > 7 && line[..7].eq_ignore_ascii_case(b"Status:");
        let mut status = head.status;
        let mut written = false;
        if status != 200 {
            let from_line = head.status_line.and_then(|line| {
                let space = line.iter().position(|&b| b == b' ')?;
                (space >= 5 && line[..5].eq_ignore_ascii_case(b"HTTP/")).then(|| &line[space..])
            });
            if let Some(rest) = from_line {
                // PHP puts the line together in 1024 bytes
                // (`SAPI_CGI_MAX_HEADER_LENGTH`).
                let mut written_line = [b"Status:".as_slice(), rest].concat();
                written_line.truncate(1023);
                out.write_all(&[written_line.as_slice(), b"\r\n"].concat())?;
                status = blitz_runtime::convert::str_to_number(&rest[1..]).to_f64() as i64;
                written = true;
            } else if !head.lines.iter().any(|line| is_status(line)) {
                write!(out, "Status: {status} {}\r\n", reason(status))?;
                written = true;
            }
        }
        for line in head.lines.iter().filter(|line| !line.is_empty()) {
            if is_status(line) {
                if written {
                    continue;
                }
                written = true;
            } else if status == 304 && line.len() > 13 && line[..13].eq_ignore_ascii_case(b"Content-Type:") {
                continue;
            }
            out.write_all(line)?;
            out.write_all(b"\r\n")?;
        }
        out.write_all(b"\r\n")?;
        out.flush()
    }

    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(data)?;
        out.flush()
    }

    fn finish(&mut self, _ending: &Ending) {}
}

/// `HTTP_ACCEPT_LANGUAGE` back as "Accept-Language".
fn header_name(variable: &[u8]) -> Vec<u8> {
    let mut start = true;
    variable
        .iter()
        .map(|&b| {
            let out = match b {
                b'_' => b'-',
                _ if start => b.to_ascii_uppercase(),
                _ => b.to_ascii_lowercase(),
            };
            start = b == b'_';
            out
        })
        .collect()
}

fn request() -> Request {
    let server: Vec<(Vec<u8>, Vec<u8>)> =
        std::env::vars_os().map(|(k, v)| (k.into_vec(), v.into_vec())).collect();
    let value = |name: &str| server.iter().find(|(n, _)| n == name.as_bytes()).map(|(_, v)| v.clone());
    let content_length = value("CONTENT_LENGTH")
        .and_then(|v| String::from_utf8(v).ok())
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = Vec::new();
    // A body that falls short is what it is.
    let _ = io::stdin().lock().take(content_length as u64).read_to_end(&mut body);
    let headers = server
        .iter()
        .filter_map(|(name, v)| match name.as_slice() {
            b"CONTENT_TYPE" | b"CONTENT_LENGTH" => Some((header_name(name), v.clone())),
            name => name.strip_prefix(b"HTTP_").map(|rest| (header_name(rest), v.clone())),
        })
        .collect();
    let self_name = [value("SCRIPT_NAME").unwrap_or_default(), value("PATH_INFO").unwrap_or_default()].concat();
    let mut request = Request {
        method: value("REQUEST_METHOD").unwrap_or_default(),
        http11: value("SERVER_PROTOCOL").is_some_and(|v| v == b"HTTP/1.1"),
        query_string: value("QUERY_STRING").unwrap_or_default(),
        content_type: value("CONTENT_TYPE"),
        content_length,
        cookie: value("HTTP_COOKIE"),
        authorization: value("HTTP_AUTHORIZATION"),
        headers,
        server: Vec::new(),
        body,
    };
    request.server = server;
    request.server.push((b"PHP_SELF".to_vec(), self_name));
    request
}

/// Runs `script` for the request the environment describes.
pub fn cgi(ini: Vec<(String, Vec<u8>)>, script: Vec<u8>, quiet: bool) -> ExitCode {
    if !ini.iter().any(|(key, value)| key == "memory_limit" && value == b"-1") {
        blitz_interp::limits::watch_memory();
    }
    let interp = Interp::new(blitz_interp::Options { ini, args: vec![script.clone()], sapi: Sapi::Cgi });
    let request = request();
    let ran = interp.startup().and_then(|()| interp.begin_request(request, Box::new(Output { quiet })));
    let ran = ran.and_then(|()| {
        if interp.answered_no_input(&script)? {
            return Ok(());
        }
        interp.run_primary(&script, false).map(drop)
    });
    interp.end_request(ran, false);
    ExitCode::from(interp.exit_status.get() as u8)
}
