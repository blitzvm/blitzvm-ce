//! Reading and writing: `socket_read`, `_write`, `_recv`, `_send`,
//! `_recvfrom` and `_sendto`.
//!
//! Follows `ext/sockets/sockets.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::addresses::{ip_text, path_text, AF_INET, AF_INET6, AF_PACKET, AF_UNIX, PATH_ROOM};
use super::open::{host, unix_path};
use super::{assign, failed, socket_argument, value_error, LastError, EAGAIN};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
use blitz_sockets::Addr;
use std::os::fd::{AsFd, BorrowedFd};

const NORMAL_READ: i64 = 1;
const ECONNRESET: i32 = 104;
/// MSG_OOB, PEEK, WAITALL, DONTWAIT, ERRQUEUE and CMSG_CLOEXEC.
const PACKET_FLAGS: i64 = 0x1 | 0x2 | 0x100 | 0x40 | 0x2000 | 0x4000_0000;

pub fn register(table: &mut Table) {
    table.add("socket_read", read);
    table.add("socket_write", write);
    table.add("socket_recv", recv);
    table.add("socket_send", send);
    table.add("socket_recvfrom", recvfrom);
    table.add("socket_sendto", sendto);
}

/// A line: bytes up to and with a newline or return, at most `length`.
fn read_line(fd: BorrowedFd, length: usize, blocking: bool) -> blitz_sockets::Result<Vec<u8>> {
    let mut line = Vec::new();
    let mut nothing = 0;
    while line.len() < length {
        match blitz_sockets::recv(fd, 1, 0) {
            Ok((byte, _)) if !byte.is_empty() => {
                line.push(byte[0]);
                if matches!(byte[0], b'\n' | b'\r') {
                    break;
                }
            }
            Ok(_) => {
                nothing += 1;
                if !blocking && nothing >= 1 {
                    break;
                }
                // The other end has closed.
                if nothing >= 200 {
                    return Err(ECONNRESET);
                }
            }
            Err(EAGAIN) if !line.is_empty() => break,
            Err(error) => return Err(error),
        }
    }
    Ok(line)
}

fn read(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    let length = args.int(1);
    if length <= 0 || length == i64::MAX {
        return Ok(Value::Bool(false));
    }
    let length = length as usize;
    let read = match args.len() > 2 && args.int(2) == NORMAL_READ {
        true => read_line(fd.as_fd(), length, socket.blocking.get()),
        false => blitz_sockets::recv(fd.as_fd(), length, 0).map(|(data, _)| data),
    };
    match read {
        Ok(data) => Ok(Value::str(data)),
        // Nothing to read yet is not worth a warning.
        Err(EAGAIN) => {
            socket.error.set(EAGAIN);
            interp.state::<LastError>().0.set(EAGAIN);
            Ok(Value::Bool(false))
        }
        Err(error) => failed(interp, args, &socket, "unable to read from socket", error),
    }
}

/// The first `length` bytes of the argument `data`, or all of it.
fn part(data: &[u8], length: i64) -> &[u8] {
    &data[..data.len().min(length as usize)]
}

fn write(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    let data = args.str(1);
    let length = match args.non_null(2) {
        Some(_) => args.int(2),
        None => data.len() as i64,
    };
    if length < 0 {
        return Err(value_error(interp, args, 2, "must be greater than or equal to 0"));
    }
    match blitz_sockets::write(fd.as_fd(), part(&data, length)) {
        Ok(written) => Ok(Value::Int(written as i64)),
        Err(error) => failed(interp, args, &socket, "unable to write to socket", error),
    }
}

fn send(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    let (data, length) = (args.str(1), args.int(2));
    if length < 0 {
        return Err(value_error(interp, args, 2, "must be greater than or equal to 0"));
    }
    match blitz_sockets::send(fd.as_fd(), part(&data, length), args.int(3) as i32) {
        Ok(sent) => Ok(Value::Int(sent as i64)),
        Err(error) => failed(interp, args, &socket, "Unable to write to socket", error),
    }
}

fn recv(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    let length = args.int(2);
    if length <= 0 || length == i64::MAX {
        return Ok(Value::Bool(false));
    }
    match blitz_sockets::recv(fd.as_fd(), length as usize, args.int(3) as i32) {
        Ok((data, count)) => {
            assign(args, 1, if count == 0 { Value::Null } else { Value::str(data) });
            Ok(Value::Int(count as i64))
        }
        Err(error) => {
            assign(args, 1, Value::Null);
            failed(interp, args, &socket, "Unable to read from socket", error)
        }
    }
}

