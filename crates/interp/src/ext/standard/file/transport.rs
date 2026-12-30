//! `fsockopen` and the `stream_socket_*` functions. Follows php-src 8.6
//! ext/standard/fsock.c, streamsfuncs.c and main/streams/transports.c
//! (BSD-3-Clause, The PHP Group and Contributors).

use super::context;
use super::crypto::Sent;
use super::basedir;
use super::errors;
use super::socket::{self, Failure, Kind, Options, Socket};
use super::stream::{self, with_stream, Backend, Stream};
use super::tls;
use super::tls_session::{self, Asked, Refusal};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::openssl::certificate_object;
use crate::interp::Interp;
use blitz_runtime::convert::{to_bool, to_float, to_int};
use blitz_runtime::{Array, Resource, Value};
use std::cell::RefCell;
use std::collections::HashMap;
#[cfg(feature = "sockets")]
use std::os::fd::OwnedFd;
use std::rc::Rc;
use std::time::Duration;

const CLIENT_PERSISTENT: i64 = 1;
const CLIENT_ASYNC_CONNECT: i64 = 2;
const CLIENT_CONNECT: i64 = 4;
const SERVER_BIND: i64 = 4;
const SERVER_LISTEN: i64 = 8;

/// The sockets that `pfsockopen` and persistent clients share.
#[derive(Default)]
struct Persistent(RefCell<HashMap<Vec<u8>, Rc<Resource>>>);

pub fn register(table: &mut Table) {
    table.add("fsockopen", fsockopen);
    table.add("pfsockopen", pfsockopen);
    table.add("stream_socket_client", stream_socket_client);
    table.add("stream_socket_server", stream_socket_server);
    table.add("stream_socket_accept", stream_socket_accept);
    table.add("stream_socket_pair", stream_socket_pair);
    table.add("stream_socket_get_name", stream_socket_get_name);
    table.add("stream_socket_sendto", stream_socket_sendto);
    table.add("stream_socket_recvfrom", stream_socket_recvfrom);
    table.add("stream_socket_shutdown", stream_socket_shutdown);
    table.add("stream_socket_enable_crypto", stream_socket_enable_crypto);
    table.add("stream_socket_get_crypto_status", stream_socket_get_crypto_status);
    table.add("stream_get_transports", stream_get_transports);
}

const TRANSPORTS: [&str; 10] = ["tcp", "udp", "unix", "udg", "ssl", "tls", "tlsv1.0", "tlsv1.1", "tlsv1.2", "tlsv1.3"];

fn stream_get_transports(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::array(Array::from_values(TRANSPORTS.iter().map(|&name| Value::from(name)))))
}

