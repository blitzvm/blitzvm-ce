//! The sockets extension on the C library (`blitz-sockets`).
//!
//! Behaviour follows php-src ext/sockets (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

mod addresses;
mod info;
mod message;
mod open;
mod options;
mod select;
mod stream;
mod transfer;

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::{Object, Value};
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::os::fd::OwnedFd;
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "sockets",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: include_str!("sockets.php"),
    constants: include_str!("constants.tsv"),
    ini: &[],
    owns: |name| name.starts_with("socket_") && !STREAM_FUNCTIONS.contains(&name),
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

/// The functions of the standard extension that share the prefix.
const STREAM_FUNCTIONS: [&str; 3] = ["socket_get_status", "socket_set_blocking", "socket_set_timeout"];

const EAGAIN: i32 = 11;
const EINPROGRESS: i32 = 115;

/// What a `Socket` object holds.
struct Socket {
    /// `None` once closed.
    fd: RefCell<Option<Rc<OwnedFd>>>,
    family: Cell<i32>,
    blocking: Cell<bool>,
    error: Cell<i32>,
    /// The stream it was imported from or exported to.
    stream: RefCell<Option<Value>>,
}

/// What the last call that failed left, of whichever socket.
#[derive(Default)]
struct LastError(Cell<i32>);

fn register(table: &mut Table) {
    open::register(table);
    transfer::register(table);
    select::register(table);
    options::register(table);
    info::register(table);
    stream::register(table);
    message::register(table);
    table.add("socket_strerror", socket_strerror);
    table.add("socket_last_error", last_error);
    table.add("socket_clear_error", clear_error);
}

/// A new `Socket` object for a descriptor.
fn new_object(interp: &Interp, fd: OwnedFd, family: i32) -> Result<(Object, Rc<Socket>)> {
    let object = interp.new_internal_object(b"Socket")?;
    let socket = Rc::new(Socket {
        fd: RefCell::new(Some(Rc::new(fd))),
        family: Cell::new(family),
        blocking: Cell::new(true),
        error: Cell::new(0),
        stream: RefCell::new(None),
    });
    object.set_internal(socket.clone());
    object.set_order(uncomparable);
    Ok((object, socket))
}

/// A socket equals only itself (`zend_objects_not_comparable`).
fn uncomparable(a: &Object, b: &Object) -> Option<Option<Ordering>> {
    Some(a.ptr_eq(b).then_some(Ordering::Equal))
}

fn socket_of(value: &Value) -> Option<Rc<Socket>> {
    match value {
        Value::Object(object) => object.internal::<Socket>(),
        _ => None,
    }
}

/// The open socket of the first argument.
fn socket_argument(interp: &Interp, args: &Args) -> Result<(Rc<Socket>, Rc<OwnedFd>)> {
    let socket = socket_of(&args.get(0));
    let fd = socket.as_ref().and_then(|socket| socket.fd.borrow().clone());
    let Some((socket, mut fd)) = socket.zip(fd) else {
        return Err(argument_error(interp, args, "Error", 0, "has already been closed"));
    };
    // PHP's stream and socket share one descriptor, which closing the stream
    // closes; here the socket has its own, so it is traded for one that
    // refuses every call in the same way.
    let stream_closed = matches!(&*socket.stream.borrow(), Some(Value::Resource(stream)) if stream.data.borrow().is_none());
    if stream_closed {
        let path_only = rustix::fs::OFlags::PATH | rustix::fs::OFlags::CLOEXEC;
        if let Ok(refusing) = rustix::fs::open("/", path_only, rustix::fs::Mode::empty()) {
            fd = Rc::new(refusing);
        }
    }
    Ok((socket, fd))
}

/// "socket_bind(): Argument #3 ($port) must be ..."
fn argument_error(interp: &Interp, args: &Args, class: &str, position: usize, message: &str) -> Unwind {
    let parameter = args.function.params.get(position).map(|p| p.name.to_string()).unwrap_or_default();
    let text = format!("{}(): Argument #{} (${parameter}) {message}", args.function.name, position + 1);
    interp.throw_new(class, text)
}

fn value_error(interp: &Interp, args: &Args, position: usize, message: &str) -> Unwind {
    argument_error(interp, args, "ValueError", position, message)
}

/// The text of an error number; those below -10000 are of host lookups.
fn error_text(error: i32) -> String {
    if error >= -10000 {
        return String::from_utf8_lossy(&blitz_sockets::strerror(error)).into_owned();
    }
    match error.unsigned_abs() - 10000 {
        1 => "Unknown host".to_string(),
        2 => "Host name lookup failure".to_string(),
        3 => "Unknown server error".to_string(),
        4 => "No address associated with name".to_string(),
        other => format!("Unknown resolver error {other}"),
    }
}

/// Keeps the error of a call on `socket` and warns of it, unless the call would
/// only have had to wait.
fn failed(interp: &Interp, args: &Args, socket: &Socket, message: &str, error: i32) -> Result<Value> {
    socket.error.set(error);
    interp.state::<LastError>().0.set(error);
    if error != EAGAIN && error != EINPROGRESS {
        warn(interp, args, message, error)?;
    }
    Ok(Value::Bool(false))
}

fn warn(interp: &Interp, args: &Args, message: &str, error: i32) -> Result<()> {
    interp.warning(format!("{}(): {message} [{error}]: {}", args.function.name, error_text(error)))
}

/// The result of a call that only succeeds or fails.
fn done(interp: &Interp, args: &Args, socket: &Socket, message: &str, result: blitz_sockets::Result<()>) -> Result<Value> {
    match result {
        Ok(()) => Ok(Value::Bool(true)),
        Err(error) => failed(interp, args, socket, message, error),
    }
}

/// Sets a parameter passed by reference, if the call has it.
fn assign(args: &mut Args, index: usize, value: Value) {
    if args.len() > index {
        let old = args.cell(index).replace(value);
        drop(old);
    }
}

fn socket_strerror(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Ok(error) = i32::try_from(args.int(0)) else {
        let message = format!("must be between {} and {}", i32::MIN, i32::MAX);
        return Err(value_error(interp, args, 0, &message));
    };
    Ok(Value::str(error_text(error)))
}

fn last_error(interp: &Interp, args: &mut Args) -> Result<Value> {
    let error = match args.non_null(0) {
        Some(_) => socket_argument(interp, args)?.0.error.get(),
        None => interp.state::<LastError>().0.get(),
    };
    Ok(Value::Int(i64::from(error)))
}

fn clear_error(interp: &Interp, args: &mut Args) -> Result<Value> {
    match args.non_null(0) {
        Some(_) => socket_argument(interp, args)?.0.error.set(0),
        None => interp.state::<LastError>().0.set(0),
    }
    Ok(Value::Null)
}
