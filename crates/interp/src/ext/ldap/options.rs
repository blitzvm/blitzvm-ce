//! `ldap_get_option`, `ldap_set_option`, the error functions and
//! `ldap_escape`.
//!
//! Follows `ext/ldap/ldap.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::controls::{self, to_array};
use super::{State, link, link_of};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_ldap as ldap;
use blitz_runtime::{Value, convert};

const DEREF: i32 = 0x02;
const SIZELIMIT: i32 = 0x03;
const TIMELIMIT: i32 = 0x04;
const REFERRALS: i32 = 0x08;
const RESTART: i32 = 0x09;
const PROTOCOL_VERSION: i32 = 0x11;
const SERVER_CONTROLS: i32 = 0x12;
const CLIENT_CONTROLS: i32 = 0x13;
const HOST_NAME: i32 = 0x30;
const ERROR_NUMBER: i32 = 0x31;
const ERROR_STRING: i32 = 0x32;
const MATCHED_DN: i32 = 0x33;
const DEBUG_LEVEL: i32 = 0x5001;
const TIMEOUT: i32 = 0x5002;
const NETWORK_TIMEOUT: i32 = 0x5005;
const SASL_MECH: i32 = 0x6100;
const SASL_AUTHZID: i32 = 0x6103;
const SASL_NOCANON: i32 = 0x610b;
const SASL_USERNAME: i32 = 0x610c;
const TLS_CACERTFILE: i32 = 0x6002;
const TLS_REQUIRE_CERT: i32 = 0x6006;
const TLS_PROTOCOL_MIN: i32 = 0x6007;
const TLS_RANDOM_FILE: i32 = 0x6009;
const TLS_CRLCHECK: i32 = 0x600b;
const TLS_DHFILE: i32 = 0x600e;
const TLS_CRLFILE: i32 = 0x6010;
const TLS_PACKAGE: i32 = 0x6011;
const TLS_PROTOCOL_MAX: i32 = 0x601b;
const KEEPALIVE_IDLE: i32 = 0x6300;
const KEEPALIVE_INTERVAL: i32 = 0x6302;

/// The options that name a file or ciphers for TLS.
fn is_tls_text(option: i32) -> bool {
    (TLS_CACERTFILE..TLS_REQUIRE_CERT).contains(&option)
        || (0x6008..=TLS_RANDOM_FILE).contains(&option)
        || option == TLS_DHFILE
        || option == TLS_CRLFILE
}

pub(super) fn register(table: &mut Table) {
    table.add("ldap_get_option", get_option);
    table.add("ldap_set_option", set_option);
    table.add("ldap_errno", |interp, args| {
        let link = link(interp, args, 0)?;
        Ok(Value::Int(link.conn.ldap.get_int(ERROR_NUMBER).unwrap_or_default().into()))
    });
    table.add("ldap_error", |interp, args| {
        let link = link(interp, args, 0)?;
        let code = link.conn.ldap.get_int(ERROR_NUMBER).unwrap_or_default();
        Ok(Value::str(ldap::error_string(code)))
    });
    table.add("ldap_err2str", |_, args| Ok(Value::str(ldap::error_string(args.int(0) as i32))));
    table.add("ldap_escape", escape);
}

fn invalid_option(interp: &Interp, args: &Args) -> crate::control::Unwind {
    interp.argument_value_error(args, 1, "must be a valid LDAP option")
}

fn get_option(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link_of(interp, &args.get(0))?;
    let global = ldap::Connection::global();
    let Some(session) = link.as_ref().map(|l| &l.conn.ldap).or(global.as_ref()) else {
        return Ok(Value::Bool(false));
    };
    let option = convert::to_int(&args.get(1)) as i32;
    let value = match option {
        DEREF | SIZELIMIT | TIMELIMIT | PROTOCOL_VERSION | ERROR_NUMBER | REFERRALS | RESTART | SASL_NOCANON
        | TLS_REQUIRE_CERT | TLS_CRLCHECK | TLS_PROTOCOL_MIN | TLS_PROTOCOL_MAX
        | KEEPALIVE_IDLE..=KEEPALIVE_INTERVAL => session.get_int(option).map(|v| Value::Int(v.into())),
        NETWORK_TIMEOUT | TIMEOUT => session.get_seconds(option).map(Value::Int),
        ERROR_STRING | HOST_NAME | MATCHED_DN | SASL_MECH..=SASL_AUTHZID | SASL_USERNAME | TLS_PACKAGE => {
            session.get_text(option).filter(|v| !v.is_empty()).map(Value::str)
        }
        option if is_tls_text(option) => session.get_text(option).filter(|v| !v.is_empty()).map(Value::str),
        SERVER_CONTROLS | CLIENT_CONTROLS => {
            session.get_controls(option).map(|controls| to_array(session, &controls, true))
        }
        _ => return Err(invalid_option(interp, args)),
    };
    let Some(value) = value else {
        return Ok(Value::Bool(false));
    };
    if args.len() > 2 {
        let cell = args.cell(2);
        interp.write_reference(&cell, value);
    }
    Ok(Value::Bool(true))
}

