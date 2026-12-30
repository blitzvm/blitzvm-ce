//! The requests that change the directory, comparisons and extended
//! operations.
//!
//! Follows `ext/ldap/ldap.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::controls::{self, to_array};
use super::search::result_object;
use super::{Link, link, path, slice, string_or_false, warn, warn_code, warn_numbered};
use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_ldap as ldap;
use blitz_runtime::{Array, Key, Value};

pub(super) fn register(table: &mut Table) {
    table.add("ldap_add", |interp, args| modify(interp, args, ldap::MOD_ADD, true, false));
    table.add("ldap_add_ext", |interp, args| modify(interp, args, ldap::MOD_ADD, true, true));
    table.add("ldap_mod_replace", |interp, args| modify(interp, args, ldap::MOD_REPLACE, false, false));
    table.add("ldap_modify", |interp, args| modify(interp, args, ldap::MOD_REPLACE, false, false));
    table.add("ldap_mod_replace_ext", |interp, args| modify(interp, args, ldap::MOD_REPLACE, false, true));
    table.add("ldap_mod_add", |interp, args| modify(interp, args, ldap::MOD_ADD, false, false));
    table.add("ldap_mod_add_ext", |interp, args| modify(interp, args, ldap::MOD_ADD, false, true));
    table.add("ldap_mod_del", |interp, args| modify(interp, args, ldap::MOD_DELETE, false, false));
    table.add("ldap_mod_del_ext", |interp, args| modify(interp, args, ldap::MOD_DELETE, false, true));
    table.add("ldap_modify_batch", modify_batch);
    table.add("ldap_delete", |interp, args| delete(interp, args, false));
    table.add("ldap_delete_ext", |interp, args| delete(interp, args, true));
    table.add("ldap_rename", |interp, args| rename(interp, args, false));
    table.add("ldap_rename_ext", |interp, args| rename(interp, args, true));
    table.add("ldap_compare", compare);
    table.add("ldap_exop", |interp, args| exop(interp, args, false));
    table.add("ldap_exop_sync", |interp, args| exop(interp, args, true));
    table.add("ldap_exop_passwd", exop_passwd);
    table.add("ldap_exop_whoami", exop_whoami);
    table.add("ldap_exop_refresh", exop_refresh);
}

/// The answer to a request that was sent, as an `LDAP\Result`.
pub(super) fn answer(interp: &Interp, args: &Args, link: &Link, id: i32, failed: &str) -> Result<Value> {
    let Some(message) = link.run(interp, |session| session.result(id))? else {
        warn(interp, args, failed)?;
        return Ok(Value::Bool(false));
    };
    result_object(interp, Some(message))
}

/// A value of an attribute (`php_ldap_try_get_ldap_value_from_zval`).
fn attribute_value(interp: &Interp, value: &Value) -> Result<Vec<u8>> {
    match value {
        Value::String(_) | Value::Int(_) | Value::Object(_) => Ok(interp.to_string(value)?.to_vec()),
        Value::Bool(true) => Ok(b"TRUE".to_vec()),
        Value::Bool(false) => Ok(b"FALSE".to_vec()),
        other => Err(wrong_type(interp, other)),
    }
}

fn wrong_type(interp: &Interp, value: &Value) -> Unwind {
    let given = match value {
        Value::Object(object) => String::from_utf8_lossy(&object.class_name()).into_owned(),
        other => other.type_name().to_string(),
    };
    interp.type_error(format!("LDAP value must be of type string|int|bool, {given} given"))
}

fn numerically_indexed(array: &Array) -> bool {
    array.keys().all(|key| matches!(key, Key::Int(_)))
}

fn changes(interp: &Interp, args: &Args, entry: &Array, operation: i32) -> Result<Vec<ldap::Change>> {
    let refused = |text: &str| Err(interp.argument_value_error(args, 2, text));
    if entry.is_empty() {
        return refused("must not be empty");
    }
    let mut all = Vec::new();
    for (key, slot) in entry.iter() {
        let Key::Str(attribute) = key else {
            return refused("must be an associative array of attribute => values");
        };
        if attribute.is_empty() {
            return refused("key must not be empty");
        }
        if attribute.contains(&0) {
            return refused("key must not contain any null bytes");
        }
        let name = String::from_utf8_lossy(attribute);
        let values = match slot.get() {
            Value::Array(values) if values.is_empty() => {
                if operation == ldap::MOD_ADD {
                    return refused(&format!("attribute \"{name}\" must be a non-empty list of attribute values"));
                }
                None
            }
            Value::Array(values) => {
                if !numerically_indexed(&values) {
                    return refused(&format!(
                        "attribute \"{name}\" must be an array of attribute values with numeric keys"
                    ));
                }
                let listed = values.iter().map(|(key, slot)| match values.reference_id(&key) {
                    // Only the attribute's own value is followed through a
                    // reference (`ZVAL_DEREF`), not the elements of a list.
                    Some(_) => Err(wrong_type(interp, &slot.get())),
                    None => attribute_value(interp, &slot.get()),
                });
                Some(listed.collect::<Result<Vec<_>>>()?)
            }
            value => Some(vec![attribute_value(interp, &value)?]),
        };
        all.push(ldap::Change { operation, attribute: attribute.to_vec(), values });
    }
    Ok(all)
}

