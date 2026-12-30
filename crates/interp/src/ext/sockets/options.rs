//! `socket_get_option` and `socket_set_option`, with the multicast options of
//! ext/sockets/multicast.c.
//!
//! Follows `ext/sockets/sockets.c` and `ext/sockets/conversions.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::addresses::{self, AF_INET, AF_INET6};
use super::{failed, socket_argument, value_error, Socket};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::convert::to_bool;
use blitz_runtime::{Array, Key, Value};
use blitz_sockets::Addr;
use blitz_syntax::ast::CastKind;
use std::os::fd::{AsFd, BorrowedFd};

const SOL_SOCKET: i64 = 1;
const IPPROTO_IP: i64 = 0;
const IPPROTO_TCP: i64 = 6;
const IPPROTO_IPV6: i64 = 41;

const IP_MULTICAST_IF: i64 = 32;
const IP_MULTICAST_TTL: i64 = 33;
const IP_MULTICAST_LOOP: i64 = 34;
const IPV6_MULTICAST_IF: i64 = 17;
const IPV6_MULTICAST_HOPS: i64 = 18;
const IPV6_MULTICAST_LOOP: i64 = 19;
const IPV6_PKTINFO: i64 = 50;
const MCAST_JOIN_GROUP: i64 = 42;
const MCAST_BLOCK_SOURCE: i64 = 43;
const MCAST_UNBLOCK_SOURCE: i64 = 44;
const MCAST_LEAVE_GROUP: i64 = 45;
const MCAST_JOIN_SOURCE_GROUP: i64 = 46;
const MCAST_LEAVE_SOURCE_GROUP: i64 = 47;

const TCP_CONGESTION: i64 = 13;
const TCP_USER_TIMEOUT: i64 = 18;
const SO_LINGER: i64 = 13;
const SO_RCVTIMEO: i64 = 20;
const SO_SNDTIMEO: i64 = 21;
const SO_BINDTODEVICE: i64 = 25;
const SO_ATTACH_REUSEPORT_CBPF: i64 = 51;
const SO_MEMINFO: i64 = 55;
const SO_DETACH_REUSEPORT_BPF: i64 = 68;
const UDP_SEGMENT: i64 = 103;

pub fn register(table: &mut Table) {
    for name in ["socket_get_option", "socket_getopt"] {
        table.add(name, get_option);
    }
    for name in ["socket_set_option", "socket_setopt"] {
        table.add(name, set_option);
    }
}

fn assoc(pairs: &[(&str, Value)]) -> Value {
    let mut out = Array::new();
    for (name, value) in pairs {
        out.set(Key::from(*name), value.clone());
    }
    Value::array(out)
}

/// The number in up to eight bytes of the machine's order.
fn number(bytes: &[u8]) -> i64 {
    let mut all = [0; 8];
    let length = bytes.len().min(8);
    all[..length].copy_from_slice(&bytes[..length]);
    i64::from_ne_bytes(all)
}

fn int32(bytes: &[u8], at: usize) -> i64 {
    i64::from(number(bytes.get(at..at + 4).unwrap_or_default()) as i32)
}

const NOT_RETRIEVED: &str = "Unable to retrieve socket option";

