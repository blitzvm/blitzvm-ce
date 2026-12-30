//! The HTTP exchange of `SoapClient::__doRequest()`, over a socket stream.
//!
//! A close port of php-src ext/soap/php_http.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::client::{fault, get, set, text};
use crate::control::Result;
use crate::ext::mbstring::base64_encode;
use crate::ext::standard::file::{client_stream, context_option, context_or_default, set_context_option};
use crate::interp::Interp;
use blitz_runtime::convert::to_int;
use blitz_runtime::{Array, Key, Object, Value};
use std::time::Duration;

const SOAP_1_2: i64 = 2;
const COMPRESSION_ACCEPT: i64 = 0x20;
const COMPRESSION_DEFLATE: i64 = 0x10;
const FUNCTION: &str = "SoapClient::__doRequest";

pub struct Request {
    pub body: Vec<u8>,
    pub location: Vec<u8>,
    pub action: Vec<u8>,
    pub version: i64,
    pub one_way: bool,
}

fn call(interp: &Interp, function: &str, args: Vec<Value>) -> Result<Value> {
    interp.call_value(&Value::from(function), args)
}

fn bytes(value: Value) -> Option<Vec<u8>> {
    match value {
        Value::String(text) => Some(text.to_vec()),
        _ => None,
    }
}

/// The parts of a URL the exchange needs.
struct Url {
    scheme: Vec<u8>,
    host: Vec<u8>,
    port: i64,
    path: Option<Vec<u8>>,
    query: Option<Vec<u8>>,
    fragment: Option<Vec<u8>>,
}

impl Url {
    fn parse(interp: &Interp, url: &[u8]) -> Result<Url> {
        let parts = match call(interp, "parse_url", vec![Value::str(url.to_vec())])? {
            Value::Array(parts) => (*parts).clone(),
            _ => Array::new(),
        };
        let part = |name: &str| parts.get(&Key::from(name)).and_then(bytes);
        Ok(Url {
            scheme: part("scheme").unwrap_or_default(),
            host: part("host").unwrap_or_default(),
            port: parts.get(&Key::from("port")).map_or(0, |port| to_int(&port)),
            path: part("path"),
            query: part("query"),
            fragment: part("fragment"),
        })
    }

    fn tls(&self) -> bool {
        self.scheme == b"https"
    }

    fn default_port(&self) -> i64 {
        if self.tls() {
            443
        } else {
            80
        }
    }

    fn path(&self) -> &[u8] {
        self.path.as_deref().unwrap_or(b"/")
    }

    /// The path, query and fragment, as the request line has them.
    fn target(&self) -> Vec<u8> {
        let mut target = self.path().to_vec();
        for (mark, part) in [(b'?', &self.query), (b'#', &self.fragment)] {
            if let Some(part) = part {
                target.push(mark);
                target.extend_from_slice(part);
            }
        }
        target
    }

    /// Where a redirection to `location` leads from here.
    fn redirected(&self, interp: &Interp, location: &[u8]) -> Result<Url> {
        let mut url = Url::parse(interp, location)?;
        if url.scheme.is_empty()
            && let Some(path) = url.path.clone()
        {
            url.scheme = self.scheme.clone();
            if url.host.is_empty() {
                url.host = self.host.clone();
                url.port = self.port;
            }
            if !path.starts_with(b"/") {
                let base = self.path();
                let end = base.iter().rposition(|&b| b == b'/').map_or(0, |at| at + 1);
                url.path = Some([&base[..end], &path].concat());
            }
        }
        Ok(url)
    }
}

/// A header value, cut at a line break.
fn push_value(interp: &Interp, head: &mut Vec<u8>, value: &[u8], name: &str) -> Result<()> {
    let end = value.iter().position(|&b| b == b'\r' || b == b'\n').unwrap_or(value.len());
    head.extend_from_slice(&value[..end]);
    if end < value.len() {
        interp.warning(format!("{FUNCTION}(): Header {name} value contains newline characters and has been truncated"))?;
    }
    Ok(())
}

fn push_basic(head: &mut Vec<u8>, header: &str, login: &[u8], password: &[u8]) {
    let encoded = base64_encode(&[login, b":", password].concat());
    head.extend_from_slice(header.as_bytes());
    head.extend_from_slice(b": Basic ");
    head.extend_from_slice(&encoded);
    head.extend_from_slice(b"\r\n");
}

