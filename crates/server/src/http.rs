//! Reading one HTTP/1.x request.
//
// How headers are kept follows `sapi/cli/php_cli_server.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Author: Moriyoshi Koizumi.

use std::io::{self, Read, Write};
use std::net::TcpStream;

/// The most the request line and the headers may take.
const MAX_HEAD: usize = 80 * 1024;

const METHODS: &[&str] = &[
    "DELETE", "GET", "HEAD", "POST", "PUT", "PATCH", "CONNECT", "OPTIONS", "TRACE", "COPY", "LOCK", "MKCOL", "MOVE",
    "MKCALENDAR", "PROPFIND", "PROPPATCH", "SEARCH", "UNLOCK", "REPORT", "MKACTIVITY", "CHECKOUT", "MERGE",
    "M-SEARCH", "NOTIFY", "SUBSCRIBE", "UNSUBSCRIBE", "PURGE", "QUERY",
];

pub struct Head {
    pub method: String,
    /// Path and query as sent.
    pub target: Vec<u8>,
    /// 0 for HTTP/1.0, 1 for HTTP/1.1.
    pub minor: u8,
    /// One per name whatever its case, in order: repeated ones are joined,
    /// but of `Set-Cookie` the last stands.
    pub headers: Vec<(Vec<u8>, Vec<u8>)>,
    /// One per spelling, as `getallheaders()` lists them: each with the value
    /// the header had when it was last so spelled.
    pub spelled: Vec<(Vec<u8>, Vec<u8>)>,
    pub body: Vec<u8>,
}

impl Head {
    pub fn header(&self, name: &str) -> Option<&[u8]> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name.as_bytes())).map(|(_, v)| v.as_slice())
    }

    pub fn known_method(&self) -> bool {
        METHODS.contains(&self.method.as_str())
    }
}

pub enum Fault {
    /// The client closed without sending anything.
    Silent,
    Io,
    Invalid(&'static str),
    /// The body is larger than `limit` allows; the head is there.
    TooLarge(Box<Head>),
}

impl From<io::Error> for Fault {
    fn from(_: io::Error) -> Fault {
        Fault::Io
    }
}

struct Reader<'a> {
    stream: &'a TcpStream,
    buffered: Vec<u8>,
}

impl Reader<'_> {
    fn fill(&mut self) -> Result<(), Fault> {
        let mut chunk = [0; 16 * 1024];
        let read = self.stream.read(&mut chunk)?;
        if read == 0 {
            return Err(if self.buffered.is_empty() { Fault::Silent } else { Fault::Invalid("Unexpected EOF") });
        }
        self.buffered.extend_from_slice(&chunk[..read]);
        Ok(())
    }

    fn line(&mut self) -> Result<Vec<u8>, Fault> {
        loop {
            if let Some(at) = self.buffered.iter().position(|&b| b == b'\n') {
                let mut line: Vec<u8> = self.buffered.drain(..=at).collect();
                line.pop();
                if line.ends_with(b"\r") {
                    line.pop();
                }
                return Ok(line);
            }
            if self.buffered.len() > MAX_HEAD {
                return Err(Fault::Invalid("Malformed HTTP request"));
            }
            self.fill()?;
        }
    }

    fn exactly(&mut self, length: usize, into: &mut Vec<u8>) -> Result<(), Fault> {
        while self.buffered.len() < length {
            self.fill()?;
        }
        into.extend(self.buffered.drain(..length));
        Ok(())
    }

    fn chunked(&mut self, limit: usize, body: &mut Vec<u8>) -> Result<bool, Fault> {
        const BAD: Fault = Fault::Invalid("Malformed HTTP request");
        loop {
            let line = self.line()?;
            let size = line.split(|&b| b == b';').next().unwrap_or_default().trim_ascii();
            let size = std::str::from_utf8(size).ok().and_then(|s| usize::from_str_radix(s, 16).ok()).ok_or(BAD)?;
            if size == 0 {
                // Trailers, up to an empty line.
                while !self.line()?.is_empty() {}
                return Ok(true);
            }
            if size > limit.saturating_sub(body.len()) {
                return Ok(false);
            }
            self.exactly(size, body)?;
            if !self.line()?.is_empty() {
                return Err(BAD);
            }
        }
    }
}

