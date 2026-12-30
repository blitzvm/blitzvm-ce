//! `socket_sendmsg`, `socket_recvmsg` and `socket_cmsg_space`: the arrays
//! that stand for `struct msghdr`, converted as ext/sockets/conversions.c does,
//! with its messages.

use super::addresses::{self, AF_INET, AF_INET6, AF_UNIX, PATH_ROOM};
use super::stream::describe;
use super::{failed, new_object, socket_argument, socket_of, value_error, warn, LastError, Socket};
use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::ext::standard::file::{resource, with_stream, Backend, Stream};
use crate::interp::Interp;
use blitz_runtime::convert::to_int;
use blitz_runtime::{Array, Key, Value};
use blitz_sockets::{Addr, Control, ControlData};
use std::os::fd::{AsFd, AsRawFd, OwnedFd};

const SOL_SOCKET: i32 = 1;
const IPPROTO_IPV6: i32 = 41;
const SCM_RIGHTS: i32 = 1;
const SCM_CREDENTIALS: i32 = 2;
const IPV6_PKTINFO: i32 = 50;
const IPV6_HOPLIMIT: i32 = 52;
const IPV6_TCLASS: i32 = 67;
const LARGEST_BUFFER: i64 = 100 * 1024 * 1024;
const DEFAULT_BUFFER: usize = 8192;

pub fn register(table: &mut Table) {
    table.add("socket_sendmsg", send);
    table.add("socket_recvmsg", receive);
    table.add("socket_cmsg_space", space);
}

/// The kinds of control message that can be converted.
#[derive(Clone, Copy)]
enum Kind {
    PacketInfo,
    Number,
    Credentials,
    Descriptors,
}

impl Kind {
    fn of(level: i32, kind: i32) -> Option<Kind> {
        match (level, kind) {
            (IPPROTO_IPV6, IPV6_PKTINFO) => Some(Kind::PacketInfo),
            (IPPROTO_IPV6, IPV6_HOPLIMIT | IPV6_TCLASS) => Some(Kind::Number),
            (SOL_SOCKET, SCM_CREDENTIALS) => Some(Kind::Credentials),
            (SOL_SOCKET, SCM_RIGHTS) => Some(Kind::Descriptors),
            _ => None,
        }
    }

    /// The fixed size of the data, and that of each element after it.
    fn sizes(self) -> (usize, usize) {
        match self {
            Kind::PacketInfo => (20, 0),
            Kind::Number => (4, 0),
            Kind::Credentials => (12, 0),
            Kind::Descriptors => (0, 4),
        }
    }
}

enum Refusal {
    /// What is wrong with the value being converted.
    Data(String),
    Thrown(Unwind),
}

impl From<Unwind> for Refusal {
    fn from(thrown: Unwind) -> Self {
        Refusal::Thrown(thrown)
    }
}

type Converted<T> = std::result::Result<T, Refusal>;

fn refuse<T>(message: impl Into<String>) -> Converted<T> {
    Err(Refusal::Data(message.into()))
}

/// A conversion, and the keys that lead to the value in hand.
struct Conversion<'a> {
    interp: &'a Interp,
    args: &'a Args,
    socket: &'a Socket,
    path: Vec<String>,
}