fn md5(interp: &Interp, parts: &[&[u8]]) -> Result<Vec<u8>> {
    let hash = call(interp, "md5", vec![Value::str(parts.concat())])?;
    Ok(bytes(hash).unwrap_or_default())
}

/// The `Authorization` of HTTP digest authentication, from the challenge kept
/// in `digest`.
fn push_digest(interp: &Interp, client: &Object, head: &mut Vec<u8>, url: &Url, digest: &Array) -> Result<()> {
    let login = text(client, "_login").unwrap_or_default();
    let password = text(client, "_password").unwrap_or_default();
    let field = |name: &str| digest.get(&Key::from(name)).and_then(bytes);
    let random = call(interp, "random_bytes", vec![Value::Int(16)])?;
    let cnonce = bytes(call(interp, "bin2hex", vec![random])?).unwrap_or_default();
    let cnonce = &cnonce[..8.min(cnonce.len())];
    let count = digest.get(&Key::from("nc")).map_or(1, |count| to_int(&count) + 1);
    let mut kept = digest.clone();
    kept.set(Key::from("nc"), Value::Int(count));
    set(client, "_digest", Value::array(kept));
    let nc = format!("{count:08}").into_bytes();
    let realm = field("realm");
    let nonce = field("nonce");
    let algorithm = field("algorithm");
    let opaque = field("opaque");
    let protected = field("qop").is_some();
    let given_nonce = nonce.as_deref().unwrap_or_default();
    let mut secret = md5(interp, &[&login, b":", realm.as_deref().unwrap_or_default(), b":", &password])?;
    if algorithm.as_ref().is_some_and(|algorithm| algorithm.eq_ignore_ascii_case(b"md5-sess")) {
        secret = md5(interp, &[&secret, b":", given_nonce, b":", cnonce])?;
    }
    let mut uri = url.path().to_vec();
    if let Some(query) = &url.query {
        uri.push(b'?');
        uri.extend_from_slice(query);
    }
    let request = md5(interp, &[b"POST:", &uri])?;
    let middle = match protected {
        true => [nc.as_slice(), b":", cnonce, b":auth:"].concat(),
        false => Vec::new(),
    };
    let response = md5(interp, &[&secret, b":", given_nonce, b":", &middle, &request])?;
    let mut field = |name: &str, value: &[u8]| {
        head.extend_from_slice(name.as_bytes());
        head.extend_from_slice(value);
    };
    field("Authorization: Digest username=\"", &login);
    if let Some(realm) = &realm {
        field("\", realm=\"", realm);
    }
    if let Some(nonce) = &nonce {
        field("\", nonce=\"", nonce);
    }
    field("\", uri=\"", &url.target());
    if protected {
        field("\", qop=auth, nc=", &nc);
        field(", cnonce=\"", cnonce);
    }
    field("\", response=\"", &response);
    if let Some(opaque) = &opaque {
        field("\", opaque=\"", opaque);
    }
    if let Some(algorithm) = &algorithm {
        field("\", algorithm=\"", algorithm);
    }
    field("\"\r\n", b"");
    Ok(())
}

/// The fields of a `Digest` challenge.
fn challenge(text: &[u8]) -> Array {
    let mut digest = Array::new();
    let mut rest = text;
    loop {
        rest = rest.trim_ascii_start();
        let Some(equals) = rest.iter().position(|&b| b == b'=') else { return digest };
        let name = &rest[..equals];
        rest = &rest[equals + 1..];
        let quoted = rest.first() == Some(&b'"');
        if quoted {
            rest = &rest[1..];
        }
        let end = rest.iter().position(|&b| if quoted { b == b'"' } else { b == b' ' || b == b',' });
        let end = end.unwrap_or(rest.len());
        digest.set(Key::from_bytes(name), Value::str(rest[..end].to_vec()));
        rest = &rest[end..];
        rest = match rest.iter().position(|&b| b == b',') {
            Some(comma) => &rest[comma + 1..],
            None => &[],
        };
    }
}

