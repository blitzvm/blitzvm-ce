//! A socket stream: connecting, listening, and reading and writing through a
//! read buffer. Follows php-src 8.6 main/streams/xp_socket.c and
//! main/network.c (BSD-3-Clause, The PHP Group and Contributors).

use super::stream::reason;
use super::crypto::Early;
use super::tls::Server;
use super::tls_session::Bound;
use crate::control::Unwind;
use blitz_openssl::openssl::ssl::{ErrorCode, MidHandshakeSslStream, ShutdownState, SslStream};
use blitz_runtime::{Resource, Value};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use rustix::net::{self as sys, sockopt, RecvFlags, SendFlags, SocketAddrAny, SocketAddrUnix};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, ToSocketAddrs};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// What a socket was made as, which `stream_get_meta_data` names.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Tcp,
    Udp,
    Unix,
    Udg,
    /// From `stream_socket_pair`.
    Generic,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            // The openssl extension takes over tcp://.
            Kind::Tcp => "tcp_socket/ssl",
            Kind::Udp => "udp_socket",
            Kind::Unix => "unix_socket",
            Kind::Udg => "udg_socket",
            Kind::Generic => "generic_socket",
        }
    }

    pub fn is_local(self) -> bool {
        matches!(self, Kind::Unix | Kind::Udg)
    }

    fn socket_type(self) -> sys::SocketType {
        match self {
            Kind::Udp | Kind::Udg => sys::SocketType::DGRAM,
            _ => sys::SocketType::STREAM,
        }
    }
}

/// The descriptor as the TLS library reads and writes it.
pub struct Wire(pub Rc<OwnedFd>);

impl Read for Wire {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        Ok(sys::recv(&self.0, buffer, RecvFlags::empty())?.1)
    }
}

impl Write for Wire {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        Ok(sys::send(&self.0, data, SendFlags::NOSIGNAL)?)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub enum Crypto {
    Off,
    /// A handshake that a non-blocking socket has to come back to.
    Waiting(Box<MidHandshakeSslStream<Wire>>),
    /// Early data that a non-blocking socket has to come back to.
    Early(Box<Early>),
    On(Box<SslStream<Wire>>),
}

pub struct Socket {
    pub fd: Rc<OwnedFd>,
    pub kind: Kind,
    pub crypto: Crypto,
    pub blocking: bool,
    /// How long a blocking read or write waits; `None` without limit.
    pub timeout: Option<Duration>,
    pub timed_out: bool,
    /// What has been received and not yet read.
    pub buffer: Vec<u8>,
    /// How many bytes have ever been received, for progress notifications.
    pub received: u64,
    /// A listening or merely bound socket of a server.
    pub server: bool,
    /// The stream context, for the `socket` and `ssl` options.
    pub context: Value,
    /// The host a client asked for, which its certificate must name.
    pub host: String,
    /// The crypto method of an ssl:// or tls:// socket, for what it accepts.
    pub secure: Option<i64>,
    /// How long connecting, and a handshake after it, may take.
    pub connect_timeout: Option<Duration>,
    /// `STREAM_CRYPTO_STATUS_*`: what the last TLS read or write waits for.
    pub wanted: i64,
    /// What a TLS connection keeps of its context's options.
    pub bound: Option<Box<Bound>>,
    /// The one TLS context of a listening socket and of what it accepts.
    pub shared: Option<Rc<Server>>,
    /// The resource the stream will have, when a callback had to be given it.
    pub reserved: Option<Rc<Resource>>,
    pub persistent: bool,
}

/// Why a socket could not be made: what `$errno` and `$errstr` get.
pub struct Failure {
    pub code: i32,
    pub text: String,
    /// Warnings of their own, given before the usual one.
    pub warnings: Vec<String>,
    /// An exception to raise once the failure has been reported.
    pub thrown: Option<Unwind>,
}

impl Failure {
    pub fn new(text: impl Into<String>) -> Failure {
        Failure { code: 0, text: text.into(), warnings: Vec::new(), thrown: None }
    }