fn get_option(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    let (level, option) = (args.int(1), args.int(2));
    let get = |length| blitz_sockets::getsockopt(fd.as_fd(), level as i32, option as i32, length);
    let ask = |length, shape: &dyn Fn(&[u8]) -> Value| match get(length) {
        Ok(value) => Ok(shape(&value)),
        Err(error) => failed(interp, args, &socket, NOT_RETRIEVED, error),
    };
    match (level, option) {
        (IPPROTO_IP, IP_MULTICAST_IF) => match get(4) {
            Ok(value) => interface_of(interp, args, &value),
            Err(error) => failed(interp, args, &socket, NOT_RETRIEVED, error),
        },
        (IPPROTO_IPV6, IPV6_PKTINFO) => ask(20, &|value| {
            let mut ip = [0; 16];
            ip.copy_from_slice(value.get(..16).unwrap_or(&[0; 16]));
            let address = Addr::V6 { ip, port: 0, flow: 0, scope: 0 };
            let index = int32(value, 16) as u32;
            assoc(&[("addr", Value::str(addresses::ip_text(&address))), ("ifindex", Value::Int(i64::from(index)))])
        }),
        (IPPROTO_TCP, TCP_CONGESTION) => {
            ask(16, &|value| assoc(&[("name", Value::str(addresses::path_text(value).to_vec()))]))
        }
        (SOL_SOCKET, SO_LINGER) => ask(8, &|value| {
            assoc(&[("l_onoff", Value::Int(int32(value, 0))), ("l_linger", Value::Int(int32(value, 4)))])
        }),
        (SOL_SOCKET, SO_RCVTIMEO | SO_SNDTIMEO) => ask(16, &|value| {
            let micros = number(value.get(8..16).unwrap_or_default());
            assoc(&[("sec", Value::Int(number(value.get(..8).unwrap_or_default()))), ("usec", Value::Int(micros))])
        }),
        (SOL_SOCKET, SO_MEMINFO) => ask(36, &|value| {
            let names = [
                "rmem_alloc", "rcvbuf", "wmem_alloc", "sndbuf", "fwd_alloc", "wmem_queued", "optmem", "backlog", "drops",
            ];
            let entries: Vec<(&str, Value)> = names
                .iter()
                .enumerate()
                .map(|(i, &name)| (name, Value::Int(int32(value, i * 4) & 0xffff_ffff)))
                .collect();
            assoc(&entries)
        }),
        _ => ask(4, &|value| {
            Value::Int(if value.len() == 1 { i64::from(value[0]) } else { int32(value, 0) })
        }),
    }
}

/// The index of the interface `IP_MULTICAST_IF` names by its address.
fn interface_of(interp: &Interp, args: &Args, value: &[u8]) -> Result<Value> {
    let mut ip = [0; 4];
    ip.copy_from_slice(value.get(..4).unwrap_or(&[0; 4]));
    if ip == [0; 4] {
        return Ok(Value::Int(0));
    }
    match blitz_sockets::interface_of_address(ip) {
        Ok(Some(index)) => Ok(Value::Int(i64::from(index))),
        _ => {
            interp.warning(format!(
                "{}(): The interface with IP address {} was not found",
                args.function.name,
                std::net::Ipv4Addr::from(ip)
            ))?;
            Ok(Value::Bool(false))
        }
    }
}

/// The address of an interface, as `IP_MULTICAST_IF` wants it.
fn address_of(interp: &Interp, args: &Args, index: u32) -> Result<Option<[u8; 4]>> {
    if index == 0 {
        return Ok(Some([0; 4]));
    }
    let name = match blitz_sockets::interface_name(index) {
        Ok(name) => name,
        Err(error) => {
            let message = format!("Failed obtaining address for interface {index}: error {error}");
            interp.warning(format!("{}(): {message}", args.function.name))?;
            return Ok(None);
        }
    };
    let found = blitz_sockets::interface_address(&name).ok().flatten();
    if found.is_none() {
        let message = format!("Failed obtaining address for interface {index}: error 99");
        interp.warning(format!("{}(): {message}", args.function.name))?;
    }
    Ok(found)
}

/// An interface given as its index or its name.
fn interface_index(interp: &Interp, args: &Args, value: &Value) -> Result<Option<u32>> {
    if let Value::Int(index) = value {
        return match u32::try_from(*index) {
            Ok(index) => Ok(Some(index)),
            Err(_) => Err(interp.value_error(format!("Index must be between 0 and {}", u32::MAX))),
        };
    }
    let name = interp.to_string(value)?;
    addresses::interface(interp, args, &name)
}

fn set(interp: &Interp, args: &Args, socket: &Socket, fd: BorrowedFd, level: i64, option: i64, value: &[u8]) -> Result<Value> {
    match blitz_sockets::setsockopt(fd, level as i32, option as i32, value) {
        Ok(()) => Ok(Value::Bool(true)),
        Err(error) => failed(interp, args, socket, "Unable to set socket option", error),
    }
}

/// The entries of an array or object given as the value.
fn entries(interp: &Interp, value: &Value) -> Result<Option<Array>> {
    let array = match value {
        Value::Array(_) => value.clone(),
        Value::Object(_) => interp.cast(CastKind::Array, value.clone())?,
        _ => return Ok(None),
    };
    let Value::Array(array) = array else { return Ok(None) };
    let mut entries = (*array).clone();
    // A property without a value is not there.
    let unset: Vec<Key> =
        array.iter().filter(|(_, slot)| matches!(slot.get(), Value::Uninit)).map(|(key, _)| key.clone()).collect();
    for key in unset {
        entries.remove(&key);
    }
    Ok(Some(entries))
}

