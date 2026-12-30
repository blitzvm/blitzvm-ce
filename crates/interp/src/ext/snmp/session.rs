//! The session: the address of the agent and what it is secured by
//! (`snmp_session_init` and `snmp_session_set_security`).
//!
//! Follows `ext/snmp/snmp.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{c_string, warning};
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_netsnmp::{Security, Settings, SubId, VERSION_3};
use std::ffi::CString;
use std::net::SocketAddr;

const MAX_NAME_LEN: usize = 128;
const SNMP_PORT: u16 = 161;

/// The arguments of a session, with where each came from for the messages.
pub struct Wanted<'a> {
    pub version: i64,
    pub hostname: &'a [u8],
    pub community: &'a [u8],
    pub timeout: i64,
    pub retries: i64,
    pub hostname_at: usize,
    pub timeout_at: usize,
}

/// `atoi`: the number the text starts with.
fn atoi(text: &[u8]) -> i64 {
    let text = text.trim_ascii_start();
    let (sign, digits) = match text.first() {
        Some(b'-') => (-1, &text[1..]),
        Some(b'+') => (1, &text[1..]),
        _ => (1, text),
    };
    let number = digits.iter().take_while(|b| b.is_ascii_digit());
    sign * number.fold(0i64, |n, b| n.saturating_mul(10).saturating_add(i64::from(b - b'0')))
}

/// `None` after a warning.
pub fn open(interp: &Interp, args: &Args, wanted: &Wanted) -> Result<Option<Settings>> {
    let refuse = |at: usize, text: &str| Err(interp.argument_value_error(args, at, text));
    if wanted.hostname.len() >= MAX_NAME_LEN {
        return refuse(wanted.hostname_at, &format!("length must be lower than {MAX_NAME_LEN}"));
    }
    if wanted.community.is_empty() {
        return refuse(wanted.hostname_at + 1, "must not be empty");
    }
    if wanted.timeout < -1 {
        return refuse(wanted.timeout_at, &format!("must be between -1 and {}", i64::MAX));
    }
    if wanted.retries < -1 || wanted.retries > i64::from(i32::MAX) {
        return refuse(wanted.timeout_at + 1, &format!("must be between -1 and {}", i32::MAX));
    }

    let mut host = wanted.hostname;
    let mut port = None;
    let force_ipv6 = host.first() == Some(&b'[');
    if force_ipv6 {
        let Some(end) = host.iter().position(|&b| b == b']') else {
            return refuse(wanted.hostname_at, "has a malformed IPv6 address, closing square bracket missing");
        };
        port = host[end + 1..].strip_prefix(b":").map(atoi);
        host = &host[1..end];
    } else if let Some(colon) = host.iter().position(|&b| b == b':') {
        port = Some(atoi(&host[colon + 1..]));
        host = &host[..colon];
    }
    let port = match port.map(u16::try_from) {
        None => SNMP_PORT,
        Some(Ok(port)) => port,
        Some(Err(_)) => return refuse(wanted.hostname_at, &format!("remote port must be between 0 and {}", u16::MAX)),
    };

    // The library wants IPv6 addresses marked, so names are looked up first.
    let host = String::from_utf8_lossy(host);
    let addresses = match crate::ext::standard::file::resolve(&host, port) {
        Ok(addresses) => addresses,
        Err(failure) => {
            for message in failure.warnings {
                warning(interp, args, message.as_bytes())?;
            }
            return Ok(None);
        }
    };
    let Some(address) = addresses.iter().find(|a| !force_ipv6 || a.is_ipv6()) else {
        warning(interp, args, &[&b"Unknown failure while resolving '"[..], wanted.hostname, b"'"].concat())?;
        return Ok(None);
    };
    let mut peername = match address {
        SocketAddr::V4(address) => address.ip().to_string(),
        SocketAddr::V6(address) => format!("udp6:[{}]", address.ip()),
    };
    if port != SNMP_PORT {
        peername.push_str(&format!(":{port}"));
    }

    Ok(Some(Settings {
        version: wanted.version,
        peername: c_string(peername.as_bytes()),
        community: c_string(wanted.community),
        security: (wanted.version == VERSION_3).then(|| Security {
            level: c"noAuthNoPriv".into(),
            authentication: None,
            privacy: None,
            context_name: None,
            context_engine_id: None,
        }),
        timeout: wanted.timeout,
        retries: wanted.retries as i32,
    }))
}

