//! Making sockets and connecting them: `socket_create`, `_bind`, `_connect`,
//! `_listen`, `_accept`, the names of both ends and closing.
//!
//! Follows `ext/sockets/sockets.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::addresses::{self, ip_text, path_text, AF_INET, AF_INET6, AF_PACKET, AF_UNIX, PATH_ROOM};
use super::{assign, done, failed, new_object, socket_argument, value_error, warn, LastError, Socket};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::file::{close_resource, set_socket_blocking};
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use blitz_sockets::Addr;
use std::os::fd::{AsFd, OwnedFd};

const SOCK_STREAM: i32 = 1;
const SOCK_NONBLOCK: i32 = 0o4000;
const SOCK_CLOEXEC: i32 = 0o2000000;
const SOMAXCONN: i32 = 4096;

pub fn register(table: &mut Table) {
    table.add("socket_create", create);
    table.add("socket_create_pair", create_pair);
    table.add("socket_create_listen", create_listen);
    table.add("socket_accept", accept);
    table.add("socket_bind", bind);
    table.add("socket_connect", connect);
    table.add("socket_listen", listen);
    table.add("socket_close", close);
    table.add("socket_shutdown", shutdown);
    table.add("socket_set_block", |interp, args| set_blocking(interp, args, true));
    table.add("socket_set_nonblock", |interp, args| set_blocking(interp, args, false));
    table.add("socket_getsockname", |interp, args| name(interp, args, false));
    table.add("socket_getpeername", |interp, args| name(interp, args, true));
    table.add("socket_atmark", at_mark);
}

/// Checks the kind of socket asked for, and gives the protocol to use.
fn check_type(interp: &Interp, args: &Args) -> Result<()> {
    let kind = args.int(1) & !i64::from(SOCK_CLOEXEC | SOCK_NONBLOCK);
    if kind > 10 {
        let message = "must be one of SOCK_STREAM, SOCK_DGRAM, SOCK_SEQPACKET, SOCK_RAW, or SOCK_RDM optionally OR'ed with SOCK_CLOEXEC, SOCK_NONBLOCK";
        return Err(value_error(interp, args, 1, message));
    }
    Ok(())
}

/// The warning of a socket that could not be made.
fn not_made(interp: &Interp, args: &Args, message: &str, error: i32) -> Result<Value> {
    interp.state::<LastError>().0.set(error);
    warn(interp, args, message, error)?;
    Ok(Value::Bool(false))
}

fn create(interp: &Interp, args: &mut Args) -> Result<Value> {
    let domain = args.int(0) as i32;
    if ![AF_UNIX, AF_INET6, AF_PACKET, AF_INET].map(i64::from).contains(&args.int(0)) {
        return Err(value_error(interp, args, 0, "must be one of AF_UNIX, AF_PACKET, AF_INET6, or AF_INET"));
    }
    check_type(interp, args)?;
    let mut protocol = args.int(2);
    // Ethernet protocols are given in the network's byte order.
    if domain == AF_PACKET && (0..=i64::from(u16::MAX)).contains(&protocol) {
        protocol = i64::from((protocol as u16).to_be());
    }
    match blitz_sockets::socket(domain, args.int(1) as i32, protocol as i32) {
        Ok(fd) => Ok(Value::Object(new_object(interp, fd, domain)?.0)),
        Err(error) => not_made(interp, args, "Unable to create socket", error),
    }
}

fn create_pair(interp: &Interp, args: &mut Args) -> Result<Value> {
    let domain = args.int(0) as i32;
    if ![AF_INET, AF_INET6, AF_UNIX].map(i64::from).contains(&args.int(0)) {
        return Err(value_error(interp, args, 0, "must be one of AF_UNIX, AF_INET6, or AF_INET"));
    }
    check_type(interp, args)?;
    let (first, second) = match blitz_sockets::socketpair(domain, args.int(1) as i32, args.int(2) as i32) {
        Ok(pair) => pair,
        Err(error) => return not_made(interp, args, "Unable to create socket pair", error),
    };
    let mut pair = Array::new();
    pair.push(Value::Object(new_object(interp, first, domain)?.0));
    pair.push(Value::Object(new_object(interp, second, domain)?.0));
    assign(args, 3, Value::array(pair));
    Ok(Value::Bool(true))
}

fn create_listen(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Ok(port) = u16::try_from(args.int(0)) else {
        return Err(value_error(interp, args, 0, &format!("must be between 0 and {}", u16::MAX)));
    };
    let backlog = if args.len() > 1 { args.int(1) as i32 } else { SOMAXCONN };
    let made = blitz_sockets::socket(AF_INET, SOCK_STREAM, 0)
        .map_err(|error| ("unable to create listening socket", error))
        .and_then(|fd| {
            let address = Addr::V4 { ip: [0; 4], port };
            blitz_sockets::bind(fd.as_fd(), &address).map_err(|error| ("unable to bind to given address", error))?;
            blitz_sockets::listen(fd.as_fd(), backlog).map_err(|error| ("unable to listen on socket", error))?;
            Ok(fd)
        });
    match made {
        Ok(fd) => Ok(Value::Object(new_object(interp, fd, AF_INET)?.0)),
        Err((message, error)) => not_made(interp, args, message, error),
    }
}

fn accept(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    let flags = SOCK_CLOEXEC | if socket.blocking.get() { 0 } else { SOCK_NONBLOCK };
    match blitz_sockets::accept(fd.as_fd(), flags) {
        Ok((accepted, address)) => Ok(Value::Object(new_object(interp, accepted, address.family())?.0)),
        Err(error) => {
            // PHP puts this error on the socket that was to be made.
            interp.state::<LastError>().0.set(error);
            if error != super::EAGAIN {
                warn(interp, args, "unable to accept incoming connection", error)?;
            }
            Ok(Value::Bool(false))
        }
    }
}

