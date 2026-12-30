//! Host names and DNS records: `gethostby*` and the `dns_*` functions.
//! Follows php-src 8.6 ext/standard/dns.c (BSD-3-Clause, The PHP Group and
//! Contributors); the questions themselves are asked by resolver.rs.

mod resolver;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use resolver::{expand, Failure};
use std::net::{IpAddr, ToSocketAddrs};

/// The longest name that is looked up.
const LONGEST: usize = 255;

// Record types.
const A: u16 = 1;
const NS: u16 = 2;
const CNAME: u16 = 5;
const SOA: u16 = 6;
const PTR: u16 = 12;
const HINFO: u16 = 13;
const MX: u16 = 15;
const TXT: u16 = 16;
const AAAA: u16 = 28;
const SRV: u16 = 33;
const NAPTR: u16 = 35;
const A6: u16 = 38;
const ANY: u16 = 255;
const CAA: u16 = 257;

/// The `DNS_*` bit of each type, in the order they are asked for.
const ASKED: [(i64, u16); 13] = [
    (0x0000_0001, A),
    (0x0000_0002, NS),
    (0x0000_0010, CNAME),
    (0x0000_0020, SOA),
    (0x0000_0800, PTR),
    (0x0000_1000, HINFO),
    (0x0000_4000, MX),
    (0x0000_8000, TXT),
    (0x0800_0000, AAAA),
    (0x0200_0000, SRV),
    (0x0400_0000, NAPTR),
    (0x0100_0000, A6),
    (0x0000_2000, CAA),
];
const DNS_ANY: i64 = 0x1000_0000;

pub fn register(table: &mut Table) {
    table.add("gethostbyaddr", gethostbyaddr);
    table.add("gethostbyname", gethostbyname);
    table.add("gethostbynamel", gethostbynamel);
    table.add("dns_check_record", dns_check_record);
    table.add("checkdnsrr", dns_check_record);
    table.add("dns_get_record", dns_get_record);
    table.add("dns_get_mx", dns_get_mx);
    table.add("getmxrr", dns_get_mx);
}

/// An argument that may hold no null bytes.
fn name_argument(interp: &Interp, args: &Args, parameter: &str) -> Result<Vec<u8>> {
    let name = args.str(0).to_vec();
    if name.contains(&0) {
        return Err(interp.value_error(format!(
            "{}(): Argument #1 (${parameter}) must not contain any null bytes",
            args.function.name
        )));
    }
    Ok(name)
}

fn gethostbyaddr(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = name_argument(interp, args, "ip")?;
    let Some(address) = std::str::from_utf8(&text).ok().and_then(|t| t.parse::<IpAddr>().ok()) else {
        interp.warning("gethostbyaddr(): Address is not a valid IPv4 or IPv6 address")?;
        return Ok(Value::Bool(false));
    };
    // An address without a name is given back as it was written.
    let found = dns_lookup::lookup_addr(&address).ok().filter(|name| *name != address.to_string());
    Ok(found.map_or_else(|| Value::str(text.clone()), |name| Value::from(name.as_str())))
}

/// The IPv4 addresses of a name; `None` if it has none.
fn addresses(name: &[u8]) -> Option<Vec<String>> {
    let host = std::str::from_utf8(name).ok()?;
    let mut all = Vec::new();
    for address in (host, 0).to_socket_addrs().ok()? {
        let ip = address.ip().to_string();
        if address.is_ipv4() && !all.contains(&ip) {
            all.push(ip);
        }
    }
    (!all.is_empty()).then_some(all)
}

fn too_long(interp: &Interp, function: &str, name: &[u8]) -> Result<bool> {
    let long = name.len() > LONGEST;
    if long {
        interp.warning(format!("{function}(): Host name cannot be longer than {LONGEST} characters"))?;
    }
    Ok(long)
}

fn gethostbynamel(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = name_argument(interp, args, "hostname")?;
    if too_long(interp, "gethostbynamel", &name)? {
        return Ok(Value::Bool(false));
    }
    Ok(addresses(&name).map_or(Value::Bool(false), |all| {
        Value::array(Array::from_values(all.iter().map(|ip| Value::from(ip.as_str()))))
    }))
}