    fn system(error: impl Into<io::Error>) -> Failure {
        let error = error.into();
        let code = error.raw_os_error().unwrap_or(0);
        Failure { code, ..Failure::new(reason(&error)) }
    }
}

const ETIMEDOUT: i32 = 110;

/// Waits for the descriptor; `false` when the time runs out first.
pub fn wait(fd: BorrowedFd, events: PollFlags, timeout: Option<Duration>) -> bool {
    let deadline = timeout.and_then(|t| Instant::now().checked_add(t));
    loop {
        let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
        let left = left.map(|d| Timespec { tv_sec: d.as_secs() as i64, tv_nsec: i64::from(d.subsec_nanos()) as _ });
        let mut fds = [PollFd::from_borrowed_fd(fd, events)];
        match poll(&mut fds, left.as_ref()) {
            Ok(count) => return count > 0,
            Err(rustix::io::Errno::INTR) => {}
            Err(_) => return true,
        }
    }
}

/// The settings of a context that apply to a socket before it is bound or
/// connected.
#[derive(Default)]
pub struct Options {
    pub backlog: Option<i64>,
    pub reuse_address: Option<bool>,
    pub reuse_port: bool,
    pub broadcast: bool,
    pub nodelay: bool,
    pub keepalive: bool,
    pub v6only: Option<bool>,
    pub linger: Option<i64>,
    pub receive_buffer: Option<i64>,
    pub send_buffer: Option<i64>,
    pub keep_idle: Option<i64>,
    pub keep_interval: Option<i64>,
    pub keep_count: Option<i64>,
    /// `bindto`: the local address of a client.
    pub bind_to: Option<Vec<u8>>,
}

impl Options {
    fn check(&self) -> Result<(), Failure> {
        for (name, size) in [("so_rcvbuf", self.receive_buffer), ("so_sndbuf", self.send_buffer)] {
            if size.is_some_and(|size| size < 1 || size > i64::from(i32::MAX)) {
                return Err(Failure::new(format!("{name} context option must be between 1 and {}", i32::MAX)));
            }
        }
        Ok(())
    }