/// What `scheme://` asks for: the kind of socket, the versions of TLS if it
/// is to be used, and the rest of the name.
fn transport(name: &[u8]) -> std::result::Result<(Kind, Option<i64>, &[u8]), Failure> {
    let n = name.iter().take_while(|&&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.')).count();
    let (scheme, rest) = match n > 1 && name[n..].starts_with(b"://") {
        true => (&name[..n], &name[n + 3..]),
        false => (&b"tcp"[..], name),
    };
    let (kind, secure) = match scheme {
        b"tcp" => (Kind::Tcp, None),
        b"udp" => (Kind::Udp, None),
        b"unix" => (Kind::Unix, None),
        b"udg" => (Kind::Udg, None),
        b"ssl" | b"tls" => (Kind::Tcp, Some(8 | 16 | 32 | 64)),
        b"tlsv1.0" => (Kind::Tcp, Some(8)),
        b"tlsv1.1" => (Kind::Tcp, Some(16)),
        b"tlsv1.2" => (Kind::Tcp, Some(32)),
        b"tlsv1.3" => (Kind::Tcp, Some(64)),
        _ => {
            let shown = String::from_utf8_lossy(&scheme[..scheme.len().min(31)]);
            return Err(Failure::new(format!(
                "Unable to find the socket transport \"{shown}\" - did you forget to enable it when you configured PHP?"
            )));
        }
    };
    Ok((kind, secure, rest))
}

fn socket_options(interp: &Interp, context: &Value) -> Result<Options> {
    let get = |name: &str| context::option(context, "socket", name);
    let number = |name: &str| get(name).map(|v| to_int(&v));
    let flag = |name: &str| get(name).map(|v| to_bool(&v));
    Ok(Options {
        backlog: number("backlog"),
        reuse_address: flag("so_reuseaddr"),
        reuse_port: flag("so_reuseport").unwrap_or(false),
        broadcast: flag("so_broadcast").unwrap_or(false),
        nodelay: flag("tcp_nodelay").unwrap_or(false),
        keepalive: flag("so_keepalive").unwrap_or(false),
        v6only: get("ipv6_v6only").filter(|v| !matches!(v, Value::Null)).map(|v| to_bool(&v)),
        linger: number("so_linger"),
        receive_buffer: number("so_rcvbuf"),
        send_buffer: number("so_sndbuf"),
        keep_idle: number("tcp_keepidle"),
        keep_interval: number("tcp_keepintvl"),
        keep_count: number("tcp_keepcnt"),
        // An address that cannot be read binds nothing.
        bind_to: match get("bindto") {
            Some(value) => Some(interp.to_string(&value)?.to_vec()).filter(|text| socket::split_address(text).is_ok()),
            None => None,
        },
    })
}

fn default_timeout(interp: &Interp) -> f64 {
    interp.ini.get("default_socket_timeout").map_or(60.0, |v| to_float(&Value::str(v.to_vec())))
}

/// A number of seconds; `None`, waiting without limit, when out of range.
fn seconds(timeout: f64) -> Option<Duration> {
    Duration::try_from_secs_f64(timeout).ok().filter(|t| t.as_secs() < u64::MAX / 1_000_000)
}

/// Turns TLS on and hands the certificates the context asks for back in it.
/// `Ok(None)` for a non-blocking socket that has to be asked again.
pub fn start_crypto(
    interp: &Interp,
    function: &str,
    socket: &mut Socket,
    method: i64,
) -> Result<std::result::Result<bool, tls::Failure>> {
    let server = method & 1 == 0;
    let ssl = context::group(&socket.context, "ssl");
    let mut settings = match tls::settings(interp, &ssl, server, socket.persistent) {
        Ok(settings) => settings,
        Err(Refusal::Warned(warning)) => return Ok(Err(vec![warning])),
        Err(Refusal::Thrown(unwind)) => return Err(unwind),
    };
    // The files are loaded by the names that were judged.
    for (what, path) in settings.certificate_files() {
        match check_file(interp, function, what, path)? {
            Ok(full) => *path = full,
            Err(failure) => return Ok(Err(failure)),
        }
    }
    for (certificate, key) in settings.named_files() {
        // One string names both; an array names each.
        let one = certificate == key;
        let found = |path: &str| -> Result<Option<String>> {
            Ok(permitted(interp, function, path)?.filter(|full| std::fs::canonicalize(full).is_ok()))
        };
        let Some(full_certificate) = found(certificate)? else {
            let why = if one { "file not found" } else { "could not open file" };
            return Ok(Err(vec![format!("Failed setting local cert chain file `{certificate}'; {why}")]));
        };
        let full_key = match one {
            true => full_certificate.clone(),
            false => match found(key)? {
                Some(full) => full,
                None => return Ok(Err(vec![format!("Failed setting local private key file `{key}';  could not open file")])),
            },
        };
        (*certificate, *key) = (full_certificate, full_key);
    }
    let method = match settings.method {
        // The transport names a version; the context may name others.
        Some(chosen) => chosen | (method & 1),
        None => method,
    };
    let mut sent = Sent::default();
    let stream = match (&socket.reserved, settings.resumption.has_callbacks()) {
        (Some(resource), _) => Value::Resource(resource.clone()),
        (None, true) => {
            let resource = interp.new_resource("stream", Box::new(()));
            socket.reserved = Some(resource.clone());
            Value::Resource(resource)
        }
        (None, false) => Value::Null,
    };
    let mut asked = Asked::new(interp, stream.clone(), settings.resumption.clone());
    let started = socket.enable_crypto(&settings, method, &mut sent, &mut asked);
    if let Some(unwind) = asked.thrown {
        return Err(unwind);
    }
    if let Some(bound) = &socket.bound {
        tls_session::deliver(interp, &stream, bound)?;
    }
    if settings.capture_peer_cert
        && let Some(certificate) = sent.certificate
    {
        context::set(&socket.context, "ssl", "peer_certificate", certificate_object(interp, certificate)?);
    }
    if settings.capture_peer_cert_chain && !sent.chain.is_empty() {
        let mut chain = Array::new();
        for certificate in sent.chain {
            chain.push(certificate_object(interp, certificate)?);
        }
        context::set(&socket.context, "ssl", "peer_certificate_chain", Value::array(chain));
    }
    Ok(started)
}

/// The name the TLS library is given for a judged one. It takes text, and a
/// name that is not UTF-8 cannot be written so without naming another file:
/// such a one is not loaded.
fn loadable(full: Vec<u8>) -> Option<String> {
    String::from_utf8(full).ok()
}

/// The name to load the file by; `None` if it cannot be, after the warning of
/// `open_basedir` where that is why.
fn permitted(interp: &Interp, function: &str, path: &str) -> Result<Option<String>> {
    let full = basedir::checked(interp, function, path.as_bytes())?;
    Ok(full.and_then(loadable))
}

/// A certificate or key file must be one that may be read.
pub(crate) fn check_file(
    interp: &Interp,
    function: &str,
    what: &str,
    path: &str,
) -> Result<std::result::Result<String, tls::Failure>> {
    let (option, kind) = match what {
        "local_pk" => ("local_pk", "private key"),
        _ => ("local_cert", "certificate"),
    };
    if path.contains('\0') {
        interp.warning(format!(
            "{function}(): Path for {option} in ssl stream context option must not contain any null bytes"
        ))?;
    } else if let Some(full) = permitted(interp, function, path)?
        && std::fs::canonicalize(&full).is_ok()
    {
        return Ok(Ok(full));
    }
    let shown = path.split('\0').next().unwrap_or_default();
    Ok(Err(vec![format!("Unable to get real path of {kind} file `{shown}'")]))
}

struct Request<'a> {
    name: &'a [u8],
    server: bool,
    flags: i64,
    timeout: Option<Duration>,
    context: Value,
}