/// `php_ldap_do_modify`: adds the entry (`new`) or changes one.
fn modify(interp: &Interp, args: &mut Args, operation: i32, new: bool, send: bool) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let dn = path(interp, args, 1)?;
    let changes = changes(interp, args, &args.array(2), operation)?;
    let Ok(controls) = controls::argument(interp, args, 3, &link.conn.ldap)? else {
        return Ok(Value::Bool(false));
    };
    let (what, failed) =
        if new { ("Add", "Add operation failed") } else { ("Modify", "Modify operation failed") };
    let code = if send {
        match link.run(interp, |session| session.start_write(new, &dn, &changes, controls.as_deref()))? {
            Ok(id) => return answer(interp, args, &link, id, failed),
            Err(code) => code,
        }
    } else {
        link.run(interp, |session| session.write(new, &dn, &changes, controls.as_deref()))?
    };
    if code != ldap::SUCCESS {
        warn_code(interp, args, what, code)?;
    }
    Ok(Value::Bool(code == ldap::SUCCESS))
}

const BATCH_ADD: i64 = 0x01;
const BATCH_REMOVE: i64 = 0x02;
const BATCH_REMOVE_ALL: i64 = 0x12;
const BATCH_REPLACE: i64 = 0x03;

/// One entry of `ldap_modify_batch`, checked.
fn batch_change(interp: &Interp, args: &Args, modification: &Array) -> Result<(Vec<u8>, i32, Option<Array>)> {
    let refused = |text: &str| Err(interp.argument_value_error(args, 2, text));
    let mistyped = |text: String| {
        Err(interp.type_error(format!("{}(): Argument #3 ($modifications_info) {text}", args.function.name)))
    };
    let size = modification.len();
    if size != 2 && size != 3 {
        return refused("a modification entry must only contain the keys \"attrib\", \"modtype\", and \"values\"");
    }
    let Some(attribute) = modification.get_str("attrib") else {
        return refused("a modification entry must contain the \"attrib\" option");
    };
    let Value::String(attribute) = attribute else {
        return mistyped(format!(
            "the value for option \"attrib\" must be of type string, {} given",
            attribute.type_name()
        ));
    };
    if attribute.contains(&0) {
        return refused("the value for option \"attrib\" must not contain null bytes");
    }
    let Some(kind) = modification.get_str("modtype") else {
        return refused("a modification entry must contain the \"modtype\" option");
    };
    let Value::Int(kind) = kind else {
        return mistyped(format!("the value for option \"modtype\" must be of type int, {} given", kind.type_name()));
    };
    let operation = match kind {
        BATCH_ADD => ldap::MOD_ADD,
        BATCH_REMOVE | BATCH_REMOVE_ALL => ldap::MOD_DELETE,
        BATCH_REPLACE => ldap::MOD_REPLACE,
        _ => {
            return refused(
                "the value for option \"modtype\" must be LDAP_MODIFY_BATCH_ADD, LDAP_MODIFY_BATCH_REMOVE, \
                 LDAP_MODIFY_BATCH_REPLACE, or LDAP_MODIFY_BATCH_REMOVE_ALL",
            );
        }
    };
    if kind == BATCH_REMOVE_ALL && size == 3 {
        return refused(
            "a modification entry must not contain the \"values\" option when option \"modtype\" is \
             LDAP_MODIFY_BATCH_REMOVE_ALL",
        );
    }
    let values = match modification.get_str("values") {
        None => {
            if kind != BATCH_REMOVE_ALL {
                return refused(
                    "a modification entry must contain the \"values\" option when the \"modtype\" option is not \
                     LDAP_MODIFY_BATCH_REMOVE_ALL",
                );
            }
            None
        }
        Some(Value::Array(values)) => {
            if values.is_empty() {
                return refused("the value for option \"values\" must not be empty");
            }
            if !numerically_indexed(&values) {
                return refused("the value for option \"values\" must be an array with numeric keys");
            }
            Some(values.as_ref().clone())
        }
        Some(other) => {
            return mistyped(format!(
                "the value for option \"values\" must be of type array, {} given",
                other.type_name()
            ));
        }
    };
    Ok((attribute.to_vec(), operation, values))
}

