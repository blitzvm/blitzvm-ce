//! The requests: what `php_snmp`, `php_snmp_parse_oid` and
//! `php_snmp_internal` do for every get, walk and set.
//!
//! Follows `ext/snmp/snmp.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::object::{self, State};
use super::session::{self, Given, Wanted};
use super::value::value;
use super::{Globals, c_string, warning, without_nul};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_netsnmp::{
    Connection, MSG_GET, MSG_GETBULK, MSG_GETNEXT, MSG_SET, Pdu, Reply, Settings, SubId, VERSION_1, VERSION_2C, VERSION_3,
};
use blitz_runtime::{Array, Key, Value};
use std::ffi::CString;

pub const ERRNO_NOERROR: i64 = 0;
const ERRNO_GENERIC: i64 = 1 << 1;
const ERRNO_TIMEOUT: i64 = 1 << 2;
const ERRNO_ERROR_IN_REPLY: i64 = 1 << 3;
const ERRNO_OID_NOT_INCREASING: i64 = 1 << 4;
const ERRNO_OID_PARSING_ERROR: i64 = 1 << 5;
const ERRNO_MULTIPLE_SET_QUERIES: i64 = 1 << 6;

const ERR_NOERROR: i64 = 0;
const ERR_TOOBIG: i64 = 1;
const ERR_NOSUCHNAME: i64 = 2;

#[derive(Clone, Copy, PartialEq)]
pub enum Command {
    Get,
    GetNext,
    Walk,
    Set,
}

/// How the names of a list of answers are chosen.
#[derive(Clone, Copy, PartialEq)]
pub enum Keys {
    /// Numbered, without names.
    Numbers,
    Names,
    /// The names as the caller wrote them (`get` with `$preserveKeys`).
    Original,
    /// What follows the walked name (`walk` with `$suffixAsKey`).
    Suffix,
}

/// One object of a request.
struct Target {
    text: Vec<u8>,
    kind: u8,
    value: CString,
    name: Vec<SubId>,
}

struct Query {
    command: Command,
    keys: Keys,
    objects: Vec<Target>,
    array_output: bool,
    step: usize,
    non_repeaters: i64,
    max_repetitions: i64,
    retrieval: i64,
    increasing_check: bool,
}

/// Reports a failure as `php_snmp_error` does: kept on the object, then
/// thrown or warned of.
fn fail(interp: &Interp, args: &Args, kind: i64, message: &[u8]) -> Result<()> {
    if let Some(object) = &args.this {
        let state = object::state(object);
        state.errno.set(kind);
        *state.error.borrow_mut() = message[..message.len().min(254)].to_vec();
        let enabled = object::int(object, "exceptions_enabled");
        if kind != ERRNO_NOERROR && enabled & kind != 0 {
            return Err(object::exception(interp, kind, message));
        }
    }
    if kind == ERRNO_NOERROR { Ok(()) } else { warning(interp, args, message) }
}