/// The `Cookie` header of the cookies that apply to `url`.
fn push_cookies(interp: &Interp, head: &mut Vec<u8>, url: &Url, cookies: &Array) -> Result<()> {
    head.extend_from_slice(b"Cookie: ");
    let mut first = true;
    for (key, data) in cookies.pairs() {
        let (Key::Str(name), Value::Array(data)) = (key, data) else { continue };
        let entry = |index: i64| data.get(&Key::Int(index));
        let Some(Value::String(value)) = entry(0) else { continue };
        let path_fits = match entry(1) {
            Some(Value::String(path)) => url.path().starts_with(&path),
            _ => true,
        };
        let domain_fits = match entry(2) {
            Some(Value::String(domain)) if domain.starts_with(b".") => url.host.ends_with(&domain),
            Some(Value::String(domain)) => url.host == domain.as_slice(),
            _ => true,
        };
        if path_fits && domain_fits && (url.tls() || entry(3).is_none()) {
            if !first {
                head.extend_from_slice(b"; ");
            }
            first = false;
            push_value(interp, head, &name, "Cookie")?;
            head.push(b'=');
            push_value(interp, head, &value, "Cookie")?;
        }
    }
    head.extend_from_slice(b"\r\n");
    Ok(())
}

/// The lines of the context's `header` option, without those written already.
fn push_context_headers(head: &mut Vec<u8>, context: &Value, written: &[&str]) {
    let lines: Vec<Vec<u8>> = match context_option(context, "http", "header") {
        Some(Value::Array(lines)) => lines.values().filter_map(bytes).collect(),
        Some(value) => bytes(value).into_iter().collect(),
        None => Vec::new(),
    };
    let own = ["host", "connection", "user-agent", "content-length", "content-type"];
    for line in lines.iter().flat_map(|lines| lines.split(|&b| b == b'\r' || b == b'\n')) {
        let line = line.trim_ascii_start();
        let Some(colon) = line.iter().position(|&b| b == b':') else { continue };
        let name = line[..colon].split(|&b| b == b' ' || b == b'\t').next().unwrap_or_default();
        if !own.iter().chain(written).any(|other| name.eq_ignore_ascii_case(other.as_bytes())) {
            head.extend_from_slice(line);
            head.extend_from_slice(b"\r\n");
        }
    }
}

/// The values of a header of the answer.
fn header_values<'a>(headers: &'a [u8], name: &'a str) -> impl Iterator<Item = &'a [u8]> {
    headers.split(|&b| b == b'\n').filter_map(move |line| {
        let (start, value) = line.split_at_checked(name.len())?;
        start.eq_ignore_ascii_case(name.as_bytes()).then(|| value.trim_ascii())
    })
}

fn header_value<'a>(headers: &'a [u8], name: &'a str) -> Option<&'a [u8]> {
    header_values(headers, name).next()
}

fn starts_with(value: Option<&[u8]>, start: &str) -> bool {
    value.is_some_and(|value| value.len() >= start.len() && value[..start.len()].eq_ignore_ascii_case(start.as_bytes()))
}

struct Connection<'a> {
    interp: &'a Interp,
    stream: Value,
}