    /// An option the system refuses is left as it was.
    fn apply(&self, fd: &OwnedFd, kind: Kind, connecting: bool) {
        let seconds = |n: i64| Duration::from_secs(u64::try_from(n).unwrap_or(0));
        if let Some(size) = self.receive_buffer {
            let _ = sockopt::set_socket_recv_buffer_size(fd, size as usize);
        }
        if let Some(size) = self.send_buffer {
            let _ = sockopt::set_socket_send_buffer_size(fd, size as usize);
        }
        if self.broadcast && kind == Kind::Udp {
            let _ = sockopt::set_socket_broadcast(fd, true);
        }
        if kind != Kind::Tcp {
            return;
        }
        // A listening socket keeps its delay; an accepted one does not.
        if self.nodelay && connecting {
            let _ = sockopt::set_tcp_nodelay(fd, true);
        }
        if self.keepalive {
            let _ = sockopt::set_socket_keepalive(fd, true);
        }
        if let Some(linger) = self.linger {
            let linger = (linger > 0).then(|| seconds(linger.min(i64::from(u16::MAX))));
            let _ = sockopt::set_socket_linger(fd, linger);
        }
        if let Some(n) = self.keep_idle {
            let _ = sockopt::set_tcp_keepidle(fd, seconds(n));
        }
        if let Some(n) = self.keep_interval {
            let _ = sockopt::set_tcp_keepintvl(fd, seconds(n));
        }
        if let Some(n) = self.keep_count {
            let _ = sockopt::set_tcp_keepcnt(fd, u32::try_from(n).unwrap_or(0));
        }
    }
}

/// A port as `strtol` takes it: the digits in front.
fn port(text: &str) -> Option<u16> {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits.bytes().position(|b| !b.is_ascii_digit()).unwrap_or(digits.len());
    let number: i64 = digits[..end].parse().unwrap_or(if end == 0 { 0 } else { i64::MAX });
    u16::try_from(sign * number).ok()
}

/// `host:port` or `[v6]:port`.
pub fn split_address(name: &[u8]) -> Result<(String, u16), Failure> {
    if name.contains(&0) {
        return Err(Failure::new("The hostname must not contain null bytes"));
    }
    let name = String::from_utf8_lossy(name);
    let bad_port = || Failure::new(format!("Failed to parse port of address \"{name}\""));
    // A bracket alone is no IPv6 address.
    if let Some(rest) = name.strip_prefix('[').filter(|_| name.len() > 1) {
        let Some((host, after)) = rest.split_once("]:") else {
            return Err(Failure::new(format!("Failed to parse IPv6 address \"{name}\"")));
        };
        return Ok((host.to_string(), port(after).ok_or_else(bad_port)?));
    }
    // The last byte is no place for the colon.
    match name.char_indices().find(|&(at, c)| c == ':' && at + 1 < name.len()) {
        Some((at, _)) => Ok((name[..at].to_string(), port(&name[at + 1..]).ok_or_else(bad_port)?)),
        None => Err(Failure::new(format!("Failed to parse address \"{name}\""))),
    }
}

pub fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>, Failure> {
    let failed = |why: &str| {
        let text = format!("php_network_getaddresses: getaddrinfo for {host} failed: {why}");
        Failure { warnings: vec![text.clone()], ..Failure::new(text) }
    };
    match (host, port).to_socket_addrs() {
        Ok(found) => Ok(found.collect()),
        Err(e) => {
            let text = e.to_string();
            Err(failed(text.strip_prefix("failed to lookup address information: ").unwrap_or(&text)))
        }
    }
}

fn unix_address(path: &[u8]) -> Result<SocketAddrUnix, Failure> {
    // A longer path is cut to what the address holds.
    let made = match path.first() {
        Some(0) => SocketAddrUnix::new_abstract_name(&path[1..path.len().min(108)]),
        _ => SocketAddrUnix::new(&path[..path.len().min(107)]),
    };
    made.map_err(Failure::system)
}

/// The text of an address: `ip:port`, `[ip]:port` or a path.
pub fn address_text(address: &SocketAddrAny) -> Vec<u8> {
    if let Ok(address) = SocketAddr::try_from(address.clone()) {
        return address.to_string().into_bytes();
    }
    let Ok(local) = SocketAddrUnix::try_from(address.clone()) else {
        return Vec::new();
    };
    match (local.path_bytes(), local.abstract_name()) {
        (Some(path), _) => path.to_vec(),
        (None, Some(name)) => [&[0], name].concat(),
        (None, None) => Vec::new(),
    }
}

fn open(family: sys::AddressFamily, kind: Kind) -> Result<OwnedFd, Failure> {
    sys::socket_with(family, kind.socket_type(), sys::SocketFlags::CLOEXEC, None).map_err(Failure::system)
}

/// Connects a socket, waiting at most `timeout`; `later` leaves it to
/// finish by itself.
fn connect_to(
    fd: &OwnedFd,
    address: &impl sys::addr::SocketAddrArg,
    timeout: Option<Duration>,
    later: bool,
) -> Result<(), Failure> {
    let _ = rustix::io::ioctl_fionbio(fd, true);
    match sys::connect(fd, address) {
        Ok(()) => {}
        Err(rustix::io::Errno::INPROGRESS) if later => return Ok(()),
        Err(rustix::io::Errno::INPROGRESS) => {
            if !wait(fd.as_fd(), PollFlags::IN | PollFlags::OUT, timeout) {
                return Err(Failure::system(io::Error::from_raw_os_error(ETIMEDOUT)));
            }
            sockopt::socket_error(fd).map_err(Failure::system)?.map_err(Failure::system)?;
        }
        Err(e) => return Err(Failure::system(e)),
    }
    if !later {
        let _ = rustix::io::ioctl_fionbio(fd, false);
    }
    Ok(())
}

impl Socket {
    pub fn new(fd: OwnedFd, kind: Kind, context: Value) -> Socket {
        Socket {
            fd: Rc::new(fd),
            kind,
            crypto: Crypto::Off,
            blocking: true,
            timeout: Some(Duration::from_secs(60)),
            timed_out: false,
            buffer: Vec::new(),
            received: 0,
            server: false,
            context,
            host: String::new(),
            secure: None,
            connect_timeout: Some(Duration::from_secs(60)),
            wanted: 0,
            bound: None,
            shared: None,
            reserved: None,
            persistent: false,
        }
    }