/// A connected client or a bound server, as the name asks.
fn create(
    interp: &Interp,
    function: &str,
    request: Request,
) -> Result<std::result::Result<Socket, Failure>> {
    let (kind, secure, rest) = match transport(request.name) {
        Ok(found) => found,
        Err(failure) => return Ok(Err(failure)),
    };
    let options = socket_options(interp, &request.context)?;
    // `parse_unix_address`: the address holds no more, and the NUL of an
    // abstract name counts.
    if kind.is_local() {
        let longest = if rest.first() == Some(&0) { 108 } else { 107 };
        if rest.len() > longest {
            interp.notice(format!(
                "{function}(): socket path exceeded the maximum allowed length of {longest} bytes and was truncated"
            ))?;
        }
    }
    let made = if request.server {
        match request.flags & SERVER_BIND != 0 {
            true => Socket::bind(kind, rest, &options, request.context).and_then(|socket| {
                if request.flags & SERVER_LISTEN != 0 {
                    socket.listen(options.backlog.unwrap_or(32))?;
                }
                Ok((socket, Vec::new()))
            }),
            false => Err(Failure::new("Unknown error")),
        }
    } else {
        let later = request.flags & CLIENT_ASYNC_CONNECT != 0;
        Socket::connect(kind, rest, &options, request.timeout, later, request.context)
    };
    let (mut socket, warnings) = match made {
        Ok(made) => made,
        Err(failure) => return Ok(Err(failure)),
    };
    for warning in warnings {
        interp.warning(format!("{function}(): {warning}"))?;
    }
    socket.timeout = seconds(default_timeout(interp));
    socket.secure = secure;
    socket.persistent = request.flags & CLIENT_PERSISTENT != 0 && !request.server;
    // A server that resumes sessions has one context from the start.
    if let Some(versions) = secure
        && request.server
        && request.flags & SERVER_LISTEN != 0
    {
        socket.shared = listening_context(interp, &socket, versions)?;
    }
    if !request.server {
        socket.connect_timeout = request.timeout;
    }
    if let Some(versions) = secure
        && !request.server
    {
        let (mut warnings, thrown) = match start_crypto(interp, function, &mut socket, versions | 1) {
            Ok(Ok(_)) => return Ok(Ok(socket)),
            Ok(Err(warnings)) => (warnings, None),
            Err(unwind) => (Vec::new(), Some(unwind)),
        };
        warnings.push("Failed to enable crypto".to_string());
        for warning in warnings {
            interp.warning(format!("{function}(): {warning}"))?;
        }
        return Ok(Err(Failure { thrown, ..Failure::new("") }));
    }
    Ok(Ok(socket))
}