impl Connection<'_> {
    fn write(&self, data: Vec<u8>) -> Result<bool> {
        let length = data.len() as i64;
        let sent = call(self.interp, "fwrite", vec![self.stream.clone(), Value::str(data)])?;
        Ok(matches!(sent, Value::Int(sent) if sent == length))
    }

    fn line(&self) -> Result<Option<Vec<u8>>> {
        Ok(bytes(call(self.interp, "fgets", vec![self.stream.clone()])?))
    }

    /// Up to the empty line; none when the connection ends before.
    fn headers(&self) -> Result<Option<Vec<u8>>> {
        let mut headers = Vec::new();
        while let Some(line) = self.line()? {
            if line.starts_with(b"\r\n") || line.starts_with(b"\n") {
                return Ok(Some(headers));
            }
            headers.extend_from_slice(&line);
            self.interp.check_string_growth(headers.len())?;
        }
        Ok(None)
    }

    /// Reads `length` bytes, or what there is before the end.
    fn read(&self, length: usize) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        while data.len() < length {
            let wanted = Value::Int((length - data.len()).min(65536) as i64);
            match bytes(call(self.interp, "fread", vec![self.stream.clone(), wanted])?) {
                Some(more) if !more.is_empty() => data.extend_from_slice(&more),
                _ => break,
            }
        }
        Ok(data)
    }

    /// A chunked body; none when it is not one.
    fn chunks(&self) -> Result<Option<Vec<u8>>> {
        let mut body = Vec::new();
        loop {
            let Some(line) = self.line()? else { return Ok(None) };
            let line = line.trim_ascii_start();
            let digits = line.iter().take_while(|b| b.is_ascii_hexdigit()).count();
            let size = std::str::from_utf8(&line[..digits]).ok().and_then(|hex| usize::from_str_radix(hex, 16).ok());
            let Some(size) = size else { return Ok(None) };
            if size == 0 {
                break;
            }
            // PHP makes the body longer by the chunk before reading it.
            self.interp.check_allocation(body.len().saturating_add(size))?;
            body.extend_from_slice(&self.read(size)?);
            if !self.line()?.is_some_and(|end| end == b"\r\n" || end == b"\n") {
                return Ok(None);
            }
        }
        // Trailer headers are read over.
        while let Some(line) = self.line()? {
            if line == b"\r\n" || line == b"\n" {
                break;
            }
        }
        Ok(Some(body))
    }

    /// The body of the answer; none when its end cannot be told.
    fn body(&self, close: bool, headers: &[u8]) -> Result<Option<Vec<u8>>> {
        let close = close || starts_with(header_value(headers, "Connection:"), "close");
        let chunked = starts_with(header_value(headers, "Transfer-Encoding:"), "chunked");
        let length = header_value(headers, "Content-Length:").map(|length| to_int(&Value::str(length.to_vec())));
        if chunked {
            return self.chunks();
        }
        match length {
            Some(0) => Ok(Some(Vec::new())),
            None if close => self.read(usize::MAX).map(Some),
            None => Ok(None),
            Some(length) => match usize::try_from(length) {
                Ok(length) => {
                    // PHP has the whole body allocated before it reads.
                    self.interp.check_allocation(length)?;
                    self.read(length).map(Some)
                }
                Err(_) => Ok(None),
            },
        }
    }

    fn close(self) -> Result<()> {
        call(self.interp, "fclose", vec![self.stream])?;
        Ok(())
    }
}

/// The transport and crypto method of the `ssl_method` option.
fn ssl_method(client: &Object) -> (&'static str, &'static str) {
    match get(client, "_ssl_method") {
        Value::Int(0) => ("tls", "STREAM_CRYPTO_METHOD_TLS_CLIENT"),
        Value::Int(1) => ("sslv2", "STREAM_CRYPTO_METHOD_SSLv2_CLIENT"),
        Value::Int(2) => ("sslv3", "STREAM_CRYPTO_METHOD_SSLv3_CLIENT"),
        Value::Int(3) => ("ssl", "STREAM_CRYPTO_METHOD_SSLv23_CLIENT"),
        Value::Int(_) => ("ssl", "STREAM_CRYPTO_METHOD_TLS_CLIENT"),
        _ => ("ssl", "STREAM_CRYPTO_METHOD_SSLv23_CLIENT"),
    }
}

/// The proxy of the client, as host and port.
fn proxy(client: &Object) -> Option<(Vec<u8>, i64)> {
    match (get(client, "_proxy_host"), get(client, "_proxy_port")) {
        (Value::String(host), Value::Int(port)) => Some((host.to_vec(), port)),
        _ => None,
    }
}

fn push_proxy_authorization(client: &Object, head: &mut Vec<u8>) -> bool {
    let Some(login) = text(client, "_proxy_login") else { return false };
    let password = text(client, "_proxy_password").unwrap_or_default();
    push_basic(head, "Proxy-Authorization", &login, &password);
    true
}