fn modify_batch(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let dn = path(interp, args, 1)?;
    let modifications = args.array(2);
    if modifications.is_empty() {
        return Err(interp.argument_value_error(args, 2, "must not be empty"));
    }
    if !numerically_indexed(&modifications) {
        return Err(interp.argument_value_error(args, 2, "must be an array with numeric keys"));
    }
    let mut checked = Vec::new();
    for modification in modifications.values() {
        let Value::Array(modification) = modification else {
            return Err(interp.type_error(format!(
                "{}(): Argument #3 ($modifications_info) must only contain arrays",
                args.function.name
            )));
        };
        checked.push(batch_change(interp, args, &modification)?);
    }
    let Ok(controls) = controls::argument(interp, args, 3, &link.conn.ldap)? else {
        return Ok(Value::Bool(false));
    };
    let mut changes = Vec::new();
    for (attribute, operation, values) in checked {
        let values = match values {
            Some(values) => {
                let text = |value: Value| Ok(interp.to_string(&value)?.to_vec());
                Some(values.values().map(text).collect::<Result<Vec<_>>>()?)
            }
            None => None,
        };
        changes.push(ldap::Change { operation, attribute, values });
    }
    let code = link.run(interp, |session| session.write(false, &dn, &changes, controls.as_deref()))?;
    if code != ldap::SUCCESS {
        warn_code(interp, args, "Batch Modify", code)?;
    }
    Ok(Value::Bool(code == ldap::SUCCESS))
}

fn delete(interp: &Interp, args: &mut Args, send: bool) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let dn = path(interp, args, 1)?;
    let Ok(controls) = controls::argument(interp, args, 2, &link.conn.ldap)? else {
        return Ok(Value::Bool(false));
    };
    let code = if send {
        match link.run(interp, |session| session.start_delete(&dn, controls.as_deref()))? {
            Ok(id) => return answer(interp, args, &link, id, "Delete operation failed"),
            Err(code) => code,
        }
    } else {
        link.run(interp, |session| session.delete(&dn, controls.as_deref()))?
    };
    if code != ldap::SUCCESS {
        warn_code(interp, args, "Delete", code)?;
    }
    Ok(Value::Bool(code == ldap::SUCCESS))
}

fn rename(interp: &Interp, args: &mut Args, send: bool) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let dn = path(interp, args, 1)?;
    let rdn = path(interp, args, 2)?;
    let parent = path(interp, args, 3)?;
    let parent = (!parent.is_empty()).then_some(parent);
    let delete_old = args.bool(4);
    let Ok(controls) = controls::argument(interp, args, 5, &link.conn.ldap)? else {
        return Ok(Value::Bool(false));
    };
    if send {
        let sent = link.run(interp, |session| {
            session.start_rename(&dn, &rdn, slice(&parent), delete_old, controls.as_deref())
        })?;
        return match sent {
            Ok(id) => answer(interp, args, &link, id, "Rename operation failed"),
            Err(_) => Ok(Value::Bool(false)),
        };
    }
    let code = link.run(interp, |session| {
        session.rename(&dn, &rdn, slice(&parent), delete_old, controls.as_deref())
    })?;
    Ok(Value::Bool(code == ldap::SUCCESS))
}

fn compare(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let dn = path(interp, args, 1)?;
    let attribute = path(interp, args, 2)?;
    let value = args.str(3);
    let Ok(controls) = controls::argument(interp, args, 4, &link.conn.ldap)? else {
        return Ok(Value::Bool(false));
    };
    let code = link.run(interp, |session| session.compare(&dn, &attribute, &value, controls.as_deref()))?;
    Ok(match code {
        ldap::COMPARE_TRUE => Value::Bool(true),
        ldap::COMPARE_FALSE => Value::Bool(false),
        _ => {
            warn_code(interp, args, "Compare", code)?;
            Value::Int(-1)
        }
    })
}

/// Stores into a by-reference argument.
fn give(interp: &Interp, args: &mut Args, index: usize, value: Value) {
    let cell = args.cell(index);
    interp.write_reference(&cell, value);
}

