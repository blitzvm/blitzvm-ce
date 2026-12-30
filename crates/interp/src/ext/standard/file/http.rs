//! The `http://` and `https://` wrapper and `get_headers`. The stream it
//! gives is the connection itself, after the headers. Follows php-src 8.6
//! ext/standard/http_fopen_wrapper.c and url.c (BSD-3-Clause, The PHP Group
//! and Contributors). TLS is in tls.rs.

use super::context;
use super::filter;
use super::socket::Socket;
use super::stream::{Backend, Stream, Web};
use super::transport;
use crate::builtin::{Args, Table};
use crate::control::Result;
use super::uri_parser::UriParser;
use crate::ext::standard::strings::encoding::url;
use crate::ext::standard::strings::encoding::url_decode;
use crate::interp::Interp;
use blitz_runtime::convert::{to_bool, to_float, to_int};
use blitz_runtime::{Array, Value};
use std::cell::{Cell, RefCell};
use std::time::Duration;

/// The longest `Location` value that is followed.
const MAX_LOCATION: usize = 8182;
const MAX_REDIRECTS: i64 = 20;
/// The room PHP has for the status line.
const STATUS_LINE: usize = 126;

/// The header lines of the last request.
#[derive(Default)]
struct LastHeaders(RefCell<Option<Value>>);

/// Header lines that `$http_response_header` of the caller is still to get.
#[derive(Default)]
pub struct ResponseHeaderVariable {
    pub waiting: Cell<bool>,
    lines: RefCell<Option<Value>>,
}

impl ResponseHeaderVariable {
    pub fn take(&self) -> Option<Value> {
        self.waiting.set(false);
        self.lines.borrow_mut().take()
    }
}

pub fn register(table: &mut Table) {
    table.add("http_get_last_response_headers", get_last_headers);
    table.add("http_clear_last_response_headers", clear_last_headers);
    table.add("get_headers", get_headers);
}

/// Whether the wrapper opens `path`.
pub fn handles(path: &[u8]) -> bool {
    let starts = |prefix: &[u8]| path.get(..prefix.len()).is_some_and(|s| s.eq_ignore_ascii_case(prefix));
    starts(b"http://") || starts(b"https://")
}

/// The headers are gone before the streams are closed at the end of a script.
pub fn end_request(interp: &Interp) {
    interp.state::<LastHeaders>().0.replace(None);
}

fn get_last_headers(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let headers = interp.state::<LastHeaders>();
    let lines = headers.0.borrow().clone();
    Ok(lines.unwrap_or(Value::Null))
}

fn clear_last_headers(interp: &Interp, _args: &mut Args) -> Result<Value> {
    interp.state::<LastHeaders>().0.replace(None);
    Ok(Value::Null)
}

/// Why a stream could not be opened: what the wrapper logged, one a line.
type Errors = Vec<String>;

/// One request and its redirects.
struct Wrapper<'a> {
    interp: &'a Interp,
    function: &'a str,
    context: Value,
    /// The `http` group of the context.
    http: Array,
    only_headers: bool,
    errors: Errors,
    /// The header lines of all the answers.
    headers: Option<Array>,
    /// The sizes the answers that redirected gave.
    redirected_sizes: Vec<u64>,
}

/// What a redirect changes about the request that follows it.
#[derive(Clone, Copy, Default)]
struct Redirect {
    redirected: bool,
    keep_method: bool,
    strip_auth: bool,
}

/// What the header lines of one answer say.
#[derive(Default)]
struct Answer {
    location: Option<Vec<u8>>,
    follow: bool,
    chunked: bool,
    size: u64,
}

struct Address {
    tls: bool,
    scheme: Vec<u8>,
    host: Vec<u8>,
    port: u16,
    user: Option<Vec<u8>>,
    pass: Option<Vec<u8>>,
    path: Option<Vec<u8>>,
    query: Option<Vec<u8>>,
}

impl Address {
    /// `None` for what is no http address.
    fn of((url, port_too_large): (url::Url, bool)) -> Option<Address> {
        if port_too_large {
            return None;
        }
        let scheme = url.scheme?;
        let tls = scheme.eq_ignore_ascii_case(b"https");
        if !tls && !scheme.eq_ignore_ascii_case(b"http") {
            return None;
        }
        Some(Address {
            tls,
            scheme,
            host: url.host?,
            port: url.port.filter(|&port| port != 0).unwrap_or(if tls { 443 } else { 80 }),
            user: url.user,
            pass: url.pass,
            path: url.path,
            query: url.query,
        })
    }