/// A client socket that is not connected.
fn unconnected(request: Request) -> std::result::Result<Socket, Failure> {
    let (kind, ..) = transport(request.name)?;
    let (family, socket_type) = match kind {
        Kind::Tcp => (rustix::net::AddressFamily::INET, rustix::net::SocketType::STREAM),
        Kind::Udp => (rustix::net::AddressFamily::INET, rustix::net::SocketType::DGRAM),
        Kind::Udg => (rustix::net::AddressFamily::UNIX, rustix::net::SocketType::DGRAM),
        Kind::Unix | Kind::Generic => (rustix::net::AddressFamily::UNIX, rustix::net::SocketType::STREAM),
    };
    let fd = rustix::net::socket(family, socket_type, None).map_err(|e| Failure::new(e.to_string()))?;
    let mut socket = Socket::new(fd, kind, request.context);
    socket.persistent = request.flags & CLIENT_PERSISTENT != 0;
    Ok(socket)
}

/// The context that a listening socket's connections share, if they need one.
fn listening_context(interp: &Interp, socket: &Socket, method: i64) -> Result<Option<Rc<tls::Server>>> {
    let ssl = context::group(&socket.context, "ssl");
    let mut settings = match tls::settings(interp, &ssl, true, false) {
        Ok(settings) => settings,
        Err(Refusal::Warned(_)) => return Ok(None),
        Err(Refusal::Thrown(unwind)) => return Err(unwind),
    };
    if !settings.resumption.shares_context() {
        return Ok(None);
    }
    // The files are loaded here too, by the names `open_basedir` allows.
    let allowed = |path: &mut String| match basedir::permitted(interp, path.as_bytes()).and_then(loadable) {
        Some(full) => {
            *path = full;
            true
        }
        None => false,
    };
    let certificates = settings.certificate_files().all(|(_, path)| allowed(path));
    if !certificates || !settings.named_files().all(|(certificate, key)| allowed(certificate) && allowed(key)) {
        return Ok(None);
    }
    match tls::server_context(&settings, settings.method.unwrap_or(method)) {
        Ok(server) => Ok(Some(Rc::new(server))),
        // The first connection fails the same way and says why.
        Err(_) => Ok(None),
    }
}

/// A client for a wrapper; `Err` is the reason, empty when the warnings said
/// it all.
pub(super) fn connect(
    interp: &Interp,
    function: &str,
    name: &[u8],
    timeout: Option<Duration>,
    context: Value,
) -> Result<std::result::Result<Socket, String>> {
    let request = Request { name, server: false, flags: 0, timeout, context };
    Ok(match create(interp, function, request)? {
        Ok(socket) => Ok(socket),
        Err(failure) => {
            for warning in &failure.warnings {
                interp.warning(format!("{function}(): {warning}"))?;
            }
            if let Some(unwind) = failure.thrown {
                return Err(unwind);
            }
            Err(failure.text)
        }
    })
}

/// The stream of a connection to `name`, for an extension that speaks its own
/// protocol over it; none after warnings.
#[cfg(feature = "soap")]
pub(crate) fn client_stream(
    interp: &Interp,
    function: &str,
    name: &[u8],
    timeout: Option<Duration>,
    context: Value,
) -> Result<Option<Value>> {
    let socket = connect(interp, function, name, timeout, context)?.ok();
    Ok(socket.map(|socket| socket_resource(interp, socket, name)))
}

/// Speaks TLS to `host` over a connected socket; `false` after warnings.
pub(super) fn encrypt(interp: &Interp, function: &str, socket: &mut Socket, host: &[u8]) -> Result<bool> {
    let Ok((_, Some(versions), _)) = transport(b"ssl://") else {
        return Ok(false);
    };
    socket.host = String::from_utf8_lossy(host).trim_matches(['[', ']']).to_string();
    socket.secure = Some(versions);
    Ok(match start_crypto(interp, function, socket, versions | 1)? {
        Ok(_) => true,
        Err(mut warnings) => {
            warnings.push("Failed to enable crypto".to_string());
            for warning in warnings {
                interp.warning(format!("{function}(): {warning}"))?;
            }
            false
        }
    })
}

/// The resource of a new socket stream named `uri`.
fn socket_resource(interp: &Interp, mut socket: Socket, uri: &[u8]) -> Value {
    let reserved = socket.reserved.take();
    let stream = Stream::new(Backend::Socket(Box::new(socket)), "r+", uri);
    match reserved {
        Some(resource) => {
            resource.data.borrow_mut().replace(Box::new(stream));
            Value::Resource(resource)
        }
        None => stream::resource(interp, stream),
    }
}