const AUTHENTICATION: [(&str, [SubId; 10]); 4] = [
    ("SHA", [1, 3, 6, 1, 6, 3, 10, 1, 1, 3]),
    ("SHA256", [1, 3, 6, 1, 6, 3, 10, 1, 1, 5]),
    ("SHA512", [1, 3, 6, 1, 6, 3, 10, 1, 1, 7]),
    ("MD5", [1, 3, 6, 1, 6, 3, 10, 1, 1, 2]),
];

const PRIVACY: [&str; 3] = ["DES", "AES128", "AES"];

/// The security arguments; `None` is one the call left out.
pub struct Given<'a> {
    pub level: &'a [u8],
    pub authentication: Option<&'a [u8]>,
    pub authentication_pass: Option<&'a [u8]>,
    pub privacy: Option<&'a [u8]>,
    pub privacy_pass: Option<&'a [u8]>,
    pub context_name: Option<&'a [u8]>,
    pub context_engine_id: Option<&'a [u8]>,
    /// Where the authentication protocol and the engine ID are among the
    /// arguments.
    pub authentication_at: usize,
    pub engine_id_at: usize,
}

/// Sets what `given` names on `security`; `false` after a warning.
pub fn secure(interp: &Interp, args: &Args, given: &Given, security: &mut Security) -> Result<bool> {
    let is = |names: &[&str]| names.iter().any(|name| given.level.eq_ignore_ascii_case(name.as_bytes()));
    let (level, authenticated, private): (&std::ffi::CStr, _, _) = if is(&["noAuthNoPriv", "nanp"]) {
        (c"noAuthNoPriv", false, false)
    } else if is(&["authNoPriv", "anp"]) {
        (c"authNoPriv", true, false)
    } else if is(&["authPriv", "ap"]) {
        (c"authPriv", true, true)
    } else {
        return Err(interp.value_error(
            "Security level must be one of \"noAuthNoPriv\", \"authNoPriv\", or \"authPriv\"",
        ));
    };
    security.level = level.into();

    let missing = |at: usize| {
        interp.argument_value_error(args, at, "cannot be null when security level is \"authNoPriv\" or \"authPriv\"")
    };
    let at = given.authentication_at;
    if authenticated {
        let name = given.authentication.ok_or_else(|| missing(at))?;
        let Some((protocol, oid)) = AUTHENTICATION.iter().find(|(p, _)| name.eq_ignore_ascii_case(p.as_bytes())) else {
            return Err(interp.value_error(
                "Authentication protocol must be \"SHA\" or \"SHA256\" or \"SHA512\" or \"MD5\"",
            ));
        };
        let pass = given.authentication_pass.ok_or_else(|| missing(at + 1))?;
        if !key_can_be_made(interp, args, oid, "authentication", pass)? {
            return Ok(false);
        }
        security.authentication = Some((c_string(protocol.as_bytes()), c_string(pass)));

        if private {
            let only_private = |at: usize| interp.argument_value_error(args, at, "cannot be null when security level is \"authPriv\"");
            let name = given.privacy.ok_or_else(|| only_private(at + 2))?;
            let Some(protocol) = PRIVACY.iter().find(|p| name.eq_ignore_ascii_case(p.as_bytes())) else {
                return Err(interp.value_error("Security protocol must be one of \"DES\", \"AES128\", or \"AES\""));
            };
            let pass = given.privacy_pass.ok_or_else(|| only_private(at + 3))?;
            if !key_can_be_made(interp, args, oid, "privacy", pass)? {
                return Ok(false);
            }
            security.privacy = Some((c_string(protocol.as_bytes()), c_string(pass)));
        }
    }

    if let Some(name) = given.context_name {
        security.context_name = Some(c_string(name));
    }
    if let Some(id) = given.context_engine_id.filter(|id| !id.is_empty()) {
        let id: CString = c_string(id);
        if !blitz_netsnmp::is_engine_id(&id) {
            return Err(interp.argument_value_error(args, given.engine_id_at, "must be a valid context engine ID"));
        }
        security.context_engine_id = Some(id);
    }
    Ok(true)
}

fn key_can_be_made(interp: &Interp, args: &Args, protocol: &[SubId], what: &str, pass: &[u8]) -> Result<bool> {
    let Err(code) = blitz_netsnmp::check_key(protocol, pass) else { return Ok(true) };
    let mut message = format!("Error generating a key for {what} pass phrase '").into_bytes();
    message.extend_from_slice(pass);
    message.extend_from_slice(b"': ");
    message.extend_from_slice(&blitz_netsnmp::api_error_text(code));
    warning(interp, args, &message)?;
    Ok(false)
}