/// The value as an integer, as `zval_get_long` reads it.
fn long(interp: &Interp, value: &Value) -> Result<i64> {
    match interp.cast(CastKind::Int, value.clone())? {
        Value::Int(number) => Ok(number),
        _ => Ok(0),
    }
}

fn must_be(interp: &Interp, args: &Args, kind: &str, option: &str) -> crate::control::Unwind {
    let given = args.get(3).type_name();
    interp.type_error(format!(
        "{}(): Argument #4 ($value) must be of type {kind} when argument #3 ($option) is {option}, {given} given",
        args.function.name
    ))
}

/// The two entries `first` and `second` of the value of `option`.
fn two(interp: &Interp, args: &Args, option: &str, first: &str, second: &str) -> Result<(i64, i64)> {
    let Some(entries) = entries(interp, &args.get(3))? else {
        return Err(must_be(interp, args, "array", option));
    };
    let entry = |name: &str| match entries.get(&Key::from(name)) {
        Some(value) => long(interp, &value),
        None => Err(value_error(interp, args, 3, &format!("must have key \"{name}\""))),
    };
    Ok((entry(first)?, entry(second)?))
}

/// The value as text, which the option requires.
fn text(interp: &Interp, args: &Args, option: &str) -> Result<Vec<u8>> {
    match args.get(3) {
        Value::String(text) => Ok(text.to_vec()),
        _ => Err(must_be(interp, args, "string", option)),
    }
}

fn set_option(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (socket, fd) = socket_argument(interp, args)?;
    let (level, option, value) = (args.int(1), args.int(2), args.get(3));
    let fd = fd.as_fd();
    let put = |option, bytes: &[u8]| set(interp, args, &socket, fd, level, option, bytes);
    let int = |number: i64| (number as i32).to_ne_bytes();
    let ranged = |low: i64, high: i64| {
        let number = long(interp, &value)?;
        match (low..=high).contains(&number) {
            true => Ok(number),
            false => Err(value_error(interp, args, 3, &format!("must be between {low} and {high}"))),
        }
    };
    if level == IPPROTO_IP || level == IPPROTO_IPV6 {
        match option {
            MCAST_JOIN_GROUP | MCAST_LEAVE_GROUP | MCAST_BLOCK_SOURCE | MCAST_UNBLOCK_SOURCE
            | MCAST_JOIN_SOURCE_GROUP | MCAST_LEAVE_SOURCE_GROUP => {
                return membership(interp, args, &socket, fd, level, option);
            }
            _ => {}
        }
    }
    match (level, option) {
        (IPPROTO_IP, IP_MULTICAST_IF) => {
            let Some(index) = interface_index(interp, args, &value)? else { return Ok(Value::Bool(false)) };
            return match address_of(interp, args, index)? {
                Some(address) => put(option, &address),
                None => Ok(Value::Bool(false)),
            };
        }
        (IPPROTO_IP, IP_MULTICAST_LOOP) => return put(option, &[u8::from(to_bool(&value))]),
        (IPPROTO_IP, IP_MULTICAST_TTL) => return put(option, &[ranged(0, 255)? as u8]),
        (IPPROTO_IPV6, IPV6_MULTICAST_IF) => {
            let Some(index) = interface_index(interp, args, &value)? else { return Ok(Value::Bool(false)) };
            return put(option, &index.to_ne_bytes());
        }
        (IPPROTO_IPV6, IPV6_MULTICAST_LOOP) => return put(option, &int(i64::from(to_bool(&value)))),
        (IPPROTO_IPV6, IPV6_MULTICAST_HOPS) => return put(option, &int(ranged(-1, 255)?)),
        (IPPROTO_IPV6, IPV6_PKTINFO) => {
            return match super::message::packet_info(interp, args, &socket, &value)? {
                Some(bytes) => put(option, &bytes),
                None => Ok(Value::Bool(false)),
            };
        }
        (IPPROTO_TCP, TCP_CONGESTION) => return put(option, &text(interp, args, "TCP_CONGESTION")?),
        (IPPROTO_TCP, TCP_USER_TIMEOUT) => return put(option, &(ranged(0, i64::from(u32::MAX))? as u32).to_ne_bytes()),
        _ => {}
    }
    // As PHP, the rest is told apart by the option's number alone.
    match option {
        SO_LINGER => {
            let (on, time) = two(interp, args, "SO_LINGER", "l_onoff", "l_linger")?;
            for (name, number) in [("l_onoff", on), ("l_linger", time)] {
                if !(0..=i64::from(u16::MAX)).contains(&number) {
                    let message = format!("\"{name}\" must be between 0 and {}", u16::MAX);
                    return Err(value_error(interp, args, 3, &message));
                }
            }
            put(option, &[int(on), int(time)].concat())
        }
        SO_RCVTIMEO | SO_SNDTIMEO => {
            let name = if option == SO_RCVTIMEO { "SO_RCVTIMEO" } else { "SO_SNDTIMEO" };
            let (seconds, micros) = two(interp, args, name, "sec", "usec")?;
            put(option, &[seconds.to_ne_bytes(), micros.to_ne_bytes()].concat())
        }
        SO_BINDTODEVICE => put(option, &text(interp, args, "SO_BINDTODEVICE")?),
        SO_ATTACH_REUSEPORT_CBPF => {
            if level != SOL_SOCKET {
                interp.warning(format!("{}(): Invalid level", args.function.name))?;
                return Ok(Value::Bool(false));
            }
            let Value::Int(what) = value else {
                return Err(must_be(interp, args, "int", "SO_ATTACH_REUSEPORT_CBPF"));
            };
            if what == 0 {
                return put(SO_DETACH_REUSEPORT_BPF, &int(1));
            }
            // SKF_AD_CPU and SKF_AD_QUEUE.
            let refused = match what {
                36 | 24 => None,
                _ => Some("Unsupported CBPF filter"),
            };
            if let Some(refused) = refused {
                interp.warning(format!("{}(): {refused}", args.function.name))?;
                return Ok(Value::Bool(false));
            }
            match blitz_sockets::attach_reuseport_filter(fd, what as u32) {
                Ok(()) => Ok(Value::Bool(true)),
                Err(error) => failed(interp, args, &socket, "Unable to set socket option", error),
            }
        }
        UDP_SEGMENT => put(option, &int(ranged(0, i64::from(u16::MAX))?)),
        _ => put(option, &int(long(interp, &value)?)),
    }
}