/// The stream `socket_export_stream` makes of a socket of the sockets
/// extension.
#[cfg(feature = "sockets")]
pub(crate) fn exported_socket(interp: &Interp, fd: OwnedFd, local: bool, datagram: bool, blocking: bool) -> Value {
    let kind = match (local, datagram) {
        (true, true) => Kind::Udg,
        (true, false) => Kind::Unix,
        (false, true) => Kind::Udp,
        (false, false) => Kind::Tcp,
    };
    let mut socket = Socket::new(fd, kind, Value::Null);
    socket.blocking = blocking;
    socket.timeout = seconds(default_timeout(interp));
    socket_resource(interp, socket, b"")
}

/// Tells a socket stream that its descriptor has been made to wait or not.
#[cfg(feature = "sockets")]
pub(crate) fn set_socket_blocking(resource: &Resource, blocking: bool) {
    if let Some(data) = resource.data.borrow_mut().as_mut()
        && let Some(stream) = data.downcast_mut::<Stream>()
        && let Backend::Socket(socket) = &mut stream.backend
    {
        socket.set_blocking(blocking);
    }
}

/// A persistent stream under `key` that is still alive; one that is not is
/// closed, for every holder of it (`_php_stream_xport_create`).
fn persistent(interp: &Interp, key: &[u8]) -> Option<Value> {
    let state = interp.state::<Persistent>();
    let resource = state.0.borrow().get(key).cloned()?;
    let alive = resource
        .data
        .borrow()
        .as_ref()
        .and_then(|d| d.downcast_ref::<Stream>())
        .is_some_and(|s| matches!(&s.backend, Backend::Socket(socket) if !socket.buffer.is_empty() || socket.alive()));
    if !alive {
        let old = resource.data.borrow_mut().take();
        drop(old);
        state.0.borrow_mut().remove(key);
        return None;
    }
    Some(Value::Resource(resource))
}

fn keep(interp: &Interp, key: Vec<u8>, socket: Socket, uri: &[u8]) -> Value {
    let stream = Stream::new(Backend::Socket(Box::new(socket)), "r+", uri);
    let resource = interp.new_resource("persistent stream", Box::new(stream));
    interp.state::<Persistent>().0.borrow_mut().insert(key, resource.clone());
    Value::Resource(resource)
}

fn assign(args: &mut Args, index: usize, value: Value) {
    if args.len() > index {
        let old = args.cell(index).replace(value);
        drop(old);
    }
}

fn text(bytes: impl Into<Vec<u8>>) -> Value {
    Value::str(bytes.into())
}

/// The warnings of a failure, then `$errno` and `$errstr` in the arguments
/// from `at`.
fn report(interp: &Interp, function: &str, args: &mut Args, at: usize, failure: &Failure, what: &str) -> Result<()> {
    for warning in &failure.warnings {
        interp.warning(format!("{function}(): {warning}"))?;
    }
    let why = if failure.text.is_empty() { "Unknown error" } else { &failure.text };
    interp.warning(format!("{function}(): Unable to connect to {what} ({why})"))?;
    assign(args, at, Value::Int(i64::from(failure.code)));
    if !failure.text.is_empty() {
        assign(args, at + 1, text(failure.text.clone()));
    }
    Ok(())
}

fn open_socket(interp: &Interp, args: &mut Args, function: &str, keeps: bool) -> Result<Value> {
    let host = args.str(0).to_vec();
    let port = args.int_or(1, -1);
    let timeout = args.non_null(4).map_or_else(|| default_timeout(interp), |v| to_float(&v));
    let limit = u64::MAX as f64 / 1_000_000.0;
    if timeout != -1.0 && !(0.0..=limit).contains(&timeout) {
        return Err(interp.value_error(format!(
            "{function}(): Argument #5 ($timeout) must be -1 or between 0 and {}",
            limit as u64
        )));
    }
    let name = match port > 0 {
        true => [host.as_slice(), format!(":{port}").as_bytes()].concat(),
        false => host.clone(),
    };
    let key = keeps.then(|| [b"pfsockopen__".as_slice(), &host, format!(":{port}").as_bytes()].concat());
    if let Some(found) = key.as_deref().and_then(|key| persistent(interp, key)) {
        assign(args, 2, Value::Int(0));
        assign(args, 3, text(""));
        return Ok(found);
    }
    let context = context::or_default(interp, &Value::Null);
    let request = Request { name: &name, server: false, flags: 0, timeout: seconds(timeout), context };
    Ok(match create(interp, function, request)? {
        Ok(socket) => {
            assign(args, 2, Value::Int(0));
            assign(args, 3, text(""));
            match key {
                Some(key) => keep(interp, key, socket, &name),
                None => socket_resource(interp, socket, &name),
            }
        }
        Err(failure) => {
            // The message ends a name at its first NUL byte.
            let shown = host.split(|&b| b == 0).next().unwrap_or_default();
            let what = format!("{}:{port}", String::from_utf8_lossy(shown));
            report(interp, function, args, 2, &failure, &what)?;
            Value::Bool(false)
        }
    })
}