fn connect<'a>(interp: &'a Interp, client: &Object, url: &Url, context: &Value) -> Result<Option<Connection<'a>>> {
    let proxy = proxy(client);
    let tunnel = proxy.is_some() && url.tls();
    let protocol = if url.tls() && proxy.is_none() { ssl_method(client).0 } else { "tcp" };
    let (host, port) = proxy.unwrap_or_else(|| (url.host.clone(), url.port));
    let timeout = match get(client, "_connection_timeout") {
        Value::Int(seconds) if seconds > 0 => Some(Duration::from_secs(seconds as u64)),
        _ => None,
    };
    let name = [format!("{protocol}://").as_bytes(), &host, format!(":{port}").as_bytes()].concat();
    // A failure to connect is a fault, not a warning.
    let stream = interp.silenced(|| client_stream(interp, FUNCTION, &name, timeout, context.clone()))?;
    let Some(stream) = stream else { return Ok(None) };
    let connection = Connection { interp, stream };
    if !tunnel {
        return Ok(Some(connection));
    }
    if context_option(context, "ssl", "peer_name").is_none() {
        set_context_option(context, "ssl", "peer_name", Value::str(url.host.clone()));
    }
    let port = format!(":{}", url.port);
    let shown = if url.port == 80 { "" } else { &port };
    let mut head = [b"CONNECT ", url.host.as_slice(), port.as_bytes(), b" HTTP/1.1\r\nHost: "].concat();
    head.extend_from_slice(&[url.host.as_slice(), shown.as_bytes(), b"\r\n"].concat());
    push_proxy_authorization(client, &mut head);
    head.extend_from_slice(b"\r\n");
    if !connection.write(head)? || connection.headers()?.is_none() {
        return Ok(None);
    }
    let method = call(interp, "constant", vec![Value::from(ssl_method(client).1)])?;
    let args = vec![connection.stream.clone(), Value::Bool(true), method];
    let enabled = call(interp, "stream_socket_enable_crypto", args)?;
    Ok(matches!(enabled, Value::Bool(true)).then_some(connection))
}

/// Keeps the cookies the answer sets.
fn keep_cookies(client: &Object, url: &Url, headers: &[u8]) {
    let mut cookies = match get(client, "_cookies") {
        Value::Array(cookies) => (*cookies).clone(),
        _ => Array::new(),
    };
    for cookie in header_values(headers, "Set-Cookie:") {
        let mut fields = cookie.split(|&b| b == b';');
        let first = fields.next().unwrap_or_default();
        let Some(equals) = first.iter().position(|&b| b == b'=') else { continue };
        let mut entry = Array::new();
        entry.set(Key::Int(0), Value::str(first[equals + 1..].to_vec()));
        for field in fields.map(<[u8]>::trim_ascii_start) {
            if let Some(path) = field.strip_prefix(b"path=") {
                entry.set(Key::Int(1), Value::str(path.to_vec()));
            } else if let Some(domain) = field.strip_prefix(b"domain=") {
                entry.set(Key::Int(2), Value::str(domain.to_vec()));
            } else if field.starts_with(b"secure") {
                entry.set(Key::Int(3), Value::Bool(true));
            }
        }
        if entry.get(&Key::Int(1)).is_none()
            && let Some(end) = url.path().iter().rposition(|&b| b == b'/')
        {
            entry.set(Key::Int(1), Value::str(url.path()[..end].to_vec()));
        }
        if entry.get(&Key::Int(2)).is_none() {
            entry.set(Key::Int(2), Value::str(url.host.clone()));
        }
        cookies.set(Key::from_bytes(&first[..equals]), Value::array(entry));
    }
    set(client, "_cookies", Value::array(cookies));
}

/// The body as it is sent.
struct Body {
    data: Vec<u8>,
    /// The headers its compression takes.
    headers: Vec<u8>,
}

fn compressed(interp: &Interp, client: &Object, body: &[u8]) -> Result<Option<Body>> {
    let mut headers = Vec::new();
    let options = match get(client, "compression") {
        Value::Int(options) => options,
        _ => 0,
    };
    if options & COMPRESSION_ACCEPT != 0 {
        headers.extend_from_slice(b"Accept-Encoding: gzip, deflate\r\n");
    }
    let level = (options & 0x0f).min(9);
    if level == 0 {
        return Ok(Some(Body { data: body.to_vec(), headers }));
    }
    let mut args = vec![Value::str(body.to_vec()), Value::Int(level)];
    let function = if options & COMPRESSION_DEFLATE != 0 {
        headers.extend_from_slice(b"Content-Encoding: deflate\r\n");
        "gzcompress"
    } else {
        headers.extend_from_slice(b"Content-Encoding: gzip\r\n");
        args.push(Value::Int(0x1f));
        "gzencode"
    };
    Ok(bytes(call(interp, function, args)?).map(|data| Body { data, headers }))
}