/// The first IPv4 address of a name, or the name itself if it has none.
fn gethostbyname(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = name_argument(interp, args, "hostname")?;
    if too_long(interp, "gethostbyname", &name)? {
        return Ok(Value::str(name));
    }
    Ok(match addresses(&name) {
        Some(all) => Value::from(all[0].as_str()),
        None => Value::str(name),
    })
}

fn not_empty(interp: &Interp, args: &Args, name: &[u8]) -> Result<()> {
    if name.is_empty() {
        let function = &args.function.name;
        return Err(interp.value_error(format!("{function}(): Argument #1 ($hostname) must not be empty")));
    }
    Ok(())
}

fn dns_check_record(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = name_argument(interp, args, "hostname")?;
    not_empty(interp, args, &name)?;
    let wanted = if args.len() > 1 { args.str(1).to_ascii_uppercase() } else { b"MX".to_vec() };
    let kind = match wanted.as_slice() {
        b"A" => A,
        b"NS" => NS,
        b"MX" => MX,
        b"PTR" => PTR,
        b"ANY" => ANY,
        b"SOA" => SOA,
        b"CAA" => CAA,
        b"TXT" => TXT,
        b"CNAME" => CNAME,
        b"AAAA" => AAAA,
        b"SRV" => SRV,
        b"NAPTR" => NAPTR,
        b"A6" => A6,
        _ => {
            let function = &args.function.name;
            return Err(interp.value_error(format!("{function}(): Argument #2 ($type) must be a valid DNS record type")));
        }
    };
    Ok(Value::Bool(resolver::search(&name, kind).is_ok()))
}