fn fsockopen(interp: &Interp, args: &mut Args) -> Result<Value> {
    open_socket(interp, args, "fsockopen", false)
}

fn pfsockopen(interp: &Interp, args: &mut Args) -> Result<Value> {
    open_socket(interp, args, "pfsockopen", true)
}

fn add_slashes(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for &b in data {
        match b {
            0 => out.extend_from_slice(b"\\0"),
            b'\'' | b'"' | b'\\' => out.extend_from_slice(&[b'\\', b]),
            _ => out.push(b),
        }
    }
    out
}

fn stream_socket_client(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "stream_socket_client";
    let name = args.str(0).to_vec();
    let timeout = args.non_null(3).map_or_else(|| default_timeout(interp), |v| to_float(&v));
    if !timeout.is_finite() {
        return Err(interp.value_error(format!("{function}(): Argument #4 ($timeout) must be a finite value")));
    }
    let flags = args.int_or(4, 4);
    let context = context::or_default(interp, &args.get(5));
    assign(args, 1, Value::Int(0));
    assign(args, 2, text(""));
    let key = (flags & CLIENT_PERSISTENT != 0).then(|| [b"stream_socket_client__".as_slice(), &name].concat());
    if let Some(found) = key.as_deref().and_then(|key| persistent(interp, key)) {
        return Ok(found);
    }
    let request = Request { name: &name, server: false, flags, timeout: seconds(timeout), context };
    // Without a flag to connect, the stream is made and nothing else: the
    // address is not even read.
    let made = match flags & (CLIENT_CONNECT | CLIENT_ASYNC_CONNECT) {
        0 => unconnected(request),
        _ => create(interp, function, request)?,
    };
    Ok(match made {
        Ok(socket) => match key {
            Some(key) => keep(interp, key, socket, &name),
            None => socket_resource(interp, socket, &name),
        },
        Err(failure) => {
            let what = String::from_utf8_lossy(&add_slashes(&name)).into_owned();
            report(interp, function, args, 1, &failure, &what)?;
            if let Some(unwind) = failure.thrown {
                return Err(unwind);
            }
            Value::Bool(false)
        }
    })
}

fn stream_socket_server(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "stream_socket_server";
    let name = args.str(0).to_vec();
    let flags = args.int_or(3, SERVER_BIND | SERVER_LISTEN);
    let context = context::or_default(interp, &args.get(4));
    assign(args, 1, Value::Int(0));
    assign(args, 2, text(""));
    let request = Request { name: &name, server: true, flags, timeout: None, context };
    Ok(match create(interp, function, request)? {
        Ok(socket) => socket_resource(interp, socket, &name),
        Err(failure) => {
            let what = String::from_utf8_lossy(&name).into_owned();
            report(interp, function, args, 1, &failure, &what)?;
            Value::Bool(false)
        }
    })
}

/// Calls `action` on the socket of the stream in the first argument; `None`
/// for a stream of another kind.
fn with_socket<T>(
    interp: &Interp,
    args: &Args,
    action: impl FnOnce(&mut Socket) -> T,
) -> Result<Option<T>> {
    let parameter = if args.function.name == "stream_socket_accept" { "socket" } else { "stream" };
    with_stream(interp, &args.function.name, parameter, args.resource(0), |s| match &mut s.backend {
        Backend::Socket(socket) => Some(action(socket)),
        _ => None,
    })
}