    /// A client of `name`; the second value lists what only warns.
    pub fn connect(
        kind: Kind,
        name: &[u8],
        options: &Options,
        timeout: Option<Duration>,
        later: bool,
        context: Value,
    ) -> Result<(Socket, Vec<String>), Failure> {
        let mut warnings = Vec::new();
        if kind.is_local() {
            let fd = open(sys::AddressFamily::UNIX, kind)?;
            connect_to(&fd, &unix_address(name)?, timeout, later)?;
            return Ok((Socket::new(fd, kind, context), warnings));
        }
        let (host, port) = split_address(name)?;
        options.check()?;
        let local = match &options.bind_to {
            Some(text) => Some(split_address(text)?),
            None => None,
        };
        let deadline = timeout.and_then(|t| Instant::now().checked_add(t));
        let mut last = Failure::new("Unknown error");
        for address in resolve(&host, port)? {
            let family = if address.is_ipv4() { sys::AddressFamily::INET } else { sys::AddressFamily::INET6 };
            // A local address of one family cannot serve the other.
            if address.is_ipv6() && local.as_ref().is_some_and(|(host, _)| !host.contains(':')) {
                continue;
            }
            let fd = open(family, kind)?;
            if let Some((host, port)) = &local
                && !(address.is_ipv4() && (host.contains(':') || host == "0"))
            {
                match host.parse::<std::net::IpAddr>() {
                    Ok(ip) if ip.is_ipv4() == address.is_ipv4() => {
                        if let Err(e) = sys::bind(&fd, &SocketAddr::new(ip, *port)) {
                            warnings.push(format!(
                                "Failed to bind to '{host}:{port}', system said: {}",
                                reason(&e.into())
                            ));
                        }
                    }
                    _ => warnings.push(format!("Invalid IP Address: {host}")),
                }
            }
            options.apply(&fd, kind, true);
            let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
            match connect_to(&fd, &address, left, later) {
                Ok(()) => {
                    let mut socket = Socket::new(fd, kind, context);
                    socket.host = host;
                    return Ok((socket, warnings));
                }
                Err(failure) => last = failure,
            }
        }
        Err(last)
    }

    /// A socket bound to `name`.
    pub fn bind(kind: Kind, name: &[u8], options: &Options, context: Value) -> Result<Socket, Failure> {
        // The error number of a failed bind is not passed on.
        let unnumbered = |mut failure: Failure| {
            failure.code = 0;
            failure
        };
        let server = |fd: OwnedFd| {
            let mut socket = Socket::new(fd, kind, context.clone());
            socket.server = true;
            socket
        };
        if kind.is_local() {
            let fd = open(sys::AddressFamily::UNIX, kind)?;
            sys::bind(&fd, &unix_address(name)?).map_err(|e| unnumbered(Failure::system(e)))?;
            return Ok(server(fd));
        }
        let (host, port) = split_address(name)?;
        options.check()?;
        let mut last = Failure::new("Unknown error");
        for address in resolve(&host, port)? {
            let family = if address.is_ipv4() { sys::AddressFamily::INET } else { sys::AddressFamily::INET6 };
            let fd = open(family, kind)?;
            if options.reuse_address != Some(false) {
                let _ = sockopt::set_socket_reuseaddr(&fd, true);
            }
            if let Some(only) = options.v6only
                && address.is_ipv6()
            {
                let _ = sockopt::set_ipv6_v6only(&fd, only);
            }
            if options.reuse_port {
                let _ = sockopt::set_socket_reuseport(&fd, true);
            }
            options.apply(&fd, kind, false);
            match sys::bind(&fd, &address) {
                Ok(()) => return Ok(server(fd)),
                Err(e) => last = unnumbered(Failure::system(e)),
            }
        }
        Err(last)
    }