impl Conversion<'_> {
    /// Runs `convert` on the value under `key`.
    fn at<T>(&mut self, key: impl Into<String>, convert: impl FnOnce(&mut Self) -> Converted<T>) -> Converted<T> {
        self.path.push(key.into());
        let converted = convert(self);
        if converted.is_ok() {
            self.path.pop();
        }
        converted
    }

    /// Converts the entry `name`, if there is one.
    fn optional<T>(
        &mut self,
        array: &Array,
        name: &str,
        convert: impl FnOnce(&mut Self, &Value) -> Converted<T>,
    ) -> Converted<Option<T>> {
        match array.get(&Key::from(name)) {
            Some(value) => self.at(name, |c| convert(c, &value)).map(Some),
            None => Ok(None),
        }
    }

    fn required<T>(
        &mut self,
        array: &Array,
        name: &str,
        convert: impl FnOnce(&mut Self, &Value) -> Converted<T>,
    ) -> Converted<T> {
        match self.optional(array, name, convert)? {
            Some(converted) => Ok(converted),
            None => refuse(format!("The key '{name}' is required")),
        }
    }

    fn array(&mut self, value: &Value) -> Converted<Array> {
        match value {
            Value::Array(array) => Ok((**array).clone()),
            _ => refuse("expected an array here"),
        }
    }

    fn integer(&mut self, value: &Value) -> Converted<i64> {
        let text = match value {
            Value::Int(number) => return Ok(*number),
            Value::Float(_) => return Ok(to_int(value)),
            Value::String(text) => text.clone(),
            Value::Object(_) => self.interp.to_string(value)?,
            _ => return refuse("expected an integer, either of a PHP integer type or of a convertible type"),
        };
        match blitz_runtime::numeric::parse(&text) {
            Some(_) => Ok(to_int(&Value::str(text.to_vec()))),
            None => refuse(format!(
                "expected an integer, but got a non numeric string (possibly from a converted object): '{}'",
                String::from_utf8_lossy(&text)
            )),
        }
    }

    fn int32(&mut self, value: &Value) -> Converted<i32> {
        match i32::try_from(self.integer(value)?) {
            Ok(number) => Ok(number),
            Err(_) => refuse("given PHP integer is out of bounds for a native int"),
        }
    }

    fn ranged(&mut self, value: &Value, largest: i64, what: &str) -> Converted<i64> {
        let number = self.integer(value)?;
        if !(0..=largest).contains(&number) {
            return refuse(format!("given PHP integer is out of bounds for {what}"));
        }
        Ok(number)
    }

    fn uint32(&mut self, value: &Value) -> Converted<u32> {
        Ok(self.ranged(value, i64::from(u32::MAX), "an unsigned 32-bit integer")? as u32)
    }

    /// A host name or address of the family.
    fn host(&mut self, value: &Value, family: i32) -> Converted<Addr> {
        let text = self.interp.to_string(value)?;
        if text.contains(&0) {
            return refuse("must not contain any null bytes");
        }
        match addresses::internet(self.interp, self.args, self.socket, family, &text, 0)? {
            Some(address) => Ok(address),
            None => {
                let family = if family == AF_INET { "AF_INET" } else { "AF_INET6" };
                let text = String::from_utf8_lossy(&text);
                refuse(format!("could not resolve address '{text}' to get an {family} address"))
            }
        }
    }

    fn interface(&mut self, value: &Value) -> Converted<u32> {
        if let Value::Int(index) = value {
            return match u32::try_from(*index) {
                Ok(index) => Ok(index),
                Err(_) => refuse(format!(
                    "the interface index cannot be negative or larger than {}; given {index}",
                    u32::MAX
                )),
            };
        }
        let name = self.interp.to_string(value)?;
        match blitz_sockets::interface_index(&name) {
            Some(index) => Ok(index),
            None => refuse(format!("no interface with name \"{}\" could be found", String::from_utf8_lossy(&name))),
        }
    }

    /// `struct in6_pktinfo`.
    fn packet_info(&mut self, value: &Value) -> Converted<Vec<u8>> {
        let array = self.array(value)?;
        let address = self.required(&array, "addr", |c, v| c.host(v, AF_INET6))?;
        let index = self.required(&array, "ifindex", Self::interface)?;
        let mut bytes = match address {
            Addr::V6 { ip, .. } => ip.to_vec(),
            _ => vec![0; 16],
        };
        bytes.extend(index.to_ne_bytes());
        Ok(bytes)
    }

    /// The `name` of a message: its family, and the address if `fill`.
    fn name(&mut self, value: &Value, fill: bool) -> Converted<Option<Addr>> {
        let array = self.array(value)?;
        let family = match array.get(&Key::from("family")).filter(|v| !v.is_null()) {
            Some(value) => self.at("family", |c| c.int32(&value))?,
            None => self.socket.family.get(),
        };
        let socket = self.socket.family.get();
        match family {
            AF_INET if socket != AF_INET && socket != AF_INET6 => {
                refuse(format!("the specified family (number {family}) is not supported on this socket"))
            }
            AF_INET6 if socket != AF_INET6 => refuse("the specified family (AF_INET6) is not supported on this socket"),
            AF_UNIX if socket != AF_UNIX => refuse("the specified family (AF_UNIX) is not supported on this socket"),
            AF_INET | AF_INET6 | AF_UNIX if !fill => Ok(None),
            AF_INET | AF_INET6 => {
                let mut address = self.optional(&array, "addr", |c, v| c.host(v, family))?;
                let port = self.optional(&array, "port", |c, v| {
                    c.ranged(v, i64::from(u16::MAX), "an unsigned 16-bit integer")
                })?;
                let port = port.unwrap_or(0) as u16;
                if family == AF_INET {
                    let ip = match address {
                        Some(Addr::V4 { ip, .. }) => ip,
                        _ => [0; 4],
                    };
                    return Ok(Some(Addr::V4 { ip, port }));
                }
                let flow = self.optional(&array, "flowinfo", Self::uint32)?.unwrap_or(0);
                let scope = self.optional(&array, "scope_id", Self::uint32)?;
                let (ip, found) = match address.take() {
                    Some(Addr::V6 { ip, scope, .. }) => (ip, scope),
                    _ => ([0; 16], 0),
                };
                Ok(Some(Addr::V6 { ip, port, flow, scope: scope.unwrap_or(found) }))
            }
            AF_UNIX => {
                let path = self.optional(&array, "path", |c, v| {
                    let path = c.interp.to_string(v)?;
                    if path.is_empty() {
                        return refuse("the path is must not be empty");
                    }
                    if path.len() >= PATH_ROOM {
                        let most = PATH_ROOM - 1;
                        return refuse(format!("the path is too long, the maximum permitted length is {most}"));
                    }
                    Ok(path.to_vec())
                })?;
                let mut path = path.unwrap_or_default();
                // An abstract name keeps its leading zero.
                let abstract_name = path.first() == Some(&0);
                let end = path.iter().skip(usize::from(abstract_name)).position(|&b| b == 0);
                if let Some(end) = end {
                    path.truncate(end + usize::from(abstract_name));
                }
                Ok(Some(Addr::Unix(path)))
            }
            _ => refuse("the only families currently supported are AF_INET, AF_INET6 and AF_UNIX"),
        }
    }

    /// The elements of an array of strings, or of descriptors.
    fn elements<T>(
        &mut self,
        value: &Value,
        mut convert: impl FnMut(&mut Self, &Value) -> Converted<T>,
    ) -> Converted<Vec<T>> {
        let array = self.array(value)?;
        let mut out = Vec::new();
        for (i, (_, slot)) in array.iter().enumerate() {
            let element = slot.get();
            out.push(self.at(format!("element #{}", i + 1), |c| convert(c, &element))?);
        }
        Ok(out)
    }

    /// A copy of the descriptor of a socket or stream.
    fn descriptor(&mut self, value: &Value) -> Converted<OwnedFd> {
        if let Some(socket) = socket_of(value) {
            let copy = socket.fd.borrow().as_ref().and_then(|fd| fd.try_clone().ok());
            return match copy {
                Some(fd) => Ok(fd),
                None => refuse("socket is already closed"),
            };
        }
        let Value::Resource(resource) = value else {
            return refuse("expected a Socket object or a stream resource");
        };
        let function = &self.args.function.name;
        match with_stream(self.interp, function, "message", Some(resource.clone()), |stream| stream.descriptor())? {
            Some(fd) => Ok(fd),
            None => refuse("cast stream to file descriptor failed"),
        }
    }

    fn control(&mut self, value: &Value) -> Converted<Control> {
        let array = self.array(value)?;
        let level = self.optional(&array, "level", Self::int32)?.unwrap_or(0);
        let kind = self.optional(&array, "type", Self::int32)?.unwrap_or(0);
        let Some(of) = Kind::of(level, kind) else {
            return refuse(format!("cmsghdr with level {level} and type {kind} not supported"));
        };
        let data = array.get(&Key::from("data"));
        if let Kind::Descriptors = of {
            let Some(data) = data else {
                return refuse("cmsghdr should have a 'data' element here");
            };
            if self.array(&data)?.is_empty() {
                return refuse("expected at least one element in this array");
            }
            let fds = self.at("data", |c| c.elements(&data, Self::descriptor))?;
            return Ok(Control { level, kind, data: ControlData::Descriptors(fds) });
        }
        let bytes = match data {
            None => vec![0; of.sizes().0],
            Some(data) => self.at("data", |c| match of {
                Kind::PacketInfo => c.packet_info(&data),
                Kind::Credentials => {
                    let array = c.array(&data)?;
                    let pid = c.required(&array, "pid", |c, v| c.ranged(v, i64::from(i32::MAX), "a pid_t value"))?;
                    let uid = c.required(&array, "uid", |c, v| c.ranged(v, i64::from(u32::MAX), "a uid_t value"))?;
                    let gid = c.required(&array, "gid", |c, v| c.ranged(v, i64::from(u32::MAX), "a uid_t value"))?;
                    Ok([pid, uid, gid].iter().flat_map(|&n| (n as u32).to_ne_bytes()).collect())
                }
                _ => Ok(c.int32(&data)?.to_ne_bytes().to_vec()),
            })?,
        };
        Ok(Control { level, kind, data: ControlData::Bytes(bytes) })
    }
}