fn option_name(option: i64) -> &'static str {
    match option {
        MCAST_JOIN_GROUP => "MCAST_JOIN_GROUP",
        MCAST_LEAVE_GROUP => "MCAST_LEAVE_GROUP",
        MCAST_BLOCK_SOURCE => "MCAST_BLOCK_SOURCE",
        MCAST_UNBLOCK_SOURCE => "MCAST_UNBLOCK_SOURCE",
        MCAST_JOIN_SOURCE_GROUP => "MCAST_JOIN_SOURCE_GROUP",
        _ => "MCAST_LEAVE_SOURCE_GROUP",
    }
}

/// Joining, leaving and filtering a multicast group (`group_req` and
/// `group_source_req` of RFC 3678).
fn membership(interp: &Interp, args: &Args, socket: &Socket, fd: BorrowedFd, level: i64, option: i64) -> Result<Value> {
    let Some(entries) = entries(interp, &args.get(3))? else {
        return Err(must_be(interp, args, "array", option_name(option)));
    };
    let family = socket.family.get();
    // `None` after a warning.
    let address = |name: &str| -> Result<Option<Addr>> {
        let Some(value) = entries.get(&Key::from(name)) else {
            return Err(interp.value_error(format!("No key \"{name}\" passed in optval")));
        };
        let text = interp.to_string(&value)?;
        match family {
            AF_INET | AF_INET6 => addresses::internet(interp, args, socket, family, &text, 0),
            _ => Err(interp.value_error("IP address used in the context of an unexpected type of socket")),
        }
    };
    let Some(group) = address("group")? else { return Ok(Value::Bool(false)) };
    let with_source = !matches!(option, MCAST_JOIN_GROUP | MCAST_LEAVE_GROUP);
    let source = match with_source {
        true => match address("source")? {
            Some(source) => Some(source),
            None => return Ok(Value::Bool(false)),
        },
        false => None,
    };
    let index = match entries.get(&Key::from("interface")) {
        Some(value) => match interface_index(interp, args, &value)? {
            Some(index) => index,
            None => return Ok(Value::Bool(false)),
        },
        None => 0,
    };
    // The index, padded to the alignment of the addresses behind it.
    let mut request = u64::from(index).to_ne_bytes().to_vec();
    request.extend(group.storage_bytes());
    if let Some(source) = source {
        request.extend(source.storage_bytes());
    }
    set(interp, args, socket, fd, level, option, &request)
}