/// Reads one record at `at`: where the next one starts, and the record if its
/// type is `wanted` and known. `None` when the answer is broken.
fn record(answer: &[u8], at: usize, wanted: u16, raw: bool) -> Option<(usize, Option<Array>)> {
    let (name, at) = expand(answer, at)?;
    let head = answer.get(at..at + 10)?;
    let number = |from: usize| u16::from_be_bytes([head[from], head[from + 1]]);
    let kind = number(0);
    let ttl = u32::from_be_bytes([head[4], head[5], head[6], head[7]]);
    let length = usize::from(number(8));
    let start = at + 10;
    let data = answer.get(start..start + length)?;
    if length == 0 {
        return None;
    }
    let next = start + length;
    if wanted != ANY && kind != wanted {
        return Some((next, None));
    }
    let mut out = Array::new();
    out.set_str("host", Value::str(name));
    out.set_str("class", Value::from("IN"));
    out.set_str("ttl", i64::from(ttl));
    if raw {
        out.set_str("type", i64::from(kind));
        out.set_str("data", Value::str(data.to_vec()));
        return Some((next, Some(out)));
    }
    let mut fields = Fields { answer, at: start, end: next };
    match kind {
        A => {
            let ip = fields.bytes(4)?;
            out.set_str("type", Value::from("A"));
            out.set_str("ip", Value::from(format!("{}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3]).as_str()));
        }
        MX | CNAME | NS | PTR => {
            let label = match kind {
                MX => "MX",
                CNAME => "CNAME",
                NS => "NS",
                _ => "PTR",
            };
            out.set_str("type", Value::from(label));
            if kind == MX {
                out.set_str("pri", fields.short()?);
            }
            out.set_str("target", Value::str(fields.name()?));
        }
        HINFO => {
            out.set_str("type", Value::from("HINFO"));
            out.set_str("cpu", Value::str(fields.string()?));
            out.set_str("os", Value::str(fields.string()?));
        }
        CAA => {
            out.set_str("type", Value::from("CAA"));
            out.set_str("flags", i64::from(fields.bytes(1)?[0]));
            out.set_str("tag", Value::str(fields.string()?));
            out.set_str("value", Value::str(fields.rest().to_vec()));
        }
        TXT => {
            out.set_str("type", Value::from("TXT"));
            let mut whole = Vec::new();
            let mut entries = Array::new();
            let mut at = 0;
            while at < data.len() {
                // A length past the end is cut to what is there.
                let count = usize::from(data[at]).min(data.len() - at - 1);
                if count > 0 {
                    let part = &data[at + 1..at + 1 + count];
                    whole.extend_from_slice(part);
                    entries.push(Value::str(part.to_vec()));
                }
                at += count + 1;
            }
            out.set_str("txt", Value::str(whole));
            out.set_str("entries", Value::array(entries));
        }
        SOA => {
            out.set_str("type", Value::from("SOA"));
            out.set_str("mname", Value::str(fields.name()?));
            out.set_str("rname", Value::str(fields.name()?));
            for field in ["serial", "refresh", "retry", "expire", "minimum-ttl"] {
                out.set_str(field, fields.long()?);
            }
        }
        AAAA => {
            let octets: [u8; 16] = fields.bytes(16)?.try_into().ok()?;
            let groups: Vec<u16> = octets.chunks(2).map(|pair| u16::from_be_bytes([pair[0], pair[1]])).collect();
            out.set_str("type", Value::from("AAAA"));
            out.set_str("ipv6", Value::from(groups_text(&groups, false).as_str()));
        }
        A6 => {
            out.set_str("type", Value::from("A6"));
            let masked = fields.bytes(1)?[0];
            out.set_str("masklen", i64::from(masked));
            let mut groups = Vec::new();
            if masked % 16 > 8 {
                groups.push(u16::from(fields.bytes(1)?[0]));
            }
            for _ in (usize::from(masked) + 8) / 16..8 {
                groups.push(u16::try_from(fields.short()?).ok()?);
            }
            out.set_str("ipv6", Value::from(groups_text(&groups, masked > 15).as_str()));
            if fields.at < fields.end {
                out.set_str("chain", Value::str(fields.name()?));
            }
        }
        SRV => {
            out.set_str("type", Value::from("SRV"));
            for field in ["pri", "weight", "port"] {
                out.set_str(field, fields.short()?);
            }
            out.set_str("target", Value::str(fields.name()?));
        }
        NAPTR => {
            out.set_str("type", Value::from("NAPTR"));
            for field in ["order", "pref"] {
                out.set_str(field, fields.short()?);
            }
            for field in ["flags", "services", "regex"] {
                out.set_str(field, Value::str(fields.string()?));
            }
            out.set_str("replacement", Value::str(fields.name()?));
        }
        _ => return Some((next, None)),
    }
    Some((next, Some(out)))
}

/// An IPv6 address as PHP writes it: the first run of zeros is left out.
fn groups_text(groups: &[u16], mut left_out: bool) -> String {
    let mut text = String::new();
    let mut within = left_out;
    if left_out {
        text.push(':');
    }
    for &group in groups {
        if group != 0 {
            if !text.is_empty() {
                within = false;
                text.push(':');
            }
            text.push_str(&format!("{group:x}"));
        } else if !left_out {
            left_out = true;
            within = true;
            text.push(':');
        } else if !within {
            text.push_str(":0");
        }
    }
    if left_out && within {
        text.push(':');
    }
    text
}

/// The data of one record.
struct Fields<'a> {
    answer: &'a [u8],
    at: usize,
    end: usize,
}

impl<'a> Fields<'a> {
    fn bytes(&mut self, count: usize) -> Option<&'a [u8]> {
        let found = self.answer.get(self.at..self.at + count)?;
        self.at += count;
        Some(found)
    }

    fn rest(&self) -> &'a [u8] {
        self.answer.get(self.at..self.end).unwrap_or_default()
    }

    fn short(&mut self) -> Option<i64> {
        let found = self.bytes(2)?;
        Some(i64::from(u16::from_be_bytes([found[0], found[1]])))
    }

    fn long(&mut self) -> Option<i64> {
        let found = self.bytes(4)?;
        Some(i64::from(u32::from_be_bytes([found[0], found[1], found[2], found[3]])))
    }

    fn string(&mut self) -> Option<Vec<u8>> {
        let length = self.bytes(1)?[0];
        Some(self.bytes(usize::from(length))?.to_vec())
    }

    fn name(&mut self) -> Option<Vec<u8>> {
        let (name, next) = expand(self.answer, self.at)?;
        self.at = next;
        Some(name)
    }
}

