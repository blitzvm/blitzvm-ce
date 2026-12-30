//! Sockets as streams and streams as sockets: `socket_import_stream` and
//! `socket_export_stream`.
//!
//! Follows `ext/sockets/sockets.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::addresses::AF_UNIX;
use super::{failed, new_object, socket_argument, LastError};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::file::{exported_socket, set_socket_blocking, with_stream, Backend, Stream};
use crate::interp::Interp;
use blitz_runtime::Value;
use std::os::fd::{AsFd, OwnedFd};

const SOL_SOCKET: i32 = 1;
const SO_TYPE: i32 = 3;
const SO_DOMAIN: i32 = 39;
const SOCK_DGRAM: i32 = 2;

pub fn register(table: &mut Table) {
    table.add("socket_import_stream", import);
    table.add("socket_export_stream", export);
}

fn option(fd: &OwnedFd, name: i32) -> blitz_sockets::Result<i32> {
    let value = blitz_sockets::getsockopt(fd.as_fd(), SOL_SOCKET, name, 4)?;
    Ok(value.try_into().map_or(0, i32::from_ne_bytes))
}

/// The family and whether it waits, of a descriptor that came from elsewhere.
pub fn describe(fd: &OwnedFd) -> std::result::Result<(i32, bool), (&'static str, i32)> {
    let family = option(fd, SO_DOMAIN).map_err(|e| ("Unable to obtain socket family", e))?;
    let nonblocking = blitz_sockets::is_nonblocking(fd.as_fd()).map_err(|e| ("Unable to obtain blocking state", e))?;
    Ok((family, !nonblocking))
}

fn import(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(resource) = args.resource(0) else {
        let given = args.get(0).type_name();
        return Err(interp.type_error(format!(
            "socket_import_stream(): Argument #1 ($stream) must be of type resource, {given} given"
        )));
    };
    if !resource.data.borrow().as_ref().is_some_and(|data| data.is::<Stream>()) {
        return Err(interp.type_error("socket_import_stream(): supplied resource is not a valid stream resource"));
    }
    let (fd, blocking, kind) =
        with_stream(interp, "socket_import_stream", "stream", Some(resource), |stream| {
            let blocking = match &stream.backend {
                Backend::Socket(socket) => Some(socket.blocking),
                _ => None,
            };
            (stream.descriptor(), blocking, stream.type_name())
        })?;
    let Some(fd) = fd.filter(|fd| blitz_sockets::is_socket(fd.as_fd()) == Ok(true)) else {
        interp.warning(format!(
            "socket_import_stream(): Cannot represent a stream of type {kind} as a Socket Descriptor"
        ))?;
        return Ok(Value::Bool(false));
    };
    let (family, waits) = match describe(&fd) {
        Ok(found) => found,
        Err((message, error)) => {
            interp.state::<LastError>().0.set(error);
            super::warn(interp, args, message, error)?;
            return Ok(Value::Bool(false));
        }
    };
    let (object, socket) = new_object(interp, fd, family)?;
    socket.blocking.set(blocking.unwrap_or(waits));
    *socket.stream.borrow_mut() = Some(args.get(0));
    Ok(Value::Object(object))
}

fn export(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    if let Some(stream) = &*socket.stream.borrow() {
        return Ok(stream.clone());
    }
    let datagram = option(&fd, SO_TYPE) == Ok(SOCK_DGRAM);
    let copy = match fd.try_clone() {
        Ok(copy) => copy,
        Err(error) => return failed(interp, args, &socket, "Failed to create stream", error.raw_os_error().unwrap_or(0)),
    };
    let local = socket.family.get() == AF_UNIX;
    let stream = exported_socket(interp, copy, local, datagram, socket.blocking.get());
    if let Value::Resource(resource) = &stream {
        set_socket_blocking(resource, socket.blocking.get());
    }
    *socket.stream.borrow_mut() = Some(stream.clone());
    Ok(stream)
}