    fn usual_port(&self) -> bool {
        self.port == if self.tls { 443 } else { 80 }
    }
}

/// The line after the one at the start of `text`.
fn line_length(text: &[u8]) -> usize {
    let mut end = text.iter().position(|&b| b == b'\r' || b == b'\n').unwrap_or(text.len());
    if text.get(end) == Some(&b'\r') {
        end += 1;
    }
    if text.get(end) == Some(&b'\n') {
        end += 1;
    }
    end
}

/// Where the line of this header starts, if the line is one.
fn names(line: &[u8], name: &str) -> bool {
    line.len() > name.len()
        && line[..name.len()].eq_ignore_ascii_case(name.as_bytes())
        && line[name.len()..].iter().find(|&&b| b != b' ' && b != b'\t') == Some(&b':')
}

/// Removes every line of a header, with the folded lines that go on with it.
fn strip_header(headers: &mut Vec<u8>, name: &str) {
    let mut at = 0;
    while at < headers.len() {
        let mut next = at + line_length(&headers[at..]);
        if !names(&headers[at..], name) {
            at = next;
            continue;
        }
        while matches!(headers.get(next), Some(b' ' | b'\t')) {
            next += line_length(&headers[next..]);
        }
        let mut start = at;
        if next == headers.len() {
            // The line break in front would end the header block early.
            while start > 0 && matches!(headers[start - 1], b'\r' | b'\n') {
                start -= 1;
            }
        }
        headers.drain(start..next);
        at = start;
    }
}

/// Whether a line of the lowercased headers starts with `name`.
fn has_header(headers: &[u8], name: &str) -> bool {
    headers
        .windows(name.len())
        .enumerate()
        .any(|(at, window)| window == name.as_bytes() && (at == 0 || headers[..at].ends_with(b"\r\n")))
}

fn trim_block(text: &[u8]) -> &[u8] {
    let blank = |b: &u8| matches!(b, b' ' | b'\n' | b'\r' | b'\t' | 0x0b | 0);
    let start = text.iter().position(|b| !blank(b)).unwrap_or(text.len());
    let end = text.iter().rposition(|b| !blank(b)).map_or(start, |at| at + 1);
    &text[start..end]
}

/// The `Proxy-Authorization` line of a header block.
fn proxy_authorization(block: &[u8]) -> Option<&[u8]> {
    block.split(|&b| b == b'\r' || b == b'\n').map(|line| line.trim_ascii_start()).find(|line| {
        line.get(..20).is_some_and(|start| start.eq_ignore_ascii_case(b"proxy-authorization:"))
    })
}

fn base64(data: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let mut group = [0u8; 4];
        group[1..1 + chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes(group);
        for i in 0..4 {
            let digit = DIGITS[(bits >> (18 - 6 * i) & 63) as usize];
            out.push(if i <= chunk.len() { char::from(digit) } else { '=' });
        }
    }
    out
}

/// The status code after "HTTP/1.x ", as `atoi` reads it.
fn status_code(line: &[u8]) -> u32 {
    if line.len() <= 9 {
        return 0;
    }
    let digits = line[9..].trim_ascii_start();
    let digits = digits.iter().take_while(|b| b.is_ascii_digit());
    digits.fold(0, |n: u32, &d| n.saturating_mul(10).saturating_add(u32::from(d - b'0')))
}

/// Takes the line break and the spaces off the end; whether there were spaces.
fn trim_line(line: &mut Vec<u8>) -> bool {
    while matches!(line.last(), Some(b'\r' | b'\n')) {
        line.pop();
    }
    let spaced = matches!(line.last(), Some(b' ' | b'\t'));
    while matches!(line.last(), Some(b' ' | b'\t')) {
        line.pop();
    }
    spaced
}

fn read_line(socket: &mut Socket, limit: usize, eof: &mut bool) -> Option<Vec<u8>> {
    if *eof && socket.buffer.is_empty() {
        return None;
    }
    socket.read_line(limit, super::stream::CHUNK, eof)
}