/// The message of a refusal, warned of; `false`.
fn refused(interp: &Interp, args: &Args, what: &str, path: &[String], refusal: Refusal) -> Result<Value> {
    match refusal {
        Refusal::Thrown(thrown) => Err(thrown),
        Refusal::Data(message) => {
            interp.warning(format!(
                "{}(): error converting {what} data (path: {}): {message}",
                args.function.name,
                path.join(" > ")
            ))?;
            Ok(Value::Bool(false))
        }
    }
}

/// The `in6_pktinfo` an `IPV6_PKTINFO` option is set to; `None` after a warning.
pub fn packet_info(interp: &Interp, args: &Args, socket: &Socket, value: &Value) -> Result<Option<Vec<u8>>> {
    let mut conversion = Conversion { interp, args, socket, path: vec!["in6_pktinfo".to_string()] };
    match conversion.packet_info(value) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(refusal) => {
            refused(interp, args, "user", &conversion.path, refusal)?;
            Ok(None)
        }
    }
}

fn flags_argument(interp: &Interp, args: &Args) -> Result<i32> {
    let flags = if args.len() > 2 { args.int(2) } else { 0 };
    i32::try_from(flags).map_err(|_| {
        value_error(interp, args, 2, &format!("must be between {} and {}", i32::MIN, i32::MAX))
    })
}