    pub fn listen(&self, backlog: i64) -> Result<(), Failure> {
        let backlog = i32::try_from(backlog).unwrap_or(i32::MAX);
        sys::listen(&self.fd, backlog).map_err(|e| {
            let mut failure = Failure::system(e);
            failure.code = 0;
            failure
        })
    }

    /// The next connection and the address it comes from.
    pub fn accept(&self, timeout: Option<Duration>) -> Result<(Socket, Vec<u8>), Failure> {
        if !wait(self.fd.as_fd(), PollFlags::IN, timeout) {
            return Err(Failure::system(io::Error::from_raw_os_error(ETIMEDOUT)));
        }
        let (fd, peer) = sys::acceptfrom_with(&self.fd, sys::SocketFlags::CLOEXEC).map_err(Failure::system)?;
        let mut socket = Socket::new(fd, self.kind, self.context.clone());
        socket.timeout = self.timeout;
        socket.secure = self.secure;
        socket.connect_timeout = self.connect_timeout;
        socket.shared = self.shared.clone();
        Ok((socket, peer.map_or_else(Vec::new, |a| address_text(&a))))
    }

    /// The name of this end, or of the other.
    pub fn name(&self, peer: bool) -> Option<Vec<u8>> {
        let address = match peer {
            true => sys::getpeername(&self.fd).ok()??,
            false => sys::getsockname(&self.fd).ok()?,
        };
        Some(address_text(&address))
    }

    pub fn set_blocking(&mut self, blocking: bool) -> bool {
        let done = rustix::io::ioctl_fionbio(&self.fd, !blocking).is_ok();
        if done {
            self.blocking = blocking;
        }
        done
    }

    /// Bytes the TLS library holds that have not been taken.
    pub fn pending(&self) -> usize {
        match &self.crypto {
            Crypto::On(tls) => tls.ssl().pending(),
            _ => 0,
        }
    }

    /// One receive into the buffer, at most `chunk` bytes. `had_data` says
    /// that the caller has something to give already and need not wait.
    /// `Err` when the time runs out or the connection fails.
    fn fill(&mut self, chunk: usize, had_data: bool, eof: &mut bool) -> Result<(), ()> {
        let mut flags = RecvFlags::empty();
        if self.blocking {
            let dont_wait = had_data || self.timeout == Some(Duration::ZERO);
            if dont_wait || self.timeout.is_some() {
                flags = RecvFlags::DONTWAIT;
            }
            if !dont_wait && self.pending() == 0 {
                self.timed_out = false;
                if !wait(self.fd.as_fd(), PollFlags::IN, self.timeout) {
                    self.timed_out = true;
                    return Err(());
                }
            }
        }
        let mut data = vec![0; chunk.max(1)];
        let count = match &mut self.crypto {
            Crypto::On(tls) => {
                // The library has no flag for not waiting.
                if self.blocking && flags.contains(RecvFlags::DONTWAIT) && tls.ssl().pending() == 0 {
                    if !wait(self.fd.as_fd(), PollFlags::IN, Some(Duration::ZERO)) {
                        return Ok(());
                    }
                }
                let read = tls.ssl_read(&mut data);
                // Once something can be given, nothing is waited for.
                self.wanted = read.as_ref().err().filter(|_| !had_data).map_or(0, |e| crypto_status(e.code()));
                match read {
                    Ok(count) => count,
                    Err(e) if matches!(e.code(), ErrorCode::WANT_READ | ErrorCode::WANT_WRITE) => return Ok(()),
                    Err(e) => {
                        *eof = true;
                        return match e.code() {
                            ErrorCode::ZERO_RETURN => Ok(()),
                            _ => Err(()),
                        };
                    }
                }
            }
            _ => match sys::recv(&self.fd, &mut data, flags) {
                Ok((_, count)) => count,
                Err(rustix::io::Errno::AGAIN | rustix::io::Errno::INTR) => return Ok(()),
                Err(_) => {
                    *eof = true;
                    return Err(());
                }
            },
        };
        if count == 0 {
            *eof = true;
        }
        data.truncate(count);
        self.received += count as u64;
        self.buffer.append(&mut data);
        Ok(())
    }

