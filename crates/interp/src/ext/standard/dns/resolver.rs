//! A stub resolver: one question to the name servers of `/etc/resolv.conf`,
//! over UDP and, for a long answer, TCP (RFC 1035). It tries names as
//! `res_search` of the C library does.

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::time::Duration;

/// Why there is no answer, as `h_errno` tells it.
pub enum Failure {
    /// No such name, or no record of the type.
    NotFound,
    Temporary,
    Refused,
}

impl Failure {
    pub fn message(&self) -> &'static str {
        match self {
            Failure::Refused => "An unexpected server failure occurred.",
            Failure::Temporary => "A temporary server error occurred.",
            Failure::NotFound => "DNS Query failed",
        }
    }
}

struct Configuration {
    servers: Vec<IpAddr>,
    search: Vec<Vec<u8>>,
    dots: usize,
    timeout: Duration,
    attempts: u32,
}

fn configuration() -> Configuration {
    let mut found = Configuration {
        servers: Vec::new(),
        search: Vec::new(),
        dots: 1,
        timeout: Duration::from_secs(5),
        attempts: 2,
    };
    let text = std::fs::read_to_string("/etc/resolv.conf").unwrap_or_default();
    for line in text.lines() {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("nameserver") => found.servers.extend(words.next().and_then(|w| w.parse::<IpAddr>().ok())),
            Some("domain" | "search") => found.search = words.map(|w| w.as_bytes().to_vec()).collect(),
            Some("options") => {
                for option in words {
                    let number = |prefix: &str| option.strip_prefix(prefix).and_then(|n| n.parse::<u32>().ok());
                    if let Some(n) = number("ndots:") {
                        found.dots = n.min(15) as usize;
                    } else if let Some(n) = number("timeout:") {
                        found.timeout = Duration::from_secs(u64::from(n.clamp(1, 30)));
                    } else if let Some(n) = number("attempts:") {
                        found.attempts = n.clamp(1, 5);
                    }
                }
            }
            _ => {}
        }
    }
    if found.servers.is_empty() {
        found.servers.push(IpAddr::from([127, 0, 0, 1]));
    }
    found
}

/// The question for `name`; `None` for a name no question can carry.
fn question(id: u16, name: &[u8], kind: u16) -> Option<Vec<u8>> {
    // The header: recursion wanted, one question.
    let mut out = id.to_be_bytes().to_vec();
    out.extend_from_slice(&[1, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    let name = name.strip_suffix(b".").unwrap_or(name);
    if !name.is_empty() {
        for label in name.split(|&b| b == b'.') {
            if label.is_empty() || label.len() > 63 {
                return None;
            }
            out.push(label.len() as u8);
            out.extend_from_slice(label);
        }
    }
    out.push(0);
    if out.len() > 12 + 255 {
        return None;
    }
    out.extend_from_slice(&kind.to_be_bytes());
    out.extend_from_slice(&[0, 1]);
    Some(out)
}

fn over_udp(server: SocketAddr, question: &[u8], timeout: Duration) -> std::io::Result<Vec<u8>> {
    let local: SocketAddr = if server.is_ipv4() { ([0, 0, 0, 0], 0).into() } else { ([0u16; 8], 0).into() };
    let socket = UdpSocket::bind(local)?;
    socket.set_read_timeout(Some(timeout))?;
    socket.connect(server)?;
    socket.send(question)?;
    let mut answer = vec![0; 65536];
    loop {
        let count = socket.recv(&mut answer)?;
        // An answer to another question is waited past.
        if count >= 12 && answer[..2] == question[..2] {
            answer.truncate(count);
            return Ok(answer);
        }
    }
}

fn over_tcp(server: SocketAddr, question: &[u8], timeout: Duration) -> std::io::Result<Vec<u8>> {
    let mut socket = TcpStream::connect_timeout(&server, timeout)?;
    socket.set_read_timeout(Some(timeout))?;
    socket.write_all(&[&(question.len() as u16).to_be_bytes()[..], question].concat())?;
    let mut length = [0; 2];
    socket.read_exact(&mut length)?;
    let mut answer = vec![0; usize::from(u16::from_be_bytes(length))];
    socket.read_exact(&mut answer)?;
    Ok(answer)
}

/// The whole answer for one name, if it holds records.
fn query(configuration: &Configuration, name: &[u8], kind: u16) -> Result<Vec<u8>, Failure> {
    let id = std::process::id() as u16 ^ std::time::UNIX_EPOCH.elapsed().map_or(0, |t| t.subsec_nanos() as u16);
    let question = question(id, name, kind).ok_or(Failure::Refused)?;
    let mut failure = Failure::Temporary;
    for _ in 0..configuration.attempts {
        for &server in &configuration.servers {
            let server = SocketAddr::new(server, 53);
            let mut answer = over_udp(server, &question, configuration.timeout);
            // Cut off: ask again where there is room.
            if answer.as_ref().is_ok_and(|a| a[2] & 2 != 0) {
                answer = over_tcp(server, &question, configuration.timeout);
            }
            let Ok(answer) = answer else { continue };
            if answer.len() < 12 {
                continue;
            }
            match answer[3] & 15 {
                0 if answer[6..8] != [0, 0] => return Ok(answer),
                0 | 3 => return Err(Failure::NotFound),
                2 => failure = Failure::Temporary,
                _ => failure = Failure::Refused,
            }
        }
    }
    Err(failure)
}

/// Asks for `name`, with the search domains if it is short of dots.
pub fn search(name: &[u8], kind: u16) -> Result<Vec<u8>, Failure> {
    let configuration = configuration();
    let dots = name.iter().filter(|&&b| b == b'.').count();
    let mut names = Vec::new();
    if dots >= configuration.dots {
        names.push(name.to_vec());
    }
    if !name.ends_with(b".") {
        names.extend(configuration.search.iter().map(|domain| [name, b".", domain].concat()));
    }
    if dots < configuration.dots {
        names.push(name.to_vec());
    }
    let mut failure = Failure::NotFound;
    for name in names {
        match query(&configuration, &name, kind) {
            Ok(answer) => return Ok(answer),
            Err(Failure::NotFound) => {}
            Err(other) => failure = other,
        }
    }
    Err(failure)
}

/// The name at `at` as `dn_expand` writes it, and where what follows it
/// starts.
pub fn expand(answer: &[u8], mut at: usize) -> Option<(Vec<u8>, usize)> {
    let mut name = Vec::new();
    let mut next = None;
    let mut jumps = 0;
    loop {
        let length = usize::from(*answer.get(at)?);
        match length >> 6 {
            0 if length == 0 => return Some((name, next.unwrap_or(at + 1))),
            0 => {
                if !name.is_empty() {
                    name.push(b'.');
                }
                for &byte in answer.get(at + 1..at + 1 + length)? {
                    match byte {
                        b'"' | b'.' | b';' | b'\\' | b'(' | b')' | b'@' | b'$' => name.extend([b'\\', byte]),
                        0x21..=0x7e => name.push(byte),
                        _ => name.extend(format!("\\{byte:03}").into_bytes()),
                    }
                }
                at += 1 + length;
            }
            // A pointer back into the answer.
            3 => {
                next.get_or_insert(at + 2);
                at = (length & 63) << 8 | usize::from(*answer.get(at + 1)?);
                jumps += 1;
                if jumps > 64 || name.len() > 1024 {
                    return None;
                }
            }
            _ => return None,
        }
    }
}