impl Wrapper<'_> {
    fn option(&self, name: &str) -> Option<Value> {
        self.http.get_str(name)
    }

    fn ini(&self, name: &str) -> Vec<u8> {
        self.interp.ini.get(name).map(|value| value.to_vec()).unwrap_or_default()
    }

    fn warning(&self, message: &str) -> Result<()> {
        self.interp.warning(format!("{}(): {message}", self.function))
    }

    fn notify(&self, code: i64, severity: i64, message: Option<&[u8]>, status: u32) -> Result<()> {
        context::notify(self.interp, &self.context, code, severity, message, i64::from(status), 0, 0)
    }

    fn fail<T>(&mut self, why: impl Into<String>) -> Result<Option<T>> {
        self.errors.push(why.into());
        Ok(None)
    }

    /// The value of a header that must be one line.
    fn header_line(&self, out: &mut Vec<u8>, name: &str, value: &[u8]) -> Result<()> {
        let end = value.iter().position(|&b| b == b'\r' || b == b'\n');
        out.extend_from_slice(format!("{name}: ").as_bytes());
        out.extend_from_slice(&value[..end.unwrap_or(value.len())]);
        out.extend_from_slice(b"\r\n");
        if end.is_some() {
            self.warning(&format!("Header {name} value contains newline characters and has been truncated"))?;
        }
        Ok(())
    }

    /// The `header` option as one block without blank ends.
    fn user_headers(&self) -> Result<Vec<u8>> {
        let block = match self.option("header") {
            Some(Value::Array(lines)) => {
                let mut block = Vec::new();
                for line in lines.values() {
                    if let Value::String(line) = line {
                        block.extend_from_slice(&line);
                        block.extend_from_slice(b"\r\n");
                    }
                }
                block
            }
            Some(Value::String(block)) => block.to_vec(),
            _ => Vec::new(),
        };
        Ok(trim_block(&block).to_vec())
    }

    fn request(&mut self, path: &[u8], url: &Address, proxy: bool, how: Redirect) -> Result<Vec<u8>> {
        let full_uri = self.option("request_fulluri").is_some_and(|v| to_bool(&v));
        let keeps_body = !how.redirected || how.keep_method;
        let mut out = match self.option("method") {
            Some(Value::String(method))
                if !method.is_empty() && (keeps_body || &method[..] == b"GET" || &method[..] == b"HEAD") =>
            {
                method.to_vec()
            }
            _ => b"GET".to_vec(),
        };
        out.push(b' ');
        if full_uri {
            out.extend_from_slice(path);
        } else {
            out.extend_from_slice(url.path.as_deref().filter(|p| !p.is_empty()).unwrap_or(b"/"));
            if let Some(query) = &url.query {
                out.push(b'?');
                out.extend_from_slice(query);
            }
        }
        match self.option("protocol_version") {
            Some(version) => out.extend_from_slice(format!(" HTTP/{:.1}\r\n", to_float(&version)).as_bytes()),
            None => out.extend_from_slice(b" HTTP/1.1\r\n"),
        }

        let mut user = self.user_headers()?;
        // The body and what describes it are left behind by a redirect.
        if how.redirected && !how.keep_method {
            strip_header(&mut user, "content-length");
            strip_header(&mut user, "content-type");
        }
        if how.strip_auth {
            strip_header(&mut user, "authorization");
            strip_header(&mut user, "cookie");
            if !proxy {
                strip_header(&mut user, "proxy-authorization");
            }
        }
        let lower = user.to_ascii_lowercase();
        let given = |name: &str| has_header(&lower, name);
        // The proxy has had its password from CONNECT.
        if proxy && url.tls {
            strip_header(&mut user, "proxy-authorization");
        }

        if !given("authorization:")
            && let Some(name) = &url.user
        {
            let mut login = url_decode(name, false);
            login.push(b':');
            if let Some(password) = &url.pass {
                login.extend(url_decode(password, false));
            }
            out.extend_from_slice(format!("Authorization: Basic {}\r\n", base64(&login)).as_bytes());
            self.notify(context::AUTH_REQUIRED, context::INFO, None, 0)?;
        }
        let from = self.ini("from");
        if !given("from:") && !from.is_empty() {
            self.header_line(&mut out, "From", &from)?;
        }
        if !given("host:") {
            out.extend_from_slice(b"Host: ");
            out.extend_from_slice(&url.host);
            if !url.usual_port() {
                out.extend_from_slice(format!(":{}", url.port).as_bytes());
            }
            out.extend_from_slice(b"\r\n");
        }
        if !given("connection:") {
            out.extend_from_slice(b"Connection: close\r\n");
        }
        let agent = match self.option("user_agent") {
            Some(Value::String(agent)) => agent.to_vec(),
            _ => self.ini("user_agent"),
        };
        if !given("user-agent:") && !agent.is_empty() {
            self.header_line(&mut out, "User-Agent", &agent)?;
        }

        let content = match self.option("content") {
            Some(Value::String(content)) if keeps_body && !content.is_empty() => Some(content),
            _ => None,
        };
        let mut sized = given("content-length:");
        if !user.is_empty() {
            // Some servers want the length in front of the type, which may be
            // among the user's headers.
            if !sized && let Some(content) = &content {
                out.extend_from_slice(format!("Content-Length: {}\r\n", content.len()).as_bytes());
                sized = true;
            }
            out.extend_from_slice(&user);
            out.extend_from_slice(b"\r\n");
        }
        match content {
            Some(content) => {
                if !sized {
                    out.extend_from_slice(format!("Content-Length: {}\r\n", content.len()).as_bytes());
                }
                if !given("content-type:") {
                    out.extend_from_slice(b"Content-Type: application/x-www-form-urlencoded\r\n");
                    self.errors.push("Content-type not specified assuming application/x-www-form-urlencoded".into());
                }
                out.extend_from_slice(b"\r\n");
                out.extend_from_slice(&content);
            }
            None => out.extend_from_slice(b"\r\n"),
        }
        Ok(out)
    }

    /// Asks a proxy to pass the connection on, then speaks TLS through it.
    fn tunnel(&mut self, socket: &mut Socket, url: &Address) -> Result<bool> {
        let mut head = b"CONNECT ".to_vec();
        head.extend_from_slice(&url.host);
        head.extend_from_slice(format!(":{} HTTP/1.0\r\n", url.port).as_bytes());
        let authorization = match self.option("header") {
            Some(Value::Array(lines)) => lines.values().find_map(|line| match line {
                Value::String(line) => proxy_authorization(&line).map(<[u8]>::to_vec),
                _ => None,
            }),
            Some(Value::String(block)) => proxy_authorization(&block).map(<[u8]>::to_vec),
            _ => None,
        };
        if let Some(line) = authorization {
            head.extend_from_slice(&line);
            head.extend_from_slice(b"\r\n");
        }
        head.extend_from_slice(b"\r\n");
        if socket.write(&head).is_err() {
            self.errors.push("Cannot connect to HTTPS server through proxy".into());
            return Ok(false);
        }
        let mut eof = false;
        while let Some(line) = read_line(socket, 1023, &mut eof) {
            if matches!(line.first(), Some(b'\r' | b'\n' | 0)) {
                break;
            }
        }
        if !transport::encrypt(self.interp, self.function, socket, &url.host)? {
            self.errors.push("Cannot connect to HTTPS server through proxy".into());
            return Ok(false);
        }
        Ok(true)
    }

    fn connect(&mut self, url: &Address, proxy: Option<&[u8]>) -> Result<Option<Socket>> {
        let timeout = match self.option("timeout") {
            Some(value) => to_float(&value),
            None => to_float(&Value::str(self.ini("default_socket_timeout"))),
        };
        let limit = u64::MAX as f64 / 1_000_000.0;
        if timeout > limit {
            return self.fail(format!("timeout must be lower than {}", limit as u64));
        }
        let timeout = Duration::try_from_secs_f64(timeout).ok();
        let name = match proxy {
            Some(proxy) => proxy.to_vec(),
            None => {
                let scheme: &[u8] = if url.tls { b"ssl://" } else { b"tcp://" };
                [scheme, &url.host, format!(":{}", url.port).as_bytes()].concat()
            }
        };
        let made = transport::connect(self.interp, self.function, &name, timeout, self.context.clone())?;
        let mut socket = match made {
            Ok(socket) => socket,
            Err(why) => {
                if !why.is_empty() {
                    self.errors.push(why);
                }
                return Ok(None);
            }
        };
        socket.timeout = timeout;
        if proxy.is_some() && url.tls && !self.tunnel(&mut socket, url)? {
            return Ok(None);
        }
        Ok(Some(socket))
    }

    /// Takes in one whole header line. `false` for an answer that is no HTTP.
    fn header(&mut self, line: Vec<u8>, status: u32, answer: &mut Answer) -> Result<bool> {
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            self.errors.push("HTTP invalid response format (no colon in header line)!".into());
            return Ok(false);
        };
        if line.iter().take(colon).skip(1).any(|&b| b == b' ' || b == b'\t') {
            self.errors.push("HTTP invalid response format (space in header name)!".into());
            return Ok(false);
        }
        let value = line[colon + 1..].trim_ascii_start().to_vec();
        let name = line[..colon].to_ascii_lowercase();
        match name.as_slice() {
            b"location" => {
                answer.follow = match self.option("follow_location") {
                    Some(follow) => to_bool(&follow),
                    None => matches!(status, 300..=303 | 307 | 308),
                };
                if value.len() > MAX_LOCATION {
                    self.errors.push(format!("HTTP Location header size is over the limit of {MAX_LOCATION} bytes"));
                    return Ok(false);
                }
                answer.location = Some(value);
            }
            b"content-type" => self.notify(context::MIME_TYPE_IS, context::INFO, Some(&value), 0)?,
            b"content-length" => {
                let digits = !value.is_empty() && value.iter().all(u8::is_ascii_digit);
                if digits {
                    let size = std::str::from_utf8(&value).ok().and_then(|v| v.parse::<i64>().ok()).unwrap_or(i64::MAX);
                    answer.size = size as u64;
                    let code = context::FILE_SIZE_IS;
                    context::notify(self.interp, &self.context, code, context::INFO, Some(&line), 0, 0, answer.size)?;
                }
            }
            b"transfer-encoding" if value.get(..7).is_some_and(|v| v.eq_ignore_ascii_case(b"chunked")) => {
                let decode = self.option("auto_decode").is_none_or(|v| to_bool(&v));
                if !self.only_headers && decode {
                    answer.chunked = true;
                    return Ok(true);
                }
            }
            _ => {}
        }
        self.headers.get_or_insert_default().push(Value::str(line));
        Ok(true)
    }

    /// Reads the header lines after the status line.
    fn headers(&mut self, socket: &mut Socket, eof: &mut bool, status: u32) -> Result<Option<Answer>> {
        let mut answer = Answer { follow: true, ..Answer::default() };
        let mut last: Option<Vec<u8>> = None;
        while let Some(mut line) = read_line(socket, usize::MAX, eof) {
            let end = match line.first() {
                Some(b'\r') => {
                    if line.get(1) != Some(&b'\n') {
                        return self.fail("HTTP invalid header name (cannot start with CR character)!");
                    }
                    true
                }
                Some(b'\n') => true,
                _ => false,
            };
            if let Some(mut whole) = last.take() {
                if !end {
                    let spaced = trim_line(&mut line);
                    if spaced && line.is_empty() {
                        last = Some(whole);
                        continue;
                    }
                    // A folded line goes on with the one before.
                    if matches!(line.first(), Some(b' ' | b'\t')) {
                        whole.push(b' ');
                        whole.extend_from_slice(line.trim_ascii_start());
                        last = Some(whole);
                        continue;
                    }
                }
                if !self.header(whole, status, &mut answer)? {
                    return Ok(None);
                }
            } else if !end {
                if matches!(line.first(), Some(b' ' | b'\t')) {
                    return self.fail("HTTP invalid response format (folding header at the start)!");
                }
                trim_line(&mut line);
            }
            if end {
                break;
            }
            last = Some(line);
        }
        // A server that closes early still has its last line read, whatever
        // is wrong with it.
        if let Some(line) = last {
            self.header(line, status, &mut answer)?;
        }
        Ok(Some(answer))
    }

    /// The address a `Location` header leads to.
    fn target(url: &Address, location: Vec<u8>) -> Vec<u8> {
        let whole = [&b"http://"[..], b"https://", b"ftp://", b"ftps://"]
            .iter()
            .any(|scheme| location.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme)));
        if location.len() >= 8 && whole {
            return location;
        }
        let path = if location.first() == Some(&b'/') {
            location
        } else {
            // The directory of the current path, unless it is the root.
            let base = url.path.as_deref().filter(|_| location.len() > 1).unwrap_or_default();
            match base.iter().rposition(|&b| b == b'/') {
                // PHP puts a second slash after a directory below the root.
                Some(last) if last > 0 => [&base[..=last], b"/", &location].concat(),
                _ => [&b"/"[..], &location].concat(),
            }
        };
        let port = if url.usual_port() { String::new() } else { format!(":{}", url.port) };
        [&url.scheme, &b"://"[..], &url.host, port.as_bytes(), &path].concat()
    }

    /// Asks for `path` and whatever it redirects to.
    fn open(&mut self, path: &[u8]) -> Result<Option<Stream>> {
        let mut path = path.to_vec();
        let mut left = MAX_REDIRECTS;
        let mut how = Redirect::default();
        loop {
            if left < 1 {
                return self.fail("Redirection limit reached, aborting");
            }
            let option = self.option("uri_parser_class");
            let Some(parser) = UriParser::named(option.as_ref()) else {
                let message = format!(
                    "{}(): Provided stream context has invalid value for the \"uri_parser_class\" option",
                    self.function
                );
                return Err(self.interp.value_error(message));
            };
            let Some(url) = parser.parse(self.interp, &path)?.and_then(Address::of) else {
                return Ok(None);
            };
            let proxy = match self.option("proxy") {
                Some(Value::String(proxy)) if !proxy.is_empty() => Some(proxy.to_vec()),
                _ => None,
            };
            if self.option("request_fulluri").is_some_and(|v| to_bool(&v))
                && path.iter().any(|&b| b == b'\r' || b == b'\n')
            {
                return self.fail("HTTP wrapper full URI path does not allow CR or LF characters");
            }
            let Some(mut socket) = self.connect(&url, proxy.as_deref())? else {
                return Ok(None);
            };
            self.notify(context::CONNECT, context::INFO, None, 0)?;
            if !how.redirected && let Some(max) = self.option("max_redirects") {
                left = to_int(&max);
            }
            let request = self.request(&path, &url, proxy.is_some(), how)?;
            let _ = socket.write(&request);
            self.headers.get_or_insert_default();

            let mut eof = false;
            let Some(mut line) = read_line(&mut socket, STATUS_LINE, &mut eof) else {
                return self.fail("HTTP request failed!");
            };
            let mut status = status_code(&line);
            let ignore_errors = self.option("ignore_errors").is_some_and(|v| to_bool(&v));
            // An informational answer is followed by the real one.
            if (100..200).contains(&status) && status != 101 {
                while let Some(next) = read_line(&mut socket, STATUS_LINE, &mut eof) {
                    line = next;
                    if line.get(..6).is_some_and(|start| start.eq_ignore_ascii_case(b"HTTP/1")) {
                        break;
                    }
                }
                status = status_code(&line);
            }
            let ok = self.only_headers || ignore_errors || (200..400).contains(&status);
            if !(200..400).contains(&status) {
                let code = if status == 403 { context::AUTH_RESULT } else { context::FAILURE };
                self.notify(code, context::ERROR, Some(&line), status)?;
            }
            let shown = String::from_utf8_lossy(&line).into_owned();
            if line.ends_with(b"\n") {
                line.pop();
                if line.ends_with(b"\r") {
                    line.pop();
                }
            } else {
                // The rest of a long status line is thrown away.
                read_line(&mut socket, usize::MAX, &mut eof);
            }
            self.headers.get_or_insert_default().push(Value::str(line));

            let Some(answer) = self.headers(&mut socket, &mut eof, status)? else {
                return Ok(None);
            };
            let redirects = answer.location.is_some() && answer.follow;
            let last = !answer.follow || ((self.only_headers || ignore_errors) && left <= 1);
            if (!ok || redirects) && !last {
                let Some(location) = answer.location else {
                    return self.fail(format!("HTTP request failed! {shown}"));
                };
                self.notify(context::REDIRECTED, context::INFO, Some(&location), 0)?;
                drop(socket);
                let next = Self::target(&url, location);
                let Some(new) = parser.parse(self.interp, &next)?.and_then(Address::of) else {
                    let next = String::from_utf8_lossy(&next);
                    return self.fail(format!("Invalid redirect URL! {next}"));
                };
                let control = [&new.user, &new.pass, &new.path]
                    .into_iter()
                    .flatten()
                    .any(|part| url_decode(part, false).iter().any(u8::is_ascii_control));
                if control {
                    let next = String::from_utf8_lossy(&next);
                    return self.fail(format!("Invalid redirect URL! {next}"));
                }
                // Another server is told no secrets.
                let same = new.tls == url.tls && new.port == url.port && new.host.eq_ignore_ascii_case(&url.host);
                how = Redirect {
                    redirected: true,
                    keep_method: matches!(status, 307 | 308),
                    strip_auth: how.strip_auth || !same,
                };
                left -= 1;
                self.redirected_sizes.push(answer.size);
                path = next;
                continue;
            }
            return self.stream(socket, eof, answer).map(Some);
        }
    }

    /// The stream of the body of an answer.
    fn stream(&mut self, socket: Socket, eof: bool, answer: Answer) -> Result<Stream> {
        let ahead = socket.buffer.len() as u64;
        let web = Web {
            headers: self.headers.clone().unwrap_or_default(),
            context: self.context.clone(),
            received: socket.received,
            chunked: answer.chunked,
            completed: false,
        };
        let mut stream = Stream::new(Backend::Socket(Box::new(socket)), "rb", b"");
        stream.eof = eof && ahead == 0;
        stream.web = Some(web);
        if answer.chunked
            && let Some(dechunk) = filter::create(self.interp, self.function, b"dechunk", &Value::Null)?
        {
            stream.filters.read.push(dechunk);
        }
        // PHP counts again at every level of a redirect.
        let levels = self.redirected_sizes.iter().rev().copied();
        for size in std::iter::once(answer.size).chain(levels) {
            context::start_progress(self.interp, &self.context, size)?;
            if ahead > 0 {
                context::add_progress(self.interp, &self.context, ahead)?;
            }
        }
        Ok(stream)
    }
}