    fn take(&mut self, length: usize) -> Vec<u8> {
        let rest = self.buffer.split_off(length.min(self.buffer.len()));
        std::mem::replace(&mut self.buffer, rest)
    }

    /// What is buffered, and if more is wanted what one receive gives.
    pub fn read(&mut self, buffer: &mut [u8], chunk: usize, eof: &mut bool) -> io::Result<usize> {
        let mut out = self.take(buffer.len());
        if out.len() < buffer.len() {
            let had_data = !out.is_empty();
            match self.fill(chunk, had_data, eof) {
                Ok(()) => out.extend(self.take(buffer.len() - out.len())),
                Err(()) if had_data => {}
                // Nothing is said about a socket that cannot be read.
                Err(()) => return Err(io::Error::other("")),
            }
        }
        buffer[..out.len()].copy_from_slice(&out);
        Ok(out.len())
    }

    /// Up to a newline, at most `limit` bytes.
    pub fn read_line(&mut self, limit: usize, chunk: usize, eof: &mut bool) -> Option<Vec<u8>> {
        let mut line = Vec::new();
        while line.len() < limit {
            if !self.buffer.is_empty() {
                let room = limit - line.len();
                let newline = self.buffer.iter().take(room).position(|&b| b == b'\n');
                let part = self.take(newline.map_or(room, |at| at + 1));
                line.extend(part);
                if newline.is_some() {
                    break;
                }
            } else if *eof || self.fill(chunk, false, eof).is_err() || self.buffer.is_empty() {
                break;
            }
        }
        (!line.is_empty()).then_some(line)
    }

    /// A record of `stream_get_line`: up to the delimiter, which is taken
    /// and left out. Nothing is taken while it may still arrive.
    pub fn read_record(&mut self, limit: usize, delimiter: &[u8], chunk: usize, eof: &mut bool) -> Option<Vec<u8>> {
        let find = |data: &[u8]| {
            let data = &data[..data.len().min(limit)];
            (!delimiter.is_empty()).then(|| data.windows(delimiter.len()).position(|w| w == delimiter)).flatten()
        };
        let mut found = find(&self.buffer);
        while found.is_none() && self.buffer.len() < limit {
            let before = self.buffer.len();
            if *eof || self.fill(chunk, false, eof).is_err() || self.buffer.len() == before {
                break;
            }
            found = find(&self.buffer);
        }
        if let Some(at) = found {
            let record = self.take(at);
            self.take(delimiter.len());
            return Some(record);
        }
        if self.buffer.len() < limit && !*eof || self.buffer.is_empty() {
            return None;
        }
        Some(self.take(limit))
    }