struct Outgoing {
    name: Option<Addr>,
    parts: Vec<Vec<u8>>,
    control: Vec<Control>,
}

fn outgoing(c: &mut Conversion, message: &Value) -> Converted<Outgoing> {
    let array = c.array(message)?;
    let name = c.optional(&array, "name", |c, v| c.name(v, true))?.flatten();
    let parts = c.optional(&array, "iov", |c, v| c.elements(v, |c, e| Ok(c.interp.to_string(e)?.to_vec())))?;
    let control = c.optional(&array, "control", |c, v| {
        let list = c.array(v)?;
        let mut out = Vec::new();
        for (i, (_, slot)) in list.iter().enumerate() {
            let element = slot.get();
            out.push(c.at(format!("element #{i}"), |c| c.control(&element))?);
        }
        Ok(out)
    })?;
    Ok(Outgoing { name, parts: parts.unwrap_or_default(), control: control.unwrap_or_default() })
}

fn send(interp: &Interp, args: &mut Args) -> Result<Value> {
    let flags = flags_argument(interp, args)?;
    let (socket, fd) = socket_argument(interp, args)?;
    let message = args.get(1);
    let mut conversion = Conversion { interp, args, socket: &socket, path: vec!["msghdr".to_string()] };
    let out = match outgoing(&mut conversion, &message) {
        Ok(out) => out,
        Err(refusal) => return refused(interp, args, "user", &conversion.path, refusal),
    };
    match blitz_sockets::send_message(fd.as_fd(), out.name.as_ref(), &out.parts, &out.control, flags) {
        Ok(sent) => Ok(Value::Int(sent as i64)),
        Err(error) => failed(interp, args, &socket, "Error in sendmsg", error),
    }
}