/// Fetches `path`; `Err` says why the stream cannot be opened.
pub fn open(
    interp: &Interp,
    function: &str,
    path: &[u8],
    context: &Value,
    only_headers: bool,
) -> Result<std::result::Result<Stream, String>> {
    let context = context::or_default(interp, context);
    let http = context::group(&context, "http");
    let mut wrapper = Wrapper { interp, function, context, http, only_headers, errors: Vec::new(), headers: None, redirected_sizes: Vec::new() };
    let found = wrapper.open(path)?;
    // Set after the request: one made from a notification has its own.
    let lines = wrapper.headers.map(Value::array);
    interp.state::<LastHeaders>().0.replace(lines.clone());
    if let Some(lines) = lines {
        let variable = interp.state::<ResponseHeaderVariable>();
        variable.lines.replace(Some(lines));
        variable.waiting.set(true);
    }
    Ok(match found {
        Some(mut stream) => {
            stream.uri = path.to_vec();
            Ok(stream)
        }
        None if wrapper.errors.is_empty() => Err("operation failed".to_string()),
        None => Err(wrapper.errors.join("\n")),
    })
}

fn get_headers(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0).to_vec();
    if path.contains(&0) {
        return Err(interp.type_error("get_headers(): Argument #1 ($url) must not contain any null bytes"));
    }
    let associative = args.len() > 1 && args.values.get(1).is_some_and(to_bool);
    let context = args.values.get(2).cloned().unwrap_or(Value::Null);
    if !handles(&path) {
        let other_url = path.starts_with(b"data:") || path.starts_with(b"ftp://") || path.starts_with(b"ftps://");
        if !other_url {
            interp.warning("get_headers(): This function may only be used against URLs")?;
        }
        return Ok(Value::Bool(false));
    }
    let stream = match open(interp, "get_headers", &path, &context, true)? {
        Ok(stream) => stream,
        Err(why) => {
            interp.warning(format!("get_headers(): Failed to open stream: {why}"))?;
            return Ok(Value::Bool(false));
        }
    };
    let Some(web) = &stream.web else {
        return Ok(Value::Bool(false));
    };
    if !associative {
        return Ok(Value::array(web.headers.clone()));
    }
    let mut out = Array::new();
    for line in web.headers.values() {
        let Value::String(line) = line else { continue };
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            out.push(Value::String(line));
            continue;
        };
        let name = &line[..colon];
        let value = Value::str(line[colon + 1..].trim_ascii_start().to_vec());
        let key = blitz_runtime::Key::from_bytes(name);
        let joined = match out.get(&key) {
            None => value,
            Some(before) => {
                let mut all = match before {
                    Value::Array(all) => (*all).clone(),
                    one => Array::from_values([one].into_iter()),
                };
                all.push(value);
                Value::array(all)
            }
        };
        out.set(key, joined);
    }
    Ok(Value::array(out))
}