    /// Sends everything, or what a non-blocking socket takes. An error is
    /// given only when nothing was sent.
    pub fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut sent = 0;
        while sent < data.len() {
            let dont_wait = self.blocking && self.timeout.is_some();
            let written = match &mut self.crypto {
                Crypto::On(tls) => {
                    let written = tls.ssl_write(&data[sent..]);
                    self.wanted = written.as_ref().err().map_or(0, |e| crypto_status(e.code()));
                    match written {
                        Ok(count) => Ok(count),
                        Err(e) if matches!(e.code(), ErrorCode::WANT_READ | ErrorCode::WANT_WRITE) => {
                            Err(rustix::io::Errno::AGAIN.into())
                        }
                        Err(e) => Err(e.into_io_error().unwrap_or_else(|_| io::Error::from_raw_os_error(32))),
                    }
                }
                _ => {
                    let flags = match dont_wait {
                        true => SendFlags::NOSIGNAL | SendFlags::DONTWAIT,
                        false => SendFlags::NOSIGNAL,
                    };
                    sys::send(&self.fd, &data[sent..], flags).map_err(io::Error::from)
                }
            };
            match written {
                Ok(0) => break,
                Ok(count) => sent += count,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    if !self.blocking {
                        break;
                    }
                    self.timed_out = false;
                    if !wait(self.fd.as_fd(), PollFlags::OUT, self.timeout) {
                        self.timed_out = true;
                        break;
                    }
                }
                Err(e) if sent == 0 => return Err(e),
                Err(_) => break,
            }
        }
        Ok(sent)
    }

    /// `stream_socket_sendto`, past the TLS layer.
    pub fn send_to(&self, data: &[u8], to: Option<SocketAddr>, out_of_band: bool) -> io::Result<usize> {
        let mut flags = SendFlags::NOSIGNAL;
        if out_of_band {
            flags |= SendFlags::OOB;
        }
        Ok(match to {
            Some(address) => sys::sendto(&self.fd, data, flags, &address)?,
            None => sys::send(&self.fd, data, flags)?,
        })
    }

    /// At most `length` bytes and where they are from. What is buffered is
    /// given first, without an address.
    pub fn receive_from(
        &mut self,
        length: usize,
        out_of_band: bool,
        peek: bool,
    ) -> io::Result<(Vec<u8>, Vec<u8>)> {
        if !out_of_band && !self.buffer.is_empty() {
            let length = length.min(self.buffer.len());
            let data = match peek {
                true => self.buffer[..length].to_vec(),
                false => self.take(length),
            };
            return Ok((data, Vec::new()));
        }
        let mut flags = RecvFlags::empty();
        if out_of_band {
            flags |= RecvFlags::OOB;
        }
        if peek {
            flags |= RecvFlags::PEEK;
        }
        let mut data = vec![0; length];
        let (count, _, from) = sys::recvfrom(&self.fd, data.as_mut_slice(), flags)?;
        data.truncate(count);
        Ok((data, from.map_or_else(Vec::new, |from| address_text(&from))))
    }

    pub fn shutdown(&self, how: i64) -> bool {
        let how = match how {
            0 => sys::Shutdown::Read,
            1 => sys::Shutdown::Write,
            _ => sys::Shutdown::Both,
        };
        sys::shutdown(&self.fd, how).is_ok()
    }

    /// Whether the other end is still there, which `feof` asks.
    pub fn alive(&self) -> bool {
        if self.server && !wait(self.fd.as_fd(), PollFlags::IN | PollFlags::PRI, Some(Duration::ZERO)) {
            return true;
        }
        let mut byte = [0];
        match sys::recv(&self.fd, &mut byte, RecvFlags::PEEK | RecvFlags::DONTWAIT) {
            Ok((_, count)) => count > 0,
            Err(e) => matches!(e, rustix::io::Errno::AGAIN | rustix::io::Errno::MSGSIZE),
        }
    }
}

pub fn crypto_status(code: ErrorCode) -> i64 {
    match code {
        ErrorCode::WANT_READ => 1,
        ErrorCode::WANT_WRITE => 2,
        _ => 0,
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        // The other end is told that nothing more comes. A failure only
        // means it has gone already.
        if let Crypto::On(tls) = &mut self.crypto
            && !tls.get_shutdown().contains(ShutdownState::SENT)
        {
            let _ = tls.shutdown();
        }
    }
}
