//! `socket_addrinfo_lookup` and what is done with its `AddressInfo` objects.
//!
//! Follows `ext/sockets/sockets.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::addresses::{ip_text, AF_INET, AF_INET6};
use super::{assign, failed, new_object, value_error, warn, LastError};
use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::convert::to_int;
use blitz_runtime::{Array, Key, Value};
use blitz_sockets::{Addr, AddressInfo};
use std::os::fd::AsFd;
use std::rc::Rc;

pub fn register(table: &mut Table) {
    table.add("socket_addrinfo_lookup", lookup);
    table.add("socket_addrinfo_explain", explain);
    table.add("socket_addrinfo_bind", |interp, args| open(interp, args, false));
    table.add("socket_addrinfo_connect", |interp, args| open(interp, args, true));
}

const KEYS: &str = "must only contain array keys \"ai_flags\", \"ai_socktype\", \"ai_protocol\", or \"ai_family\"";

/// The hints as flags, family, type and protocol.
fn hints(interp: &Interp, args: &Args) -> Result<[i32; 4]> {
    let mut out = [0; 4];
    let given = args.array(2);
    let list = given.iter().enumerate().all(|(i, (key, _))| *key == Key::Int(i as i64));
    if !given.is_empty() && list {
        return Err(value_error(interp, args, 2, KEYS));
    }
    for (key, slot) in given.iter() {
        let Key::Str(key) = key else { return Err(value_error(interp, args, 2, KEYS)) };
        let at = match key.as_slice() {
            b"ai_flags" => 0,
            b"ai_family" => 1,
            b"ai_socktype" => 2,
            b"ai_protocol" => 3,
            _ => return Err(value_error(interp, args, 2, KEYS)),
        };
        let name = String::from_utf8_lossy(key).into_owned();
        let value = slot.get();
        let numeric = match &value {
            Value::Int(_) | Value::Float(_) | Value::Bool(_) | Value::Null => true,
            Value::String(text) => blitz_runtime::numeric::parse(text).is_some(),
            _ => false,
        };
        if !numeric {
            let text = format!(
                "socket_addrinfo_lookup(): Argument #3 ($hints) \"{name}\" key must be of type int, {} given",
                value.type_name()
            );
            return Err(interp.type_error(text));
        }
        let number = to_int(&value);
        if at == 1 {
            if ![0, i64::from(AF_INET), i64::from(AF_INET6)].contains(&number) {
                return Err(value_error(interp, args, 2, "\"ai_family\" key must be AF_INET or AF_INET6"));
            }
        } else if !(0..=i64::from(i32::MAX)).contains(&number) {
            let message = format!("\"{name}\" key must be between 0 and {}", i32::MAX);
            return Err(value_error(interp, args, 2, &message));
        }
        out[at] = number as i32;
    }
    Ok(out)
}

fn lookup(interp: &Interp, args: &mut Args) -> Result<Value> {
    let [flags, family, socktype, protocol] = match args.len() > 2 {
        true => hints(interp, args)?,
        false => [0; 4],
    };
    let host = args.str(0);
    let service = args.non_null(1).map(|_| args.str(1));
    let service = service.as_ref().map(|s| s.as_slice());
    let found = match blitz_sockets::resolve(&host, service, flags, family, socktype, protocol) {
        Ok(found) => found,
        Err(code) => {
            assign(args, 3, Value::Int(i64::from(code)));
            return Ok(Value::Bool(false));
        }
    };
    let mut out = Array::new();
    for info in found {
        if info.family == AF_INET || info.family == AF_INET6 {
            let object = interp.new_internal_object(b"AddressInfo")?;
            object.set_internal(Rc::new(info));
            out.push(Value::Object(object));
        }
    }
    Ok(Value::array(out))
}

fn address_info(interp: &Interp, args: &Args) -> Result<Rc<AddressInfo>> {
    let found = args.object(0).and_then(|object| object.internal::<AddressInfo>());
    found.ok_or_else(|| -> Unwind { interp.error("AddressInfo object is not initialized") })
}

fn explain(interp: &Interp, args: &mut Args) -> Result<Value> {
    let info = address_info(interp, args)?;
    let mut out = Array::new();
    let numbers = [
        ("ai_flags", info.flags),
        ("ai_family", info.family),
        ("ai_socktype", info.socktype),
        ("ai_protocol", info.protocol),
    ];
    for (name, number) in numbers {
        out.set(Key::from(name), Value::Int(i64::from(number)));
    }
    if let Some(name) = &info.canonical_name {
        out.set(Key::from("ai_canonname"), Value::str(name.clone()));
    }
    let mut address = Array::new();
    if let Addr::V4 { port, .. } | Addr::V6 { port, .. } = &info.address {
        let (port_key, address_key) = match info.family == AF_INET {
            true => ("sin_port", "sin_addr"),
            false => ("sin6_port", "sin6_addr"),
        };
        address.set(Key::from(port_key), Value::Int(i64::from(*port)));
        address.set(Key::from(address_key), Value::str(ip_text(&info.address)));
    }
    out.set(Key::from("ai_addr"), Value::array(address));
    Ok(Value::array(out))
}

/// A socket for the address, connected to it or bound to it.
fn open(interp: &Interp, args: &mut Args, connect: bool) -> Result<Value> {
    let info = address_info(interp, args)?;
    let fd = match blitz_sockets::socket(info.family, info.socktype, info.protocol) {
        Ok(fd) => fd,
        Err(error) => {
            interp.state::<LastError>().0.set(error);
            warn(interp, args, "Unable to create socket", error)?;
            return Ok(Value::Bool(false));
        }
    };
    let (object, socket) = new_object(interp, fd, info.family)?;
    let Some(fd) = socket.fd.borrow().clone() else { return Ok(Value::Bool(false)) };
    let (result, message) = match connect {
        true => (blitz_sockets::connect(fd.as_fd(), &info.address), "Unable to connect address"),
        false => (blitz_sockets::bind(fd.as_fd(), &info.address), "Unable to bind address"),
    };
    match result {
        Ok(()) => Ok(Value::Object(object)),
        Err(error) => failed(interp, args, &socket, message, error),
    }
}