/// The object identifiers, types and values of a request; `None` after a
/// report.
fn objects(interp: &Interp, args: &Args, command: Command, at: usize) -> Result<Option<Vec<Target>>> {
    let new = |text: Vec<u8>| Target { text, kind: 0, value: CString::default(), name: Vec::new() };
    let given = args.get(at);
    let mut objects = Vec::new();
    if let Value::Array(names) = &given {
        if names.is_empty() {
            return Err(interp.argument_value_error(args, at, "must not be empty when passed as an array"));
        }
        let (kinds, values) = (args.get(at + 1), args.get(at + 2));
        let mut next_kind = match &kinds {
            Value::Array(kinds) => kinds.values().collect::<Vec<_>>(),
            _ => Vec::new(),
        }
        .into_iter();
        let mut next_value = match &values {
            Value::Array(values) => values.values().collect::<Vec<_>>(),
            _ => Vec::new(),
        }
        .into_iter();
        let needs = |index: usize, what: &str, object: &[u8]| {
            let object = String::from_utf8_lossy(object);
            interp.argument_value_error(args, index, &format!("must contain a {what} for object ID '{object}'"))
        };
        for name in names.values() {
            let mut object = new(interp.to_string(&name)?.to_vec());
            if command == Command::Set {
                match &kinds {
                    Value::Array(_) => {
                        let kind = next_kind.next().ok_or_else(|| needs(at + 1, "type", &object.text))?;
                        let kind = interp.to_string(&kind)?;
                        let [kind] = kind[..] else {
                            return Err(interp.argument_value_error(args, at + 1, "must be a single character"));
                        };
                        object.kind = kind;
                    }
                    one => object.kind = interp.to_string(one)?.first().copied().unwrap_or(0),
                }
                object.value = match &values {
                    Value::Array(_) => {
                        let value = next_value.next().ok_or_else(|| needs(at + 2, "value", &object.text))?;
                        c_string(&interp.to_string(&value)?)
                    }
                    one => c_string(&interp.to_string(one)?),
                };
            }
            objects.push(object);
        }
    } else {
        let mut object = new(interp.to_string(&given)?.to_vec());
        if command == Command::Set {
            for (index, what) in [(at + 1, "Type"), (at + 2, "Value")] {
                if matches!(args.get(index), Value::Array(_)) {
                    return Err(interp.type_error(format!("{what} must be of type string when object ID is a string")));
                }
            }
            let kind = args.str(at + 1);
            let [kind] = kind[..] else {
                return Err(interp.argument_value_error(args, at + 1, "must be a single character"));
            };
            object.kind = kind;
            object.value = c_string(&args.str(at + 2));
        }
        objects.push(object);
    }

    if command == Command::Walk && objects.len() > 1 {
        fail(interp, args, ERRNO_OID_PARSING_ERROR, b"Multi OID walks are not supported!")?;
        return Ok(None);
    }
    for object in &mut objects {
        // An empty name on a walk is the top of the tree.
        if command == Command::Walk && object.text.first().is_none_or(|&b| b == 0) {
            object.name = vec![1, 3, 6, 1, 2, 1];
            continue;
        }
        let Some(name) = blitz_netsnmp::parse_oid(&c_string(&object.text)) else {
            let message = [&b"Invalid object identifier: "[..], &object.text].concat();
            fail(interp, args, ERRNO_OID_PARSING_ERROR, &message)?;
            return Ok(None);
        };
        object.name = name;
    }
    Ok(Some(objects))
}

fn joined(parts: &[&[u8]]) -> Vec<u8> {
    parts.concat()
}