/// The value of a whole-number option.
fn whole(interp: &Interp, args: &Args, what: &str) -> Result<i64> {
    let value = args.get(2);
    let numeric = match &value {
        Value::Array(_) | Value::Object(_) => false,
        Value::String(text) => text.trim_ascii_start().first().is_some_and(|c| b"+-.0123456789".contains(c)),
        _ => true,
    };
    if !numeric {
        return Err(interp.type_error(format!(
            "{}(): Argument #3 ($value) must be of type int for {what}, {} given",
            args.function.name,
            value.type_name()
        )));
    }
    Ok(convert::to_int(&value))
}

fn set_option(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link_of(interp, &args.get(0))?;
    let global = ldap::Connection::global();
    let Some(session) = link.as_ref().map(|l| &l.conn.ldap).or(global.as_ref()) else {
        return Ok(Value::Bool(false));
    };
    let option = args.int(1) as i32;
    if matches!(option, TLS_REQUIRE_CERT | TLS_CRLCHECK | TLS_PROTOCOL_MIN | TLS_PROTOCOL_MAX) || is_tls_text(option) {
        interp.state::<State>().tls_current.set(false);
    }
    let set = match option {
        TLS_REQUIRE_CERT | TLS_CRLCHECK | TLS_PROTOCOL_MIN | TLS_PROTOCOL_MAX | DEREF | SIZELIMIT | TIMELIMIT
        | PROTOCOL_VERSION | ERROR_NUMBER | DEBUG_LEVEL | KEEPALIVE_IDLE..=KEEPALIVE_INTERVAL => {
            let value = whole(interp, args, "the given option")?;
            let Ok(value) = i32::try_from(value) else {
                return Err(interp.argument_value_error(args, 2, "is too large"));
            };
            session.set_int(option, value)
        }
        NETWORK_TIMEOUT => {
            let seconds = whole(interp, args, "the LDAP_OPT_NETWORK_TIMEOUT option")?;
            session.set_seconds(option, seconds)
        }
        TIMEOUT => {
            let seconds = whole(interp, args, "the LDAP_OPT_TIMEOUT option")?;
            session.set_seconds(option, seconds)
        }
        ERROR_STRING | HOST_NAME | MATCHED_DN | SASL_MECH..=SASL_AUTHZID => {
            session.set_text(option, &interp.to_string(&args.get(2))?)
        }
        option if is_tls_text(option) => session.set_text(option, &interp.to_string(&args.get(2))?),
        REFERRALS | RESTART | SASL_NOCANON => session.set_switch(option, args.bool(2)),
        SERVER_CONTROLS | CLIENT_CONTROLS => {
            let Value::Array(table) = args.get(2) else {
                let name = if option == SERVER_CONTROLS { "LDAP_OPT_SERVER_CONTROLS" } else { "LDAP_OPT_CLIENT_CONTROLS" };
                return Err(interp.type_error(format!(
                    "{}(): Argument #3 ($value) must be of type array for the {name} option, {} given",
                    args.function.name,
                    args.get(2).type_name()
                )));
            };
            match controls::from_array(interp, args, 2, session, &table)? {
                Ok(controls) => session.set_controls(option, &controls),
                Err(()) => false,
            }
        }
        _ => return Err(invalid_option(interp, args)),
    };
    Ok(Value::Bool(set))
}

const ESCAPE_FILTER: i64 = 0x01;
const ESCAPE_DN: i64 = 0x02;

fn escape(_: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.str(0);
    let ignore = args.str(1);
    let flags = args.int(2);
    let mut map = [flags & (ESCAPE_FILTER | ESCAPE_DN) == 0; 256];
    let mut mark = |characters: &[u8], escaped: bool| {
        for &c in characters {
            map[usize::from(c)] = escaped;
        }
    };
    if flags & ESCAPE_FILTER != 0 {
        mark(b"\\*()\0", true);
    }
    if flags & ESCAPE_DN != 0 {
        mark(b"\\,=+<>;\"#\r", true);
    }
    mark(&ignore, false);
    let mut escaped = Vec::with_capacity(value.len());
    for (index, &byte) in value.iter().enumerate() {
        // A space at either end of a name is escaped whatever is ignored.
        let edge = flags & ESCAPE_DN != 0 && byte == b' ' && (index == 0 || index + 1 == value.len());
        if map[usize::from(byte)] || edge {
            escaped.extend_from_slice(format!("\\{byte:02x}").as_bytes());
        } else {
            escaped.push(byte);
        }
    }
    Ok(Value::str(escaped))
}