/// The path of a Unix socket given as argument `position`.
pub fn unix_path(interp: &Interp, args: &Args, position: usize) -> Result<Addr> {
    let path = args.str(position);
    if path.len() >= PATH_ROOM {
        return Err(value_error(interp, args, position, &format!("must be less than {PATH_ROOM}")));
    }
    Ok(Addr::Unix(path.to_vec()))
}

/// The host given as argument `position`, with `port`, as an address.
pub fn host(interp: &Interp, args: &Args, socket: &Socket, position: usize, port: u16) -> Result<Option<Addr>> {
    let text = args.str(position);
    if text.contains(&0) {
        return Err(value_error(interp, args, position, "must not contain any null bytes"));
    }
    addresses::internet(interp, args, socket, socket.family.get(), &text, port)
}

fn bind(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    let Ok(port) = u16::try_from(args.int(2)) else {
        return Err(value_error(interp, args, 2, &format!("must be between 0 and {}", u16::MAX)));
    };
    let address = match socket.family.get() {
        AF_UNIX => unix_path(interp, args, 1)?,
        AF_INET | AF_INET6 => match host(interp, args, &socket, 1, port)? {
            Some(address) => address,
            None => return Ok(Value::Bool(false)),
        },
        AF_PACKET => Addr::Packet { index: blitz_sockets::interface_index(&args.str(1)).unwrap_or(0) },
        _ => return Err(value_error(interp, args, 0, "must be one of AF_UNIX, AF_PACKET, AF_INET, or AF_INET6")),
    };
    done(interp, args, &socket, "Unable to bind address", blitz_sockets::bind(fd.as_fd(), &address))
}

fn connect(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    let family = socket.family.get();
    let address = match family {
        AF_INET | AF_INET6 => {
            if args.non_null(2).is_none() {
                let name = if family == AF_INET { "AF_INET" } else { "AF_INET6" };
                return Err(value_error(interp, args, 2, &format!("cannot be null when the socket type is {name}")));
            }
            match host(interp, args, &socket, 1, args.int(2) as u16)? {
                Some(address) => address,
                None => return Ok(Value::Bool(false)),
            }
        }
        AF_UNIX => unix_path(interp, args, 1)?,
        _ => return Err(value_error(interp, args, 0, "must be one of AF_UNIX, AF_INET, or AF_INET6")),
    };
    done(interp, args, &socket, "unable to connect", blitz_sockets::connect(fd.as_fd(), &address))
}

fn listen(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    let listened = blitz_sockets::listen(fd.as_fd(), args.int(1) as i32);
    done(interp, args, &socket, "unable to listen on socket", listened)
}

fn close(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    socket.fd.borrow_mut().take();
    let stream = socket.stream.borrow_mut().take();
    if let Some(Value::Resource(resource)) = stream {
        close_resource(interp, &resource)?;
    }
    drop::<std::rc::Rc<OwnedFd>>(fd);
    Ok(Value::Null)
}

fn shutdown(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    let how = if args.len() > 1 { args.int(1) } else { 2 };
    if !(0..=2).contains(&how) {
        return Err(value_error(interp, args, 1, "must be one of SHUT_RD, SHUT_WR or SHUT_RDWR"));
    }
    done(interp, args, &socket, "Unable to shutdown socket", blitz_sockets::shutdown(fd.as_fd(), how as i32))
}

fn set_blocking(interp: &Interp, args: &mut Args, blocking: bool) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    if let Some(Value::Resource(resource)) = &*socket.stream.borrow() {
        set_socket_blocking(resource, blocking);
    }
    match blitz_sockets::set_nonblocking(fd.as_fd(), !blocking) {
        Ok(()) => {
            socket.blocking.set(blocking);
            Ok(Value::Bool(true))
        }
        Err(error) => {
            let message = if blocking { "unable to set blocking mode" } else { "unable to set nonblocking mode" };
            failed(interp, args, &socket, message, error)
        }
    }
}

fn name(interp: &Interp, args: &mut Args, peer: bool) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    let (found, message) = match peer {
        true => (blitz_sockets::getpeername(fd.as_fd()), "unable to retrieve peer name"),
        false => (blitz_sockets::getsockname(fd.as_fd()), "unable to retrieve socket name"),
    };
    let address = match found {
        Ok(address) => address,
        Err(error) => return failed(interp, args, &socket, message, error),
    };
    match &address {
        Addr::V4 { port, .. } | Addr::V6 { port, .. } => {
            assign(args, 1, Value::str(ip_text(&address)));
            assign(args, 2, Value::Int(i64::from(*port)));
        }
        Addr::Unix(path) => assign(args, 1, Value::str(path_text(path).to_vec())),
        // An unnamed Unix socket has only its family.
        Addr::Other(0) if socket.family.get() == AF_UNIX => assign(args, 1, Value::str("")),
        Addr::Packet { index } => {
            let Ok(interface) = blitz_sockets::interface_name(*index) else {
                return Err(interp.error("invalid interface index"));
            };
            assign(args, 1, Value::str(interface));
            assign(args, 2, Value::Int(i64::from(*index)));
        }
        Addr::Other(_) => {
            return Err(value_error(interp, args, 0, "must be one of AF_UNIX, AF_INET, or AF_INET6"));
        }
    }
    Ok(Value::Bool(true))
}

fn at_mark(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    match blitz_sockets::at_mark(fd.as_fd()) {
        Ok(mark) => Ok(Value::Bool(mark)),
        Err(error) => failed(interp, args, &socket, "Unable to apply sockmark", error),
    }
}