/// Sends the request and collects the answers; `false` where it failed.
fn run(interp: &Interp, args: &Args, settings: &Settings, mut query: Query) -> Result<Value> {
    fail(interp, args, ERRNO_NOERROR, b"")?;

    let root = match query.command {
        Command::Walk => query.objects[0].name.clone(),
        _ => Vec::new(),
    };
    let mut offset = if query.command == Command::Walk { query.objects.len() } else { 0 };

    let connection = match Connection::open(settings) {
        Ok(connection) => connection,
        Err(message) => {
            warning(interp, args, &joined(&[b"Could not open snmp connection: ", &message]))?;
            return Ok(Value::Bool(false));
        }
    };
    if query.command == Command::Set && query.objects.len() > query.step {
        fail(interp, args, ERRNO_MULTIPLE_SET_QUERIES, b"Cannot fit all OIDs for SET query into one packet, using multiple queries")?;
    }

    let mut found: Option<Array> = None;
    let mut single: Option<Value> = None;
    let mut retry: Option<Pdu> = None;
    let mut walking = true;
    while walking {
        walking = false;
        let pdu = match retry.take() {
            Some(pdu) => pdu,
            None if query.command == Command::Walk => {
                let mut pdu = if settings.version == VERSION_1 {
                    Pdu::new(MSG_GETNEXT)
                } else {
                    let mut pdu = Pdu::new(MSG_GETBULK);
                    pdu.set_bulk(query.non_repeaters, query.max_repetitions);
                    pdu
                };
                pdu.add_null(&query.objects[0].name);
                pdu
            }
            None => {
                let mut pdu = Pdu::new(match query.command {
                    Command::Get => MSG_GET,
                    Command::GetNext => MSG_GETNEXT,
                    _ => MSG_SET,
                });
                let mut count = 0;
                while offset < query.objects.len() && count < query.step {
                    let object = &query.objects[offset];
                    if query.command == Command::Set {
                        if let Err(code) = pdu.add(&object.name, object.kind, &object.value) {
                            let message = joined(&[
                                b"Could not add variable: OID='",
                                &blitz_netsnmp::print_oid(&object.name),
                                b"' type='",
                                &[object.kind],
                                b"' value='",
                                object.value.to_bytes(),
                                b"': ",
                                &blitz_netsnmp::api_error_text(code),
                            ]);
                            fail(interp, args, ERRNO_OID_PARSING_ERROR, &message)?;
                            return Ok(Value::Bool(false));
                        }
                    } else {
                        pdu.add_null(&object.name);
                    }
                    offset += 1;
                    count += 1;
                }
                if count == 0 {
                    return Ok(Value::Bool(false));
                }
                pdu
            }
        };

        let response = match connection.send(pdu) {
            Reply::Response(response) => response,
            Reply::Timeout => {
                let message = joined(&[b"No response from ", settings.peername.to_bytes()]);
                fail(interp, args, ERRNO_TIMEOUT, &message)?;
                return Ok(Value::Bool(false));
            }
            Reply::Error(message) => {
                fail(interp, args, ERRNO_GENERIC, &joined(&[b"Fatal error: ", &message]))?;
                return Ok(Value::Bool(false));
            }
        };

        let status = response.error_status();
        if status == ERR_NOERROR {
            if query.command == Command::Set {
                if offset < query.objects.len() {
                    walking = true;
                    continue;
                }
                return Ok(Value::Bool(true));
            }
            for variable in response.variables() {
                // endOfMibView, noSuchObject and noSuchInstance are not values.
                if matches!(variable.kind(), 0x80..=0x82) {
                    if query.command == Command::Walk && found.is_some() {
                        break;
                    }
                    let message = joined(&[
                        b"Error in packet at '",
                        &blitz_netsnmp::print_oid(variable.name()),
                        b"': ",
                        &variable.print(2048).unwrap_or_default(),
                    ]);
                    fail(interp, args, ERRNO_ERROR_IN_REPLY, &message)?;
                    continue;
                }

                if query.command == Command::Walk && !variable.name().starts_with(&root) {
                    // Past the subtree; if nothing was in it, the name itself
                    // is asked for.
                    if found.is_none() {
                        query.command = Command::Get;
                        offset = 0;
                        walking = true;
                    } else {
                        walking = false;
                    }
                    break;
                }

                let got = value(interp, args, variable, query.retrieval)?;
                if !query.array_output {
                    single = Some(got);
                    break;
                }
                let array = found.get_or_insert_with(Array::new);
                match query.keys {
                    Keys::Numbers => {
                        array.push(got);
                    }
                    Keys::Original if query.command == Command::Get => {
                        match query.objects.iter_mut().find(|object| object.name == variable.name()) {
                            Some(object) => {
                                // Each name is used once.
                                object.name.clear();
                                array.set(Key::from_bytes(&object.text), got);
                            }
                            None => {
                                let message = joined(&[
                                    b"Could not find original OID name for '",
                                    &blitz_netsnmp::print_oid(variable.name()),
                                    b"'",
                                ]);
                                warning(interp, args, &message)?;
                            }
                        }
                    }
                    Keys::Suffix if query.command == Command::Walk => {
                        let parts: Vec<String> = variable.name()[root.len()..].iter().map(ToString::to_string).collect();
                        array.set(Key::from_bytes(parts.join(".").as_bytes()), got);
                    }
                    _ => array.set(Key::from_bytes(&blitz_netsnmp::print_oid(variable.name())), got),
                }
                // An agent may answer for ever.
                interp.check_result_size(variable.name().len())?;

                if query.command == Command::Walk {
                    if query.increasing_check && query.objects[0].name.as_slice() >= variable.name() {
                        let message = joined(&[b"Error: OID not increasing: ", &blitz_netsnmp::print_oid(variable.name())]);
                        fail(interp, args, ERRNO_OID_NOT_INCREASING, &message)?;
                        walking = false;
                    } else {
                        query.objects[0].name = variable.name().to_vec();
                        walking = true;
                    }
                }
            }
            if offset < query.objects.len() {
                walking = true;
            }
            continue;
        }

        let walk = query.command == Command::Walk;
        // The answer will not fit into one packet.
        if walk && status == ERR_TOOBIG && query.max_repetitions > 1 {
            query.max_repetitions /= 2;
            walking = true;
            continue;
        }
        // Version 1 ends a walk of the last subtree with noSuchName.
        if walk && status == ERR_NOSUCHNAME && found.is_some() {
            continue;
        }
        let single_ask = matches!(query.command, Command::Get | Command::GetNext);
        if single_ask && status == ERR_TOOBIG && query.step > 1 {
            offset = offset.saturating_sub(query.step);
            query.step /= 2;
            walking = true;
            continue;
        }
        let index = response.error_index();
        let bad = usize::try_from(index - 1).ok().and_then(|at| response.variables().get(at).copied());
        let status_text = blitz_netsnmp::error_status_text(status);
        let message = match bad {
            Some(variable) => joined(&[b"Error in packet at '", &blitz_netsnmp::print_oid(variable.name()), b"': ", &status_text]),
            None => joined(&[format!("Error in packet at {index} object_id: ").as_bytes(), &status_text]),
        };
        fail(interp, args, ERRNO_ERROR_IN_REPLY, &message)?;
        // Ask again without the object that was refused.
        if single_ask {
            let command = if query.command == Command::Get { MSG_GET } else { MSG_GETNEXT };
            if let Some(fixed) = response.fixed(command) {
                retry = Some(fixed);
                walking = true;
                continue;
            }
        }
        return Ok(Value::Bool(false));
    }

    Ok(match (single, found) {
        (Some(value), _) => value,
        (None, Some(array)) => Value::array(array),
        (None, None) => Value::Bool(false),
    })
}