/// The request line and headers.
fn head(
    interp: &Interp,
    client: &Object,
    request: &Request,
    body: &Body,
    url: &Url,
    context: &Value,
) -> Result<Vec<u8>> {
    let http_1_1 = !matches!(context_option(context, "http", "protocol_version"), Some(Value::Float(1.0)));
    let through_proxy = proxy(client).is_some() && !url.tls();
    let mut head = b"POST ".to_vec();
    if through_proxy {
        let origin = [url.scheme.as_slice(), b"://", &url.host, format!(":{}", url.port).as_bytes()].concat();
        head.extend_from_slice(&origin);
    }
    head.extend_from_slice(&url.target());
    head.extend_from_slice(if http_1_1 { b" HTTP/1.1\r\nHost: " } else { b" HTTP/1.0\r\nHost: " });
    head.extend_from_slice(&url.host);
    if url.port != url.default_port() {
        head.extend_from_slice(format!(":{}", url.port).as_bytes());
    }
    let keep_alive = http_1_1 && !matches!(get(client, "_keep_alive"), Value::Bool(false));
    let connection = if keep_alive { "Keep-Alive" } else { "close" };
    head.extend_from_slice(format!("\r\nConnection: {connection}\r\n").as_bytes());

    let ini_agent = interp.ini.get("user_agent").map(|agent| agent.to_vec()).filter(|agent| !agent.is_empty());
    let agent = text(client, "_user_agent")
        .or_else(|| context_option(context, "http", "user_agent").and_then(bytes))
        .or(ini_agent);
    match agent {
        Some(agent) if agent.is_empty() => {}
        Some(agent) => {
            head.extend_from_slice(b"User-Agent: ");
            push_value(interp, &mut head, &agent, "User-Agent")?;
            head.extend_from_slice(b"\r\n");
        }
        None => {
            let version = bytes(call(interp, "phpversion", Vec::new())?).unwrap_or_default();
            head.extend_from_slice(&[b"User-Agent: PHP-SOAP/", version.as_slice(), b"\r\n"].concat());
        }
    }
    head.extend_from_slice(&body.headers);

    let content_type =
        context_option(context, "http", "content_type").and_then(bytes).filter(|given| !given.is_empty());
    head.extend_from_slice(b"Content-Type: ");
    match content_type {
        Some(given) => push_value(interp, &mut head, &given, "Content-Type")?,
        None if request.version == SOAP_1_2 => head.extend_from_slice(b"application/soap+xml; charset=utf-8"),
        None => head.extend_from_slice(b"text/xml; charset=utf-8"),
    }
    let action = if request.version == SOAP_1_2 { "; action=\"" } else { "\r\nSOAPAction: \"" };
    head.extend_from_slice(action.as_bytes());
    push_value(interp, &mut head, &request.action, "SOAPAction")?;
    head.extend_from_slice(format!("\"\r\nContent-Length: {}\r\n", body.data.len()).as_bytes());

    let mut written = Vec::new();
    if let Some(login) = text(client, "_login") {
        written.push("authorization");
        match get(client, "_digest") {
            Value::Array(digest) => push_digest(interp, client, &mut head, url, &digest)?,
            _ => {
                let password = text(client, "_password").unwrap_or_default();
                push_basic(&mut head, "Authorization", &login, &password);
            }
        }
    }
    if through_proxy && push_proxy_authorization(client, &mut head) {
        written.push("proxy-authorization");
    }
    if let Value::Array(cookies) = get(client, "_cookies")
        && cookies.keys().any(|key| matches!(key, Key::Str(_)))
    {
        written.push("cookie");
        push_cookies(interp, &mut head, url, &cookies)?;
    }
    push_context_headers(&mut head, context, &written);
    head.extend_from_slice(b"\r\n");
    Ok(head)
}

/// What came back.
struct Answer {
    headers: Vec<u8>,
    status: i64,
    reason: Vec<u8>,
    http_1_1: bool,
}

fn status_of(headers: Vec<u8>) -> Answer {
    let line = header_value(&headers, "HTTP/").unwrap_or_default();
    let mut words = line.splitn(3, |&b| b == b' ');
    let http_1_1 = words.next() == Some(b"1.1");
    let status = words.next().map_or(0, |code| to_int(&Value::str(code.to_vec())));
    let reason = words.next().unwrap_or_default().to_vec();
    Answer { headers, status, reason, http_1_1 }
}