struct Room {
    want_name: bool,
    lengths: Vec<usize>,
    control: usize,
}

fn room(c: &mut Conversion, message: &Value) -> Converted<Room> {
    let array = c.array(message)?;
    let name = c.optional(&array, "name", |c, v| c.name(v, false))?;
    let length = c.optional(&array, "buffer_size", |c, v| {
        let length = c.integer(v)?;
        if !(0..=LARGEST_BUFFER).contains(&length) {
            return refuse(format!("the buffer size must be between 1 and {LARGEST_BUFFER}; given {length}"));
        }
        Ok(length as usize)
    })?;
    let control = c.required(&array, "controllen", |c, v| match c.uint32(v)? {
        0 => refuse("controllen cannot be 0"),
        length => Ok(length as usize),
    })?;
    Ok(Room { want_name: name.is_some(), lengths: vec![length.unwrap_or(DEFAULT_BUFFER)], control })
}

fn assoc(pairs: Vec<(&str, Value)>) -> Value {
    let mut out = Array::new();
    for (name, value) in pairs {
        out.set(Key::from(name), value);
    }
    Value::array(out)
}

fn list(values: Vec<Value>) -> Value {
    let mut out = Array::new();
    for value in values {
        out.push(value);
    }
    Value::array(out)
}

fn int(number: i64) -> Value {
    Value::Int(number)
}

fn name_value(address: &Addr) -> Converted<Value> {
    let family = int(i64::from(address.family()));
    let text = || Value::str(addresses::ip_text(address));
    Ok(match address {
        Addr::V4 { port, .. } => assoc(vec![("family", family), ("addr", text()), ("port", int((*port).into()))]),
        Addr::V6 { port, flow, scope, .. } => assoc(vec![
            ("family", family),
            ("addr", text()),
            ("port", int((*port).into())),
            ("flowinfo", int((*flow).into())),
            ("scope_id", int((*scope).into())),
        ]),
        Addr::Unix(path) => {
            assoc(vec![("family", family), ("path", Value::str(addresses::path_text(path).to_vec()))])
        }
        Addr::Other(0) => Value::Null,
        _ => {
            return refuse(format!("cannot read struct sockaddr with family {}; not supported", address.family()));
        }
    })
}

/// A stream or `Socket` for a descriptor that was passed over.
fn received_descriptor(interp: &Interp, fd: OwnedFd) -> Converted<Value> {
    let number = fd.as_raw_fd();
    let socket = match blitz_sockets::is_socket(fd.as_fd()) {
        Ok(socket) => socket,
        Err(error) => {
            return refuse(format!(
                "error creating resource for received file descriptor {number}: fstat() call failed with errno {error}"
            ));
        }
    };
    if !socket {
        let stream = Stream::new(Backend::File(std::fs::File::from(fd)), "r+", b"");
        return Ok(resource(interp, stream));
    }
    match describe(&fd) {
        Ok((family, blocking)) => {
            let (object, socket) = new_object(interp, fd, family)?;
            socket.blocking.set(blocking);
            Ok(Value::Object(object))
        }
        Err((_, error)) => refuse(format!(
            "error getting protocol descriptor {number}: getsockopt() call failed with errno {error}"
        )),
    }
}