/// A function: it opens a session of its own.
fn once(interp: &Interp, args: &mut Args, command: Command, keys: Keys, version: i64) -> Result<Value> {
    let v3 = version == VERSION_3;
    let oid_at = if v3 { 7 } else { 2 };
    let timeout_at = oid_at + if command == Command::Set { 3 } else { 1 };
    let hostname = without_nul(interp, args, 0)?;
    let community = without_nul(interp, args, 1)?;
    let Some(objects) = objects(interp, args, command, oid_at)? else { return Ok(Value::Bool(false)) };
    let wanted = Wanted {
        version,
        hostname: &hostname,
        community: &community,
        timeout: args.int_or(timeout_at, -1),
        retries: args.int_or(timeout_at + 1, -1),
        hostname_at: 0,
        timeout_at,
    };
    let Some(mut settings) = session::open(interp, args, &wanted)? else { return Ok(Value::Bool(false)) };
    if let Some(security) = &mut settings.security {
        let [level, authentication, authentication_pass, privacy, privacy_pass] = [2, 3, 4, 5, 6].map(|at| args.str(at));
        let given = Given {
            level: &level,
            authentication: Some(&authentication),
            authentication_pass: Some(&authentication_pass),
            privacy: Some(&privacy),
            privacy_pass: Some(&privacy_pass),
            context_name: None,
            context_engine_id: None,
            authentication_at: 3,
            engine_id_at: 0,
        };
        if !session::secure(interp, args, &given, security)? {
            return Ok(Value::Bool(false));
        }
    }
    let query = Query {
        command,
        keys,
        array_output: command == Command::Walk || (command != Command::Set && matches!(args.get(oid_at), Value::Array(_))),
        step: objects.len(),
        objects,
        non_repeaters: 0,
        max_repetitions: 20,
        retrieval: interp.state::<Globals>().valueretrieval.get(),
        increasing_check: true,
    };
    run(interp, args, &settings, query)
}

