//! The addresses a script writes, looked up as ext/sockets/sockaddr_conv.c
//! does.

use super::{failed, Socket};
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_sockets::Addr;

pub const AF_UNIX: i32 = 1;
pub const AF_INET: i32 = 2;
pub const AF_INET6: i32 = 10;
pub const AF_PACKET: i32 = 17;

/// The room of `sun_path`.
pub const PATH_ROOM: usize = 108;

const AI_V4MAPPED: i32 = 0x8;
const AI_ADDRCONFIG: i32 = 0x20;
const LONGEST_NAME: usize = 255;

/// The number PHP gives a failed host lookup, from `getaddrinfo`'s code.
fn host_error(code: i32) -> i32 {
    let reason = match code {
        -3 => 2,
        -4 => 3,
        -5 => 4,
        _ => 1,
    };
    -10000 - reason
}

fn lookup(
    interp: &Interp,
    args: &Args,
    socket: &Socket,
    host: &[u8],
    family: i32,
    flags: i32,
) -> Result<Option<Addr>> {
    let found = if host.len() > LONGEST_NAME { Err(0) } else { blitz_sockets::resolve(host, None, flags, family, 0, 0) };
    match found {
        Ok(list) => match list.into_iter().next() {
            Some(info) if info.family == family => Ok(Some(info.address)),
            _ => {
                let name = if family == AF_INET { "AF_INET" } else { "AF_INET6" };
                interp.warning(format!(
                    "{}(): Host lookup failed: Non {name} domain returned on {name} socket",
                    args.function.name
                ))?;
                Ok(None)
            }
        },
        Err(code) => {
            failed(interp, args, socket, "Host lookup failed", host_error(code))?;
            Ok(None)
        }
    }
}

/// The address of an IPv4 or IPv6 socket for a host and a port; `None` after a
/// warning.
pub fn internet(interp: &Interp, args: &Args, socket: &Socket, family: i32, host: &[u8], port: u16) -> Result<Option<Addr>> {
    if family == AF_INET {
        let ip = match blitz_sockets::parse_ip4(host) {
            Some(ip) => ip,
            None => match lookup(interp, args, socket, host, AF_INET, 0)? {
                Some(Addr::V4 { ip, .. }) => ip,
                _ => return Ok(None),
            },
        };
        return Ok(Some(Addr::V4 { ip, port }));
    }
    let ip = match blitz_sockets::parse_ip6(host) {
        Some(ip) => ip,
        None => match lookup(interp, args, socket, host, AF_INET6, AI_V4MAPPED | AI_ADDRCONFIG)? {
            Some(Addr::V6 { ip, .. }) => ip,
            _ => return Ok(None),
        },
    };
    let mut scope = 0;
    if let Some(at) = host.iter().position(|&b| b == b'%') {
        let name = &host[at + 1..];
        match std::str::from_utf8(name).ok().and_then(|n| n.trim_start().parse::<i64>().ok()) {
            Some(number) => scope = u32::try_from(number).unwrap_or(0),
            None => scope = interface(interp, args, name)?.unwrap_or(0),
        }
    }
    Ok(Some(Addr::V6 { ip, port, flow: 0, scope }))
}

/// The index of the interface a script names; `None` after a warning.
pub fn interface(interp: &Interp, args: &Args, name: &[u8]) -> Result<Option<u32>> {
    let found = blitz_sockets::interface_index(name);
    if found.is_none() {
        interp.warning(format!(
            "{}(): No interface with name \"{}\" could be found",
            args.function.name,
            String::from_utf8_lossy(name)
        ))?;
    }
    Ok(found)
}

/// An IP address as it is written.
pub fn ip_text(address: &Addr) -> String {
    match address {
        Addr::V4 { ip, .. } => std::net::Ipv4Addr::from(*ip).to_string(),
        Addr::V6 { ip, .. } => std::net::Ipv6Addr::from(*ip).to_string(),
        _ => String::new(),
    }
}

/// The bytes of a path up to its first zero, as C reads it.
pub fn path_text(path: &[u8]) -> &[u8] {
    path.split(|&b| b == 0).next().unwrap_or_default()
}