fn stream_socket_accept(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "stream_socket_accept";
    let timeout = args.non_null(1).map_or_else(|| default_timeout(interp), |v| to_float(&v));
    if !timeout.is_finite() {
        return Err(interp.value_error(format!("{function}(): Argument #2 ($timeout) must be a finite value")));
    }
    let accepted = with_socket(interp, args, |listener| listener.accept(seconds(timeout)))?;
    let why = match accepted {
        Some(Ok((mut socket, peer))) => {
            socket.timeout = seconds(default_timeout(interp));
            let options = socket_options(interp, &socket.context)?;
            if options.nodelay {
                let _ = rustix::net::sockopt::set_tcp_nodelay(&socket.fd, true);
            }
            let started = match socket.secure {
                Some(versions) => {
                    socket.connect_timeout = socket.timeout;
                    start_crypto(interp, function, &mut socket, versions)?.map(drop)
                }
                None => Ok(()),
            };
            match started {
                Ok(()) => {
                    assign(args, 2, text(peer));
                    return Ok(socket_resource(interp, socket, b""));
                }
                Err(mut warnings) => {
                    warnings.push("Failed to enable crypto".to_string());
                    for warning in warnings {
                        interp.warning(format!("{function}(): {warning}"))?;
                    }
                    "Cannot enable crypto".to_string()
                }
            }
        }
        Some(Err(failure)) => failure.text,
        None => "Unknown error".to_string(),
    };
    interp.warning(format!("{function}(): Accept failed: {why}"))?;
    Ok(Value::Bool(false))
}

fn stream_socket_pair(interp: &Interp, args: &mut Args) -> Result<Value> {
    use rustix::net::{AddressFamily, Protocol, SocketFlags, SocketType};
    let (domain, kind, protocol) = (args.int(0), args.int(1), args.int(2));
    let number = |n: i64| u32::try_from(n).unwrap_or(u32::MAX);
    let domain = AddressFamily::from_raw(u16::try_from(domain).unwrap_or(u16::MAX));
    let protocol = std::num::NonZeroU32::new(number(protocol)).map(Protocol::from_raw);
    let pair = rustix::net::socketpair(domain, SocketType::from_raw(number(kind)), SocketFlags::CLOEXEC, protocol);
    let (first, second) = match pair {
        Ok(pair) => pair,
        Err(e) => {
            let e = std::io::Error::from(e);
            interp.warning(format!(
                "stream_socket_pair(): Failed to create sockets: [{}]: {}",
                e.raw_os_error().unwrap_or(0),
                super::stream::reason(&e)
            ))?;
            return Ok(Value::Bool(false));
        }
    };
    let context = context::or_default(interp, &args.get(3));
    let ends = [first, second].map(|fd| {
        let mut socket = Socket::new(fd, Kind::Generic, context.clone());
        socket.timeout = seconds(default_timeout(interp));
        socket_resource(interp, socket, b"")
    });
    Ok(Value::array(Array::from_values(ends)))
}

fn stream_socket_get_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let peer = args.bool(1);
    let name = with_socket(interp, args, |socket| socket.name(peer))?.flatten();
    Ok(match name {
        Some(name) if name.first().is_some_and(|&b| b != 0) => text(name),
        _ => Value::Bool(false),
    })
}

fn stream_socket_sendto(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(1).to_vec();
    let flags = args.int_or(2, 0);
    let address = if args.len() > 3 { args.str(3).to_vec() } else { Vec::new() };
    with_socket(interp, args, |_| ())?;
    let to = if address.is_empty() {
        None
    } else {
        let found = socket::split_address(&address)
            .ok()
            .and_then(|(host, port)| socket::resolve(&host, port).ok())
            .and_then(|found| found.first().copied());
        let Some(found) = found else {
            interp.warning(format!(
                "stream_socket_sendto(): Failed to parse `{}' into a valid network address",
                String::from_utf8_lossy(&address)
            ))?;
            return Ok(Value::Bool(false));
        };
        Some(found)
    };
    let sent = with_socket(interp, args, |socket| socket.send_to(&data, to, flags & 1 != 0))?;
    Ok(match sent {
        Some(Ok(count)) => Value::Int(count as i64),
        Some(Err(e)) => {
            interp.warning(format!("stream_socket_sendto(): {}", super::stream::reason(&e)))?;
            Value::Int(-1)
        }
        None => Value::Int(-1),
    })
}