/// The number of records in each section, and where the first one starts.
fn sections(answer: &[u8]) -> Option<([u16; 3], usize)> {
    let count = |at: usize| Some(u16::from_be_bytes([*answer.get(at)?, *answer.get(at + 1)?]));
    let mut at = 12;
    for _ in 0..count(4)? {
        at = expand(answer, at)?.1 + 4;
    }
    Some(([count(6)?, count(8)?, count(10)?], at))
}

fn assign(args: &mut Args, index: usize, value: Array) {
    if args.len() > index {
        let old = args.cell(index).replace(Value::array(value));
        drop(old);
    }
}

fn dns_get_record(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = name_argument(interp, args, "hostname")?;
    let kinds = args.int_or(1, DNS_ANY);
    let raw = args.len() > 4 && args.bool(4);
    let authoritative = args.len() > 2;
    let additional = args.len() > 3;
    assign(args, 2, Array::new());
    assign(args, 3, Array::new());
    let all = ASKED.iter().fold(0, |all, &(bit, _)| all | bit);
    let asked: Vec<u16> = if raw {
        if !(1..=0xffff).contains(&kinds) {
            return Err(interp.value_error(
                "dns_get_record(): Argument #2 ($type) must be between 1 and 65535 when argument #5 ($raw) is true",
            ));
        }
        vec![kinds as u16]
    } else if kinds == DNS_ANY {
        vec![ANY]
    } else if kinds & !all != 0 {
        return Err(interp.value_error("dns_get_record(): Argument #2 ($type) must be a DNS_* constant"));
    } else {
        ASKED.iter().filter(|(bit, _)| kinds & bit != 0).map(|&(_, kind)| kind).collect()
    };
    // The additional records come with a question for anything.
    let extra = (additional && !raw && kinds != DNS_ANY).then_some(ANY);
    let (mut found, mut authorities, mut others) = (Array::new(), Array::new(), Array::new());
    for (index, kind) in asked.iter().copied().chain(extra).enumerate() {
        let stored = index < asked.len();
        let answer = match resolver::search(&name, kind) {
            Ok(answer) => answer,
            Err(Failure::NotFound) => continue,
            Err(failure) => {
                interp.warning(format!("dns_get_record(): {}", failure.message()))?;
                return Ok(Value::Bool(false));
            }
        };
        let Some((counts, mut at)) = sections(&answer) else {
            interp.warning("dns_get_record(): Unable to parse DNS data received")?;
            return Ok(Value::Bool(false));
        };
        let wanted = [kind, ANY, ANY];
        let targets = [stored.then_some(&mut found), authoritative.then_some(&mut authorities), additional.then_some(&mut others)];
        'sections: for ((count, wanted), target) in counts.into_iter().zip(wanted).zip(targets) {
            let mut target = target;
            // The authorities are only walked for what follows them.
            for _ in 0..count {
                let Some((next, record)) = record(&answer, at, wanted, raw) else {
                    break 'sections;
                };
                at = next;
                if let (Some(target), Some(record)) = (target.as_deref_mut(), record) {
                    target.push(Value::array(record));
                }
            }
            if !authoritative && !additional {
                break;
            }
        }
    }
    assign(args, 2, authorities);
    assign(args, 3, others);
    Ok(Value::array(found))
}

fn dns_get_mx(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = name_argument(interp, args, "hostname")?;
    let (mut hosts, mut weights) = (Array::new(), Array::new());
    if let Ok(answer) = resolver::search(&name, MX)
        && let Some((counts, mut at)) = sections(&answer)
    {
        for _ in 0..counts[0] {
            let Some((next, found)) = record(&answer, at, MX, false) else {
                break;
            };
            at = next;
            if let Some(found) = found
                && let (Some(host), Some(weight)) = (found.get_str("target"), found.get_str("pri"))
            {
                hosts.push(host);
                weights.push(weight);
            }
        }
    }
    let any = hosts.len() > 0;
    assign(args, 1, hosts);
    assign(args, 2, weights);
    Ok(Value::Bool(any))
}