fn exop(interp: &Interp, args: &mut Args, wait: bool) -> Result<Value> {
    if !wait && args.len() > 4 {
        interp.deprecated("Calling ldap_exop() with more than 4 arguments is deprecated, use ldap_exop_sync() instead")?;
    }
    let link = link(interp, args, 0)?;
    let oid = path(interp, args, 1)?;
    if oid.is_empty() {
        return Err(interp.argument_value_error(args, 1, "must not be empty"));
    }
    let data = args.non_null(2).map(|_| args.str(2));
    let data = slice(&data).filter(|d| !d.is_empty());
    let Ok(controls) = controls::argument(interp, args, 3, &link.conn.ldap)? else {
        return Ok(Value::Bool(false));
    };
    let failure = [b"Extended operation ".as_slice(), &oid, b" failed"].concat();
    let with_data = args.len() > 4;
    if wait || with_data {
        return match link.run(interp, |session| session.extended(&oid, data, controls.as_deref()))? {
            Ok((answered, answer)) => {
                if args.len() > 5 {
                    give(interp, args, 5, Value::str(answered.unwrap_or_default()));
                }
                if with_data {
                    give(interp, args, 4, Value::str(answer.unwrap_or_default()));
                }
                Ok(Value::Bool(true))
            }
            Err(code) => {
                warn_numbered(interp, args, &failure, code)?;
                Ok(Value::Bool(false))
            }
        };
    }
    match link.run(interp, |session| session.start_extended(&oid, data, controls.as_deref()))? {
        Ok(id) => match link.run(interp, |session| session.result(id))? {
            Some(message) => result_object(interp, Some(message)),
            None => {
                warn(interp, args, &failure)?;
                Ok(Value::Bool(false))
            }
        },
        Err(code) => {
            warn_numbered(interp, args, &failure, code)?;
            Ok(Value::Bool(false))
        }
    }
}

const OPT_ERROR_NUMBER: i32 = 0x31;
const PASSWD_FAILED: &[u8] = b"Passwd modify extended operation failed";

fn exop_passwd(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let user = (args.len() > 1).then(|| args.str(1));
    let old = Some(args.str(2)).filter(|p| !p.is_empty());
    let new = Some(args.str(3)).filter(|p| !p.is_empty());
    let policy = args.len() > 4;
    let refused = |code: i32| -> Result<Value> {
        warn_numbered(interp, args, PASSWD_FAILED, code)?;
        Ok(Value::Bool(false))
    };
    let sent = link.run(interp, |session| session.start_password(slice(&user), slice(&old), slice(&new), policy))?;
    let id = match sent {
        Ok(id) => id,
        Err(code) => return refused(code),
    };
    let Some(message) = link.run(interp, |session| session.result(id))? else {
        return refused(link.conn.ldap.get_int(OPT_ERROR_NUMBER).unwrap_or_default());
    };
    let generated = match link.conn.ldap.parse_password(&message) {
        Ok(password) => password,
        Err(code) => return refused(code),
    };
    let outcome = match link.conn.ldap.parse_result(&message) {
        Ok(outcome) => outcome,
        Err(code) => return refused(code),
    };
    let result = if new.is_none() {
        Some(Value::str(generated))
    } else if outcome.code == ldap::SUCCESS {
        Some(Value::Bool(true))
    } else {
        None
    };
    let controls = policy.then(|| to_array(&link.conn.ldap, &outcome.controls, false));
    let result = match result {
        Some(value) => value,
        None => {
            let said = outcome.message.unwrap_or_else(|| ldap::error_string(outcome.code));
            let number = format!(" ({})", outcome.code);
            warn(interp, args, [PASSWD_FAILED, b": ", &said, number.as_bytes()].concat())?;
            Value::Bool(false)
        }
    };
    if let Some(controls) = controls {
        give(interp, args, 4, controls);
    }
    Ok(result)
}

fn exop_whoami(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    match link.run(interp, ldap::Connection::who_am_i)? {
        Ok(name) => Ok(string_or_false(Some(name))),
        Err(code) => {
            warn_numbered(interp, args, b"Whoami extended operation failed", code)?;
            Ok(Value::Bool(false))
        }
    }
}

fn exop_refresh(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let dn = args.str(1);
    let ttl = args.int(2) as i32;
    match link.run(interp, |session| session.refresh(&dn, ttl))? {
        Ok(granted) => Ok(Value::Int(granted.into())),
        Err(code) => {
            warn_numbered(interp, args, b"Refresh extended operation failed", code)?;
            Ok(Value::Bool(false))
        }
    }
}