fn recvfrom(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    let (length, flags, family) = (args.int(2), args.int(3), socket.family.get());
    if family == AF_PACKET && flags & !PACKET_FLAGS != 0 {
        let message = "must be a combination of MSG_OOB, MSG_PEEK, MSG_WAITALL, MSG_DONTWAIT, MSG_ERRQUEUE, and MSG_CMSG_CLOEXEC for AF_PACKET sockets";
        return Err(value_error(interp, args, 3, message));
    }
    if length <= 0 || length == i64::MAX {
        return Ok(Value::Bool(false));
    }
    if ![AF_UNIX, AF_INET, AF_INET6, AF_PACKET].contains(&family) {
        return Err(value_error(interp, args, 0, "must be one of AF_UNIX, AF_PACKET, AF_INET, or AF_INET6"));
    }
    if matches!(family, AF_INET | AF_INET6) && args.len() < 6 {
        let text = "socket_recvfrom() expects exactly 6 arguments when argument #1 ($socket) is of type AF_INET or AF_INET6";
        return Err(interp.throw_new("ArgumentCountError", text.to_string()));
    }
    let (data, count, from) = match blitz_sockets::recvfrom(fd.as_fd(), length as usize, flags as i32) {
        Ok(received) => received,
        Err(error) => return failed(interp, args, &socket, "Unable to recvfrom", error),
    };
    assign(args, 1, Value::str(data));
    match &from {
        Addr::V4 { port, .. } | Addr::V6 { port, .. } => {
            assign(args, 4, Value::str(ip_text(&from)));
            assign(args, 5, Value::Int(i64::from(*port)));
        }
        Addr::Packet { index } => {
            let name = match blitz_sockets::interface_name(*index) {
                Ok(name) => name,
                Err(error) => return failed(interp, args, &socket, "unable to get the interface name", error),
            };
            assign(args, 4, Value::str(name));
            assign(args, 5, Value::Int(i64::from(*index)));
        }
        Addr::Unix(path) => assign(args, 4, Value::str(path_text(path).to_vec())),
        // A sender without an address leaves it as it was prepared.
        Addr::Other(_) => match family {
            AF_INET => {
                assign(args, 4, Value::str("0.0.0.0"));
                assign(args, 5, Value::Int(0));
            }
            AF_INET6 => {
                assign(args, 4, Value::str("::"));
                assign(args, 5, Value::Int(0));
            }
            _ => assign(args, 4, Value::str("")),
        },
    }
    Ok(Value::Int(count as i64))
}

fn sendto(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    let family = socket.family.get();
    let port = args.non_null(5).map(|_| args.int(5));
    if family != AF_PACKET && port.is_some_and(|port| u16::try_from(port).is_err()) {
        return Err(value_error(interp, args, 5, &format!("must be between 0 and {}", u16::MAX)));
    }
    let (data, length, flags) = (args.str(1), args.int(2), args.int(3) as i32);
    if length < 0 {
        return Err(value_error(interp, args, 2, "must be greater than or equal to 0"));
    }
    let needs_port = |name: &str| value_error(interp, args, 5, &format!("cannot be null when the socket type is {name}"));
    let address = match family {
        AF_UNIX => {
            if args.str(4).len() >= PATH_ROOM {
                return Err(value_error(interp, args, 4, &format!("must be less than {PATH_ROOM}")));
            }
            unix_path(interp, args, 4)?
        }
        AF_INET | AF_INET6 => {
            let Some(port) = port else {
                return Err(needs_port(if family == AF_INET { "AF_INET" } else { "AF_INET6" }));
            };
            match host(interp, args, &socket, 4, port as u16)? {
                Some(address) => address,
                None => return Ok(Value::Bool(false)),
            }
        }
        AF_PACKET => {
            let Some(index) = port else {
                return Err(needs_port("AF_PACKET"));
            };
            Addr::Packet { index: index as u32 }
        }
        _ => return Err(value_error(interp, args, 0, "must be one of AF_UNIX, AF_PACKET, AF_INET, or AF_INET6")),
    };
    match blitz_sockets::sendto(fd.as_fd(), part(&data, length), flags, &address) {
        Ok(sent) => Ok(Value::Int(sent as i64)),
        Err(error) => failed(interp, args, &socket, "Unable to write to socket", error),
    }
}
