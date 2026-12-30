//! Controls as arrays: `php_ldap_control_from_array` and
//! `_php_ldap_control_to_array`.
//!
//! Follows `ext/ldap/ldap.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::warn;
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_ldap as ldap;
use blitz_runtime::{Array, Key, Value, convert};

const PAGED_RESULTS: &[u8] = b"1.2.840.113556.1.4.319";
const ASSERT: &[u8] = b"1.3.6.1.1.12";
const VALUES_RETURN_FILTER: &[u8] = b"1.2.826.0.1.3344810.2.3";
const PRE_READ: &[u8] = b"1.3.6.1.1.13.1";
const POST_READ: &[u8] = b"1.3.6.1.1.13.2";
const SORT_REQUEST: &[u8] = b"1.2.840.113556.1.4.473";
const VLV_REQUEST: &[u8] = b"2.16.840.1.113730.3.4.9";

/// The controls of the argument at `index`: `Ok(Ok(None))` for none, and
/// `Ok(Err(()))` when one could not be made, which a warning has said.
pub(super) fn argument(
    interp: &Interp,
    args: &Args,
    index: usize,
    session: &ldap::Connection,
) -> Result<std::result::Result<Option<Vec<ldap::Control>>, ()>> {
    let Some(Value::Array(table)) = args.non_null(index) else {
        return Ok(Ok(None));
    };
    Ok(from_array(interp, args, index, session, &table)?.map(Some))
}

pub(super) fn from_array(
    interp: &Interp,
    args: &Args,
    index: usize,
    session: &ldap::Connection,
    table: &Array,
) -> Result<std::result::Result<Vec<ldap::Control>, ()>> {
    let mut controls = Vec::new();
    for value in table.values() {
        let Value::Array(control) = value else {
            let name = args.function.params.get(index).map_or("", |p| p.name.as_str());
            return Err(interp.type_error(format!(
                "{}(): Argument #{} (${name}) must contain only arrays, where each array is a control",
                args.function.name,
                index + 1
            )));
        };
        match control_from(interp, args, session, &control)? {
            Some(control) => controls.push(control),
            None => return Ok(Err(())),
        }
    }
    Ok(Ok(controls))
}

fn required(interp: &Interp, args: &Args, table: &Array, key: &str, message: &str) -> Result<Value> {
    table.get_str(key).ok_or_else(|| interp.value_error(format!("{}(): {message}", args.function.name)))
}

fn text(interp: &Interp, value: &Value) -> Result<Vec<u8>> {
    Ok(interp.to_string(value)?.to_vec())
}

fn number(value: &Value) -> i32 {
    convert::to_int(value) as i32
}

fn control_from(
    interp: &Interp,
    args: &Args,
    session: &ldap::Connection,
    table: &Array,
) -> Result<Option<ldap::Control>> {
    let oid = required(interp, args, table, "oid", "Control must have an \"oid\" key")?;
    let oid = text(interp, &oid)?;
    let critical = table.get_str("iscritical").is_some_and(|v| convert::to_bool(&v));
    let value = match table.get_str("value") {
        None => None,
        Some(Value::Array(fields)) => match encoded(interp, args, session, &oid, &fields)? {
            Some(value) => Some(value),
            None => return Ok(None),
        },
        Some(value) => Some(text(interp, &value)?),
    };
    Ok(Some(ldap::Control { oid, critical, value }))
}

