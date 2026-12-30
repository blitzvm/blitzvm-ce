//! Addresses, protocols and services. Host names are in dns.rs.
//!
//! Follows `ext/standard/net.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub fn register(table: &mut Table) {
    table.add("inet_pton", inet_pton);
    table.add("inet_ntop", inet_ntop);
    table.add("ip2long", ip2long);
    table.add("long2ip", long2ip);
    table.add("getprotobyname", getprotobyname);
    table.add("getprotobynumber", getprotobynumber);
    table.add("getservbyname", getservbyname);
    table.add("getservbyport", getservbyport);
    table.add("net_get_interfaces", net_get_interfaces);
}

/// Follows `PHP_FUNCTION(net_get_interfaces)` in php-src `ext/standard/net.c`.
fn net_get_interfaces(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let entries = match blitz_posix::interface_addresses() {
        Ok(entries) => entries,
        Err(errno) => {
            let why = String::from_utf8_lossy(&blitz_posix::strerror(errno)).into_owned();
            interp.warning(format!("net_get_interfaces(): getifaddrs() failed {errno}: {why}"))?;
            return Ok(Value::Bool(false));
        }
    };
    // By name, in the order first seen.
    let mut interfaces: Vec<(Vec<u8>, Vec<Value>, bool)> = Vec::new();
    for entry in entries {
        let mut unicast = Array::new();
        unicast.set(Key::from("flags"), Value::Int(i64::from(entry.flags)));
        if let Some(address) = &entry.address {
            unicast.set(Key::from("family"), Value::Int(i64::from(address.family)));
        }
        for (key, address) in [
            ("address", entry.address),
            ("netmask", entry.netmask),
            ("broadcast", entry.broadcast),
            ("ptp", entry.point_to_point),
        ] {
            if let Some(ip) = address.and_then(|address| address.ip) {
                unicast.set(Key::from(key), Value::from(ip.to_string().as_str()));
            }
        }
        let up = entry.flags & IFF_UP != 0;
        let unicast = Value::array(unicast);
        match interfaces.iter_mut().find(|(name, ..)| *name == entry.name) {
            Some((_, list, _)) => list.push(unicast),
            None => interfaces.push((entry.name, vec![unicast], up)),
        }
    }
    let mut all = Array::new();
    for (name, list, up) in interfaces {
        let mut interface = Array::new();
        interface.set(Key::from("unicast"), Value::array(Array::from_values(list.into_iter())));
        interface.set(Key::from("up"), Value::Bool(up));
        all.set(Key::from_bytes(&name), Value::array(interface));
    }
    Ok(Value::array(all))
}

const IFF_UP: u32 = 1;

/// The entries of `/etc/protocols` or `/etc/services`: the number with its
/// protocol if it has one, and the names, the official one first.
fn entries(file: &str) -> Vec<(i64, String, Vec<String>)> {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    let entry = |line: &str| {
        let mut words = line.split('#').next()?.split_whitespace();
        let name = words.next()?.to_string();
        let number = words.next()?;
        let (number, protocol) = number.split_once('/').unwrap_or((number, ""));
        let names = std::iter::once(name).chain(words.map(str::to_string)).collect();
        Some((number.parse().ok()?, protocol.to_string(), names))
    };
    text.lines().filter_map(entry).collect()
}

/// An argument that may hold no null bytes.
fn text(interp: &Interp, args: &Args, index: usize, parameter: &str) -> Result<Vec<u8>> {
    let text = args.str(index).to_vec();
    if text.contains(&0) {
        return Err(interp.value_error(format!(
            "{}(): Argument #{} (${parameter}) must not contain any null bytes",
            args.function.name,
            index + 1
        )));
    }
    Ok(text)
}

fn getprotobyname(interp: &Interp, args: &mut Args) -> Result<Value> {
    let wanted = text(interp, args, 0, "protocol")?;
    let found = entries("/etc/protocols").into_iter().find(|(_, _, names)| names.iter().any(|n| n.as_bytes() == wanted.as_slice()));
    Ok(found.map_or(Value::Bool(false), |(number, ..)| Value::Int(number)))
}

fn getprotobynumber(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let wanted = args.int(0);
    let found = entries("/etc/protocols").into_iter().find(|(number, ..)| *number == wanted);
    Ok(found.map_or(Value::Bool(false), |(_, _, names)| Value::from(names[0].as_str())))
}

fn getservbyname(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (wanted, protocol) = (text(interp, args, 0, "service")?, text(interp, args, 1, "protocol")?);
    let found = entries("/etc/services").into_iter().find(|(_, used, names)| {
        used.as_bytes() == protocol.as_slice() && names.iter().any(|n| n.as_bytes() == wanted.as_slice())
    });
    Ok(found.map_or(Value::Bool(false), |(port, ..)| Value::Int(port)))
}

fn getservbyport(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (wanted, protocol) = (args.int(0), text(interp, args, 1, "protocol")?);
    let found = entries("/etc/services")
        .into_iter()
        .find(|(port, used, _)| *port == wanted && used.as_bytes() == protocol.as_slice());
    Ok(found.map_or(Value::Bool(false), |(_, _, names)| Value::from(names[0].as_str())))
}

fn address(text: &[u8]) -> Option<IpAddr> {
    std::str::from_utf8(text).ok()?.parse().ok()
}

fn inet_pton(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(match address(&text(interp, args, 0, "ip")?) {
        Some(IpAddr::V4(four)) => Value::str(four.octets().to_vec()),
        Some(IpAddr::V6(six)) => Value::str(six.octets().to_vec()),
        None => Value::Bool(false),
    })
}

fn inet_ntop(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let bytes = args.str(0);
    let shown = if let Ok(four) = <[u8; 4]>::try_from(bytes.as_slice()) {
        Ipv4Addr::from(four).to_string()
    } else if let Ok(six) = <[u8; 16]>::try_from(bytes.as_slice()) {
        Ipv6Addr::from(six).to_string()
    } else {
        return Ok(Value::Bool(false));
    };
    Ok(Value::from(shown.as_str()))
}

fn ip2long(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(match address(&text(interp, args, 0, "ip")?) {
        Some(IpAddr::V4(four)) => Value::Int(i64::from(u32::from(four))),
        _ => Value::Bool(false),
    })
}

fn long2ip(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let number = args.int(0) as u32;
    Ok(Value::from(Ipv4Addr::from(number).to_string().as_str()))
}