fn control_data(c: &mut Conversion, control: Control) -> Converted<Value> {
    let Some(of) = Kind::of(control.level, control.kind) else {
        let (level, kind) = (control.level, control.kind);
        return refuse(format!("cmsghdr with level {level} and type {kind} not supported"));
    };
    let bytes = match control.data {
        ControlData::Descriptors(fds) => {
            let values: Converted<Vec<Value>> = fds.into_iter().map(|fd| received_descriptor(c.interp, fd)).collect();
            return Ok(list(values?));
        }
        ControlData::Bytes(bytes) => bytes,
    };
    let size = of.sizes().0;
    if bytes.len() < size {
        return refuse(format!(
            "the cmsghdr structure is unexpectedly small; expected a length of at least {}, but got {}",
            16 + size,
            16 + bytes.len()
        ));
    }
    let word = |at: usize| u32::from_ne_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    Ok(match of {
        Kind::PacketInfo => {
            let mut ip = [0; 16];
            ip.copy_from_slice(&bytes[..16]);
            let address = Addr::V6 { ip, port: 0, flow: 0, scope: 0 };
            assoc(vec![("addr", Value::str(addresses::ip_text(&address))), ("ifindex", int(word(16).into()))])
        }
        Kind::Credentials => assoc(vec![
            ("pid", int((word(0) as i32).into())),
            ("uid", int(word(4).into())),
            ("gid", int(word(8).into())),
        ]),
        _ => int((word(0) as i32).into()),
    })
}

fn incoming(c: &mut Conversion, received: blitz_sockets::Received) -> Converted<Value> {
    let name = match &received.name {
        Some(address) => c.at("name", |_| name_value(address))?,
        None => Value::Null,
    };
    let control = c.at("control", |c| {
        let mut out = Vec::new();
        for (i, control) in received.control.into_iter().enumerate() {
            let (level, kind) = (control.level, control.kind);
            let data = c.at(format!("element #{}", i + 1), |c| c.at("data", |c| control_data(c, control)))?;
            out.push(assoc(vec![("level", int(level.into())), ("type", int(kind.into())), ("data", data)]));
        }
        Ok(list(out))
    })?;
    let mut left = received.length;
    let mut parts = Vec::new();
    for mut part in received.parts {
        if left == 0 {
            break;
        }
        part.truncate(left);
        left -= part.len();
        parts.push(Value::str(part));
    }
    let flags = int(received.flags.into());
    Ok(assoc(vec![("name", name), ("control", control), ("iov", list(parts)), ("flags", flags)]))
}

fn receive(interp: &Interp, args: &mut Args) -> Result<Value> {
    let flags = flags_argument(interp, args)?;
    let (socket, fd) = socket_argument(interp, args)?;
    let message = args.get(1);
    let mut conversion = Conversion { interp, args, socket: &socket, path: vec!["msghdr".to_string()] };
    let room = match room(&mut conversion, &message) {
        Ok(room) => room,
        Err(refusal) => return refused(interp, args, "user", &conversion.path, refusal),
    };
    let received =
        match blitz_sockets::receive_message(fd.as_fd(), room.want_name, &room.lengths, room.control, flags) {
            Ok(received) => received,
            Err(error) => {
                interp.state::<LastError>().0.set(error);
                warn(interp, args, "Error in recvmsg", error)?;
                return Ok(Value::Bool(false));
            }
        };
    let length = received.length;
    conversion.path.truncate(1);
    let value = match incoming(&mut conversion, received) {
        Ok(value) => value,
        Err(refusal) => refused(interp, args, "native", &conversion.path, refusal)?,
    };
    super::assign(args, 1, value);
    Ok(Value::Int(length as i64))
}

fn space(interp: &Interp, args: &mut Args) -> Result<Value> {
    let count = if args.len() > 2 { args.int(2) } else { 0 };
    for (position, number) in [args.int(0), args.int(1), count].into_iter().enumerate() {
        if i32::try_from(number).is_err() {
            let message = format!("must be between {} and {}", i32::MIN, i32::MAX);
            return Err(value_error(interp, args, position, &message));
        }
    }
    if count < 0 {
        return Err(value_error(interp, args, 2, "must be greater than or equal to 0"));
    }
    let (level, kind) = (args.int(0), args.int(1));
    let Some(of) = Kind::of(level as i32, kind as i32) else {
        return Err(interp.value_error(format!("Pair level {level} and/or type {kind} is not supported")));
    };
    let (size, each) = of.sizes();
    Ok(Value::Int(blitz_sockets::cmsg_space(size + count as usize * each) as i64))
}