/// A method: it uses the object's session and settings.
pub fn method(interp: &Interp, args: &mut Args, command: Command) -> Result<Value> {
    let this = object::this(interp, args)?;
    let state: std::rc::Rc<State> = object::state(&this);
    let Some(objects) = objects(interp, args, command, 0)? else { return Ok(Value::Bool(false)) };
    let Some(settings) = state.settings.borrow().clone() else {
        return Err(interp.error("Invalid or uninitialized SNMP object"));
    };
    let keys = match command {
        Command::Get if args.bool(1) => Keys::Original,
        Command::Walk if args.bool(1) => Keys::Suffix,
        _ => Keys::Names,
    };
    let (mut max_repetitions, non_repeaters) = match command {
        // The stub says -1 for the non-repeaters; left out, none are asked.
        Command::Walk => (args.int_or(2, -1), args.int_or(3, 0).max(0)),
        _ => (-1, 0),
    };
    let max_oids = usize::try_from(object::int(&this, "max_oids")).unwrap_or(0);
    let mut step = objects.len();
    if max_oids > 0 {
        step = max_oids;
        if max_repetitions < 0 {
            max_repetitions = max_oids as i64;
        }
    }
    if max_repetitions < 0 {
        max_repetitions = 20;
    }
    let query = Query {
        command,
        keys,
        array_output: command == Command::Walk || (command != Command::Set && matches!(args.get(0), Value::Array(_))),
        step,
        objects,
        non_repeaters,
        max_repetitions,
        retrieval: object::int(&this, "valueretrieval"),
        increasing_check: object::int(&this, "oid_increasing_check") != 0,
    };
    let before = blitz_netsnmp::output_options();
    blitz_netsnmp::set_output_options(&object::output_options(&this, &state));
    let result = run(interp, args, &settings, query);
    blitz_netsnmp::set_output_options(&before);
    result
}

macro_rules! functions {
    ($table:ident, $($name:literal => $command:ident, $keys:ident, $version:ident;)*) => {
        $($table.add($name, |interp, args| once(interp, args, Command::$command, Keys::$keys, $version));)*
    };
}

pub fn register(table: &mut Table) {
    functions! { table,
        "snmpget" => Get, Names, VERSION_1;
        "snmpgetnext" => GetNext, Names, VERSION_1;
        "snmpwalk" => Walk, Numbers, VERSION_1;
        "snmprealwalk" => Walk, Names, VERSION_1;
        "snmpset" => Set, Names, VERSION_1;
        "snmp2_get" => Get, Names, VERSION_2C;
        "snmp2_getnext" => GetNext, Names, VERSION_2C;
        "snmp2_walk" => Walk, Numbers, VERSION_2C;
        "snmp2_real_walk" => Walk, Names, VERSION_2C;
        "snmp2_set" => Set, Names, VERSION_2C;
        "snmp3_get" => Get, Names, VERSION_3;
        "snmp3_getnext" => GetNext, Names, VERSION_3;
        "snmp3_walk" => Walk, Numbers, VERSION_3;
        "snmp3_real_walk" => Walk, Names, VERSION_3;
        "snmp3_set" => Set, Names, VERSION_3;
    }
    table.alias("snmpwalkoid", "snmprealwalk");
}