/// One `POST` and its answer. The response body, or null after a fault was
/// recorded; a one way operation has an empty answer.
pub fn send(interp: &Interp, client: &Object, request: &Request) -> Result<Value> {
    let failed = |message: &str| -> Result<Value> {
        fault(interp, client, "HTTP", message)?;
        Ok(Value::Null)
    };
    let Some(body) = compressed(interp, client, &request.body)? else { return Ok(Value::Null) };
    let context = context_or_default(interp, &get(client, "_stream_context"));
    let mut redirects = match context_option(&context, "http", "max_redirects") {
        Some(value @ (Value::Int(_) | Value::String(_))) => to_int(&value),
        _ => 20,
    };
    let mut url = Url::parse(interp, &request.location)?;
    let trace = matches!(get(client, "trace"), Value::Bool(true));
    loop {
        if url.host.is_empty() {
            return failed("Unable to parse URL");
        }
        if url.scheme != b"http" && !url.tls() {
            return failed("Unknown protocol. Only http and https are allowed.");
        }
        if url.port == 0 {
            url.port = url.default_port();
        }
        let Some(connection) = connect(interp, client, &url, &context)? else {
            return failed("Could not connect to host");
        };
        let head = head(interp, client, request, &body, &url, &context)?;
        if trace {
            set(client, "__last_request_headers", Value::str(head.clone()));
        }
        if !connection.write([head.as_slice(), &body.data].concat())? {
            connection.close()?;
            return failed("Failed Sending HTTP SOAP request");
        }
        if request.one_way && !trace {
            connection.close()?;
            return Ok(Value::from(""));
        }
        let answer = loop {
            let Some(headers) = connection.headers()? else {
                connection.close()?;
                return failed("Error Fetching http headers");
            };
            if trace {
                set(client, "__last_response_headers", Value::str(headers.clone()));
            }
            let answer = status_of(headers);
            if answer.status != 100 {
                break answer;
            }
        };
        if request.one_way {
            connection.close()?;
            return Ok(Value::from(""));
        }
        keep_cookies(client, &url, &answer.headers);
        let kept = header_value(&answer.headers, "Connection:");
        let close = match answer.http_1_1 {
            true => starts_with(kept, "close"),
            false => !starts_with(kept, "Keep-Alive"),
        };
        let response = connection.body(close, &answer.headers)?;
        connection.close()?;
        let Some(response) = response else {
            return failed("Error Fetching http body, No Content-Length, connection closed or chunked data");
        };
        if (300..400).contains(&answer.status)
            && let Some(location) = header_value(&answer.headers, "Location:")
        {
            url = url.redirected(interp, location)?;
            redirects -= 1;
            if redirects < 1 {
                return failed("Redirection limit reached, aborting");
            }
            continue;
        }
        if answer.status == 401
            && let Some(auth) = header_value(&answer.headers, "WWW-Authenticate:")
            && let Some(fields) = auth.strip_prefix(b"Digest")
            && !matches!(get(client, "_digest"), Value::Array(_))
            && text(client, "_login").is_some()
            && text(client, "_password").is_some()
        {
            let digest = challenge(fields);
            if !digest.is_empty() {
                set(client, "_digest", Value::array(digest));
                continue;
            }
        }
        return received(interp, client, answer, response);
    }
}

/// The body of a final answer, uncompressed, unless its status makes it a
/// fault.
fn received(interp: &Interp, client: &Object, answer: Answer, mut body: Vec<u8>) -> Result<Value> {
    let failed = |message: &str| -> Result<Value> {
        fault(interp, client, "HTTP", message)?;
        Ok(Value::Null)
    };
    let kind = header_value(&answer.headers, "Content-Type:").and_then(|value| value.split(|&b| b == b';').next());
    let is_xml = matches!(kind, Some(b"text/xml" | b"application/soap+xml"));
    if let Some(encoding) = header_value(&answer.headers, "Content-Encoding:") {
        let function = match encoding {
            b"gzip" | b"x-gzip" => "gzdecode",
            b"deflate" => "gzuncompress",
            _ => return failed("Unknown Content-Encoding"),
        };
        if interp.find_function(function.as_bytes()).is_none() {
            return failed("Unknown Content-Encoding");
        }
        match bytes(call(interp, function, vec![Value::str(body)])?) {
            Some(data) => body = data,
            None => return failed("Can't uncompress compressed response"),
        }
    }
    if answer.status >= 400 {
        let start = body.iter().position(|&b| b >= b' ').unwrap_or(body.len());
        if body.is_empty() || (!is_xml && !body[start..].starts_with(b"<?xml")) {
            return failed(&String::from_utf8_lossy(&answer.reason));
        }
    }
    Ok(Value::str(body))
}