/// The value of a control given by its parts.
fn encoded(
    interp: &Interp,
    args: &Args,
    session: &ldap::Connection,
    oid: &[u8],
    fields: &Array,
) -> Result<Option<Vec<u8>>> {
    let failed = |what: &str, code: i32| -> Result<Option<Vec<u8>>> {
        let message = [what.as_bytes(), b": ", &ldap::error_string(code), format!(" ({code})").as_bytes()].concat();
        warn(interp, args, message)?;
        Ok(None)
    };
    match oid {
        PAGED_RESULTS => {
            let size = fields.get_str("size").map_or(1, |v| number(&v));
            let cookie = match fields.get_str("cookie") {
                Some(cookie) => text(interp, &cookie)?,
                None => Vec::new(),
            };
            match session.page_value(size, &cookie) {
                Ok(value) => Ok(Some(value)),
                Err(code) => failed("Failed to create paged result control value", code),
            }
        }
        ASSERT => {
            let filter = required(interp, args, fields, "filter", "Control must have a \"filter\" key")?;
            match session.assertion_value(&text(interp, &filter)?) {
                Ok(value) => Ok(Some(value)),
                Err(code) => failed("Failed to create assert control value", code),
            }
        }
        VALUES_RETURN_FILTER => {
            let filter = required(interp, args, fields, "filter", "Control must have a \"filter\" key")?;
            let filter = text(interp, &filter)?;
            match ldap::values_filter(&filter) {
                Ok(value) => Ok(Some(value)),
                Err(bad_filter) => {
                    if bad_filter {
                        let message = b"Failed to create control value: Bad ValuesReturnFilter: ";
                        warn(interp, args, [message.as_slice(), &filter].concat())?;
                    }
                    Ok(None)
                }
            }
        }
        PRE_READ | POST_READ => {
            let attributes = required(interp, args, fields, "attrs", "Control must have an \"attrs\" key")?;
            let attributes = match attributes {
                Value::Array(table) => table,
                _ => Default::default(),
            };
            let mut names = Vec::new();
            for at in 0..attributes.len() {
                let Some(name) = attributes.get(&Key::Int(at as i64)) else {
                    warn(interp, args, "Failed to encode attribute list")?;
                    return Ok(None);
                };
                names.push(text(interp, &name)?);
            }
            match ldap::attribute_list(&names) {
                Some(value) => Ok(Some(value)),
                None => {
                    warn(interp, args, "Failed to encode attribute list")?;
                    Ok(None)
                }
            }
        }
        SORT_REQUEST => {
            let mut keys = Vec::new();
            for at in 0..fields.len() {
                let Some(key) = fields.get(&Key::Int(at as i64)) else {
                    warn(interp, args, "Failed to encode sort keys list")?;
                    return Ok(None);
                };
                let key = match key {
                    Value::Array(table) => table,
                    _ => Default::default(),
                };
                let attribute = required(interp, args, &key, "attr", "Sort key list must have an \"attr\" key")?;
                let attribute = text(interp, &attribute)?;
                let rule = key.get_str("oid").map(|rule| text(interp, &rule)).transpose()?;
                let reverse = key.get_str("reverse").is_some_and(|v| convert::to_bool(&v));
                keys.push(ldap::SortKey { attribute, rule, reverse });
            }
            match session.sort_value(&keys) {
                Ok(value) => Ok(Some(value)),
                Err(code) => failed("Failed to create sort control value", code),
            }
        }
        VLV_REQUEST => {
            let need = |key: &str, article: &str| {
                let message = format!("Array value for VLV control must have {article} \"{key}\" key");
                required(interp, args, fields, key, &message)
            };
            let before = number(&need("before", "a")?);
            let after = number(&need("after", "an")?);
            let mut view = ldap::Vlv { before, after, value: None, offset: 0, count: 0, context: None };
            if let Some(value) = fields.get_str("attrvalue") {
                view.value = Some(text(interp, &value)?);
            } else if let Some(offset) = fields.get_str("offset") {
                view.offset = number(&offset);
                view.count = number(&need("count", "a")?);
            } else {
                return Err(interp.value_error(format!(
                    "{}(): Array value for VLV control must have either an \"attrvalue\" or an \"offset\" key",
                    args.function.name
                )));
            }
            view.context = fields.get_str("context").map(|v| text(interp, &v)).transpose()?;
            match session.vlv_value(&view) {
                Ok(value) => Ok(Some(value)),
                Err(code) => failed("Failed to create VLV control value", code),
            }
        }
        _ => Err(interp.type_error(format!(
            "{}(): Control OID {} cannot be of type array",
            args.function.name,
            String::from_utf8_lossy(oid)
        ))),
    }
}

pub(super) fn list(values: Vec<Vec<u8>>) -> Value {
    Value::array(Array::from_values(values.into_iter().map(Value::str)))
}

/// The controls by their OIDs. A request's also say whether they are critical.
pub(super) fn to_array(session: &ldap::Connection, controls: &[ldap::Control], request: bool) -> Value {
    let mut all = Array::new();
    for control in controls {
        let mut entry = Array::new();
        entry.set_str("oid", Value::str(control.oid.clone()));
        if request {
            entry.set_str("iscritical", Value::Bool(control.critical));
        }
        entry.set_str("value", decoded(session.decode(control)));
        all.set(Key::from_bytes(&control.oid), Value::array(entry));
    }
    Value::array(all)
}

fn record<const N: usize>(fields: [(&str, Value); N]) -> Value {
    let mut array = Array::new();
    for (name, value) in fields {
        array.set_str(name, value);
    }
    Value::array(array)
}

fn int(value: i32) -> Value {
    Value::Int(value.into())
}

fn decoded(value: ldap::Decoded) -> Value {
    match value {
        ldap::Decoded::PasswordPolicy(Some((expire, grace, error))) => {
            let mut array = Array::new();
            array.set_str("expire", int(expire));
            array.set_str("grace", int(grace));
            if let Some(error) = error {
                array.set_str("error", int(error));
            }
            Value::array(array)
        }
        ldap::Decoded::Paged(Some((size, cookie))) => record([("size", int(size)), ("cookie", Value::str(cookie))]),
        ldap::Decoded::Read(Some((dn, attributes))) => {
            let mut array = Array::new();
            array.set_str("dn", Value::str(dn));
            for (name, values) in attributes {
                array.set(Key::from_bytes(&name), list(values));
            }
            Value::array(array)
        }
        ldap::Decoded::Sorted(Some((code, attribute))) => {
            let mut array = Array::new();
            array.set_str("errcode", int(code));
            if let Some(attribute) = attribute {
                array.set_str("attribute", Value::str(attribute));
            }
            Value::array(array)
        }
        ldap::Decoded::Vlv(Some((target, count, code, context))) => {
            let mut array = Array::new();
            array.set_str("target", int(target));
            array.set_str("count", int(count));
            array.set_str("errcode", int(code));
            if let Some(context) = context {
                array.set_str("context", Value::str(context));
            }
            Value::array(array)
        }
        ldap::Decoded::Other(value) => value.map_or(Value::Null, Value::str),
        _ => Value::Null,
    }
}