fn stream_socket_recvfrom(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = args.int(1);
    let flags = args.int_or(2, 0);
    with_socket(interp, args, |_| ())?;
    assign(args, 3, Value::Null);
    if length <= 0 {
        return Err(interp.value_error("stream_socket_recvfrom(): Argument #2 ($length) must be greater than 0"));
    }
    // What no datagram or buffer is ever as long as.
    let length = usize::try_from(length).unwrap_or(0).min(1 << 24);
    let received = with_socket(interp, args, |socket| socket.receive_from(length, flags & 1 != 0, flags & 2 != 0))?;
    Ok(match received {
        Some(Ok((data, from))) => {
            assign(args, 3, text(from));
            text(data)
        }
        // Nothing is said about a socket that has nothing to give.
        _ => Value::Bool(false),
    })
}

fn stream_socket_shutdown(interp: &Interp, args: &mut Args) -> Result<Value> {
    let how = args.int(1);
    with_socket(interp, args, |_| ())?;
    if !(0..=2).contains(&how) {
        return Err(interp.value_error(
            "stream_socket_shutdown(): Argument #2 ($mode) must be one of STREAM_SHUT_RD, STREAM_SHUT_WR, or STREAM_SHUT_RDWR",
        ));
    }
    let done = with_socket(interp, args, |socket| socket.shutdown(how))?;
    Ok(Value::Bool(done.unwrap_or(false)))
}

fn stream_socket_enable_crypto(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "stream_socket_enable_crypto";
    let enable = args.bool(1);
    let given = args.non_null(2).map(|v| to_int(&v));
    let resource = args.resource(0);
    let Some(context) = with_socket(interp, args, |socket| socket.context.clone())? else {
        interp.warning(format!("{function}(): This stream does not support SSL/crypto"))?;
        return Ok(Value::Bool(false));
    };
    if !enable {
        with_socket(interp, args, Socket::disable_crypto)?;
        return Ok(Value::Bool(true));
    }
    let method = given.or_else(|| context::option(&context, "ssl", "crypto_method").map(|v| to_int(&v)));
    let Some(method) = method else {
        return Err(interp.value_error(format!(
            "{function}(): Argument #3 ($crypto_method) must be specified when enabling encryption"
        )));
    };
    // A persistent stream cannot take over the callbacks of another.
    if let Some(parent) = args.non_null(3)
        && resource.as_ref().is_some_and(|r| r.kind == "persistent stream")
        && has_callbacks(&parent)
    {
        interp.warning(format!(
            "{function}(): Supplied SSL session stream with callbacks is not supported for persistent streams"
        ))?;
    }
    // The stream is not borrowed while objects are made.
    // `()` stands in for it: a callback of the handshake may not close it.
    let taken = resource.as_ref().and_then(|r| {
        let mut slot = r.data.borrow_mut();
        let taken = slot.take();
        if taken.is_some() {
            *slot = Some(Box::new(()));
        }
        taken
    });
    let Some(mut data) = taken else {
        return Ok(Value::Bool(false));
    };
    let started = match data.downcast_mut::<Stream>().map(|s| &mut s.backend) {
        Some(Backend::Socket(socket)) => start_crypto(interp, function, socket, method),
        _ => Ok(Ok(true)),
    };
    if let Some(resource) = resource {
        resource.data.borrow_mut().replace(data);
    }
    Ok(match started? {
        Ok(true) => Value::Bool(true),
        Ok(false) => Value::Int(0),
        Err(warnings) => {
            // They go the way the stream's context wants its errors to go.
            for warning in warnings {
                let code = match warning.starts_with("Failed setting TLS ALPN") {
                    true => "DecodingFailed",
                    false => "Generic",
                };
                errors::report(interp, &context, code, "tcp_socket/ssl", function, warning, false)?;
            }
            Value::Bool(false)
        }
    })
}

/// Whether the TLS connection of a stream calls back into the script.
fn has_callbacks(stream: &Value) -> bool {
    let Value::Resource(resource) = stream else { return false };
    let Ok(data) = resource.data.try_borrow() else { return false };
    let stream = data.as_ref().and_then(|d| d.downcast_ref::<Stream>());
    matches!(stream.map(|s| &s.backend), Some(Backend::Socket(socket))
        if socket.bound.as_ref().is_some_and(|bound| bound.resumption.has_callbacks()))
}

fn stream_socket_get_crypto_status(interp: &Interp, args: &mut Args) -> Result<Value> {
    let status = with_socket(interp, args, |socket| socket.wanted)?;
    Ok(Value::Int(status.unwrap_or(0)))
}