fn head_of(text: &[u8]) -> Result<Head, Fault> {
    let mut headers = [httparse::EMPTY_HEADER; 200];
    let mut request = httparse::Request::new(&mut headers);
    let complete = request.parse(text).is_ok_and(|status| status.is_complete());
    let (true, Some(method), Some(target), Some(minor)) = (complete, request.method, request.path, request.version) else {
        return Err(Fault::Invalid("Malformed HTTP request"));
    };
    // php_cli_server_client_save_header
    let mut joined: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    let mut spelled: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
    for header in request.headers.iter() {
        let name = header.name.as_bytes().to_vec();
        let mut value = header.value.to_vec();
        match joined.iter_mut().find(|(n, _)| n.eq_ignore_ascii_case(&name)) {
            Some(held) => {
                if !name.eq_ignore_ascii_case(b"set-cookie") {
                    value = [held.1.as_slice(), b", ", &value].concat();
                }
                held.1.clone_from(&value);
            }
            None => joined.push((name.clone(), value.clone())),
        }
        match spelled.iter_mut().find(|(n, _)| *n == name) {
            Some(held) => held.1 = value,
            None => spelled.push((name, value)),
        }
    }
    let target = target.as_bytes().to_vec();
    Ok(Head { method: method.to_string(), target, minor, headers: joined, spelled, body: Vec::new() })
}

/// Reads a whole request. `limit` is the largest body taken.
pub fn read(mut stream: &TcpStream, limit: usize) -> Result<Head, Fault> {
    let mut reader = Reader { stream, buffered: Vec::new() };
    let mut text = Vec::new();
    // A header line without a colon is, to PHP's parser, the start of the
    // name on the next line; at the end it is a header with no value.
    let mut unfinished = false;
    reader.fill()?;
    // TLS, or the older SSL: nothing to wait for the end of.
    if reader.buffered.first().is_some_and(|&b| b == 0x16 || b & 0x80 != 0) {
        return Err(Fault::Invalid("Unsupported SSL request"));
    }
    loop {
        let line = reader.line()?;
        // Empty lines before the request line are passed over.
        if line.is_empty() && text.is_empty() {
            continue;
        }
        if line.is_empty() {
            text.extend_from_slice(if unfinished { b":\r\n\r\n" } else { b"\r\n" });
            break;
        }
        unfinished = !text.is_empty() && !line.contains(&b':') && !line.starts_with(b" ") && !line.starts_with(b"\t");
        text.extend_from_slice(&line);
        if !unfinished {
            text.extend_from_slice(b"\r\n");
        }
        if text.len() > MAX_HEAD {
            return Err(Fault::Invalid("Malformed HTTP request"));
        }
    }
    let mut head = head_of(&text)?;
    let chunked = head.header("transfer-encoding").is_some_and(|v| v.to_ascii_lowercase().ends_with(b"chunked"));
    let length = match head.header("content-length") {
        Some(value) if !chunked => std::str::from_utf8(value.trim_ascii())
            .ok()
            .filter(|v| v.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|v| v.parse::<usize>().ok())
            .ok_or(Fault::Invalid("Invalid Content-Length"))?,
        _ => 0,
    };
    if length > limit {
        return Err(Fault::TooLarge(Box::new(head)));
    }
    let expects = head.header("expect").is_some_and(|v| v.eq_ignore_ascii_case(b"100-continue"));
    // Not for a body that has already all arrived.
    if expects && head.minor == 1 && (chunked || reader.buffered.len() < length) {
        let sent = stream.write_all(b"HTTP/1.1 100 Continue\r\n\r\n");
        sent.map_err(|_| Fault::Invalid("Failed to send 100 Continue"))?;
    }
    let mut body = Vec::new();
    if chunked {
        if !reader.chunked(limit, &mut body)? {
            return Err(Fault::TooLarge(Box::new(head)));
        }
    } else if length > 0 {
        reader.exactly(length, &mut body)?;
    }
    head.body = body;
    Ok(head)
}
