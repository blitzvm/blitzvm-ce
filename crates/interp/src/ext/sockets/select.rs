//! `socket_select`.
//!
//! Follows `ext/sockets/sockets.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{assign, socket_of, warn, LastError};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use blitz_sockets::Watch;
use std::os::fd::{AsRawFd, RawFd};

pub fn register(table: &mut Table) {
    table.add("socket_select", select);
}

/// The descriptors of the sockets in argument `position`, with the keys they are
/// under.
fn sockets(interp: &Interp, args: &Args, position: usize, list: &Value) -> Result<Vec<RawFd>> {
    let Value::Array(list) = list else { return Ok(Vec::new()) };
    let mut fds = Vec::new();
    for (_, slot) in list.iter() {
        let element = slot.get();
        let Some(socket) = socket_of(&element) else {
            let parameter = &args.function.params[position].name;
            return Err(interp.type_error(format!(
                "socket_select(): Argument #{} (${parameter}) must only have elements of type Socket, {} given",
                position + 1,
                element.type_name()
            )));
        };
        let Some(fd) = socket.fd.borrow().as_ref().map(|fd| fd.as_raw_fd()) else {
            let parameter = &args.function.params[position].name;
            return Err(interp.type_error(format!(
                "socket_select(): Argument #{} (${parameter}) contains a closed socket",
                position + 1
            )));
        };
        fds.push(fd);
    }
    Ok(fds)
}

/// The entries of `list` whose descriptor is among `ready`.
fn keep(list: &Array, ready: &[RawFd]) -> Value {
    let mut out = Array::new();
    for (key, slot) in list.iter() {
        let element = slot.get();
        let fd = socket_of(&element).and_then(|socket| socket.fd.borrow().as_ref().map(|fd| fd.as_raw_fd()));
        if fd.is_some_and(|fd| ready.contains(&fd)) {
            out.set(key.clone(), element);
        }
    }
    Value::array(out)
}

fn select(interp: &Interp, args: &mut Args) -> Result<Value> {
    let lists = [args.get(0), args.get(1), args.get(2)];
    let watch = Watch {
        read: sockets(interp, args, 0, &lists[0])?,
        write: sockets(interp, args, 1, &lists[1])?,
        except: sockets(interp, args, 2, &lists[2])?,
    };
    if watch.read.is_empty() && watch.write.is_empty() && watch.except.is_empty() {
        return Err(interp.value_error("socket_select(): At least one array argument must be passed"));
    }
    let timeout = args.non_null(3).map(|_| {
        let (mut seconds, mut micros) = (args.int(3), if args.len() > 4 { args.int(4) } else { 0 });
        if micros > 999_999 {
            seconds = seconds.saturating_add(micros / 1_000_000);
            micros %= 1_000_000;
        }
        (seconds, micros)
    });
    match blitz_sockets::select(&watch, timeout) {
        Ok((count, ready)) => {
            for (position, ready) in [ready.read, ready.write, ready.except].iter().enumerate() {
                if let Value::Array(list) = &lists[position] {
                    assign(args, position, keep(list, ready));
                }
            }
            Ok(Value::Int(i64::from(count)))
        }
        Err(error) => {
            interp.state::<LastError>().0.set(error);
            warn(interp, args, "Unable to select", error)?;
            Ok(Value::Bool(false))
        }
    }
}
