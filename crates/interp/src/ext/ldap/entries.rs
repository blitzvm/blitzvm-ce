//! Reading what a search found: results, entries, references, attributes and
//! names.
//!
//! Follows `ext/ldap/ldap.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::controls::{list, to_array};
use super::search::ResultState;
use super::{link, path, string_or_false, warn, warn_code};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_ldap as ldap;
use blitz_runtime::{Array, Key, Value};
use std::cell::RefCell;
use std::rc::Rc;

const OPT_ERROR_NUMBER: i32 = 0x31;

/// What an `LDAP\ResultEntry` holds.
struct EntryState {
    entry: ldap::Entry,
    /// Where `ldap_next_attribute` goes on.
    cursor: RefCell<Option<ldap::Cursor>>,
}

pub(super) fn register(table: &mut Table) {
    table.add("ldap_free_result", free_result);
    table.add("ldap_count_entries", |interp, args| {
        let link = link(interp, args, 0)?;
        let message = message(interp, args, 1)?;
        Ok(Value::Int(link.conn.ldap.count_entries(&message).into()))
    });
    table.add("ldap_count_references", |interp, args| {
        let link = link(interp, args, 0)?;
        let message = message(interp, args, 1)?;
        Ok(Value::Int(link.conn.ldap.count_references(&message).into()))
    });
    table.add("ldap_first_entry", |interp, args| {
        let link = link(interp, args, 0)?;
        let message = message(interp, args, 1)?;
        entry_object(interp, link.conn.ldap.first_entry(&message))
    });
    table.add("ldap_first_reference", |interp, args| {
        let link = link(interp, args, 0)?;
        let message = message(interp, args, 1)?;
        entry_object(interp, link.conn.ldap.first_reference(&message))
    });
    table.add("ldap_next_entry", |interp, args| {
        let link = link(interp, args, 0)?;
        let state = entry(interp, args, 1)?;
        entry_object(interp, link.conn.ldap.next_entry(&state.entry))
    });
    table.add("ldap_next_reference", |interp, args| {
        let link = link(interp, args, 0)?;
        let state = entry(interp, args, 1)?;
        entry_object(interp, link.conn.ldap.next_reference(&state.entry))
    });
    table.add("ldap_get_entries", get_entries);
    table.add("ldap_first_attribute", first_attribute);
    table.add("ldap_next_attribute", next_attribute);
    table.add("ldap_get_attributes", |interp, args| {
        let link = link(interp, args, 0)?;
        let state = entry(interp, args, 1)?;
        Ok(Value::array(entry_array(interp, &link.conn.ldap, &state.entry, false)?))
    });
    table.add("ldap_get_values_len", get_values);
    table.add("ldap_get_values", get_values);
    table.add("ldap_get_dn", |interp, args| {
        let link = link(interp, args, 0)?;
        let state = entry(interp, args, 1)?;
        Ok(string_or_false(link.conn.ldap.dn(&state.entry)))
    });
    table.add("ldap_explode_dn", explode_dn);
    table.add("ldap_dn2ufn", |interp, args| {
        let dn = path(interp, args, 0)?;
        Ok(string_or_false(ldap::user_friendly_name(&dn)))
    });
    table.add("ldap_parse_result", parse_result);
    table.add("ldap_parse_exop", parse_exop);
    table.add("ldap_parse_reference", parse_reference);
}

fn result_state(interp: &Interp, args: &Args, index: usize) -> Result<Rc<ResultState>> {
    args.object(index)
        .and_then(|object| object.internal::<ResultState>())
        .ok_or_else(|| interp.error("LDAP result has already been closed"))
}

/// The message of an argument that must be a result not yet freed.
fn message(interp: &Interp, args: &Args, index: usize) -> Result<Rc<ldap::Message>> {
    let message = result_state(interp, args, index)?.borrow().clone();
    message.ok_or_else(|| interp.error("LDAP result has already been closed"))
}

fn entry(interp: &Interp, args: &Args, index: usize) -> Result<Rc<EntryState>> {
    args.object(index)
        .and_then(|object| object.internal::<EntryState>())
        .ok_or_else(|| interp.error("LDAP result has already been closed"))
}

fn entry_object(interp: &Interp, entry: Option<ldap::Entry>) -> Result<Value> {
    let Some(entry) = entry else {
        return Ok(Value::Bool(false));
    };
    let object = interp.new_internal_object(b"LDAP\\ResultEntry")?;
    object.set_internal(Rc::new(EntryState { entry, cursor: RefCell::default() }));
    Ok(Value::Object(object))
}

fn free_result(interp: &Interp, args: &mut Args) -> Result<Value> {
    message(interp, args, 0)?;
    let old = result_state(interp, args, 0)?.borrow_mut().take();
    drop(old);
    Ok(Value::Bool(true))
}

fn counted(values: Vec<Vec<u8>>, count_first: bool) -> Array {
    let count = Value::Int(values.len() as i64);
    let mut array = Array::new();
    if count_first {
        array.set_str("count", count.clone());
    }
    for (index, value) in values.into_iter().enumerate() {
        array.set(Key::Int(index as i64), Value::str(value));
    }
    if !count_first {
        array.set_str("count", count);
    }
    array
}

/// The attributes of an entry by name and by number, with their count.
/// `ldap_get_entries` puts the names in lower case. A server may send far more
/// than the script may hold, so what was made is held against `memory_limit`
/// after each attribute.
fn entry_array(interp: &Interp, session: &ldap::Connection, entry: &ldap::Entry, lower: bool) -> Result<Array> {
    let mut array = Array::new();
    let mut count = 0;
    let (mut attribute, mut cursor) = session.first_attribute(entry);
    while let Some(mut name) = attribute {
        let values = session.values(entry, &name).unwrap_or_default();
        let size = values.iter().map(Vec::len).sum();
        if lower {
            name.make_ascii_lowercase();
        }
        array.set(Key::Str(Rc::new(name.clone())), Value::array(counted(values, true)));
        array.set(Key::Int(count), Value::str(name));
        count += 1;
        interp.check_result_size(size)?;
        attribute = session.next_attribute(entry, &mut cursor);
    }
    array.set_str("count", Value::Int(count));
    Ok(array)
}

fn get_entries(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let message = message(interp, args, 1)?;
    let session = &link.conn.ldap;
    let count = session.count_entries(&message);
    let mut all = Array::new();
    all.set_str("count", Value::Int(count.into()));
    if count == 0 {
        return Ok(Value::array(all));
    }
    let mut next = session.first_entry(&message);
    if next.is_none() {
        return Ok(Value::Bool(false));
    }
    let mut index = 0;
    while let Some(entry) = next {
        let mut array = entry_array(interp, session, &entry, true)?;
        let dn = session.dn(&entry);
        // An entry without attributes still takes room.
        let size = dn.as_ref().map_or(0, Vec::len);
        array.set_str("dn", dn.map_or(Value::Null, Value::str));
        all.set(Key::Int(index), Value::array(array));
        index += 1;
        interp.check_result_size(size)?;
        next = session.next_entry(&entry);
    }
    all.set_str("count", Value::Int(index));
    Ok(Value::array(all))
}

fn first_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let state = entry(interp, args, 1)?;
    let (name, cursor) = link.conn.ldap.first_attribute(&state.entry);
    *state.cursor.borrow_mut() = Some(cursor).filter(|cursor| !cursor.is_empty());
    Ok(string_or_false(name))
}

fn next_attribute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let state = entry(interp, args, 1)?;
    let name = state.cursor.borrow_mut().as_mut().map(|cursor| link.conn.ldap.next_attribute(&state.entry, cursor));
    let Some(name) = name else {
        warn(interp, args, "Called before calling ldap_first_attribute() or no attributes found in result entry")?;
        return Ok(Value::Bool(false));
    };
    if name.is_none() {
        *state.cursor.borrow_mut() = None;
    }
    Ok(string_or_false(name))
}

fn get_values(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let state = entry(interp, args, 1)?;
    let attribute = path(interp, args, 2)?;
    let Some(values) = link.conn.ldap.values(&state.entry, &attribute) else {
        let code = link.conn.ldap.get_int(OPT_ERROR_NUMBER).unwrap_or_default();
        let message = [b"Cannot get the value(s) of attribute ".as_slice(), &ldap::error_string(code)].concat();
        warn(interp, args, message)?;
        return Ok(Value::Bool(false));
    };
    Ok(Value::array(counted(values, false)))
}

fn explode_dn(interp: &Interp, args: &mut Args) -> Result<Value> {
    let dn = path(interp, args, 0)?;
    let Some(parts) = ldap::explode_dn(&dn, args.int(1) as i32) else {
        return Ok(Value::Bool(false));
    };
    Ok(Value::array(counted(parts, true)))
}

/// Stores into a by-reference argument that was passed.
fn give(interp: &Interp, args: &mut Args, index: usize, value: Value) {
    if args.len() > index {
        let cell = args.cell(index);
        interp.write_reference(&cell, value);
    }
}

fn text_or_empty(value: Option<Vec<u8>>) -> Value {
    Value::str(value.unwrap_or_default())
}

fn parse_result(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let message = message(interp, args, 1)?;
    let outcome = match link.conn.ldap.parse_result(&message) {
        Ok(outcome) => outcome,
        Err(code) => {
            warn_code(interp, args, "Unable to parse result", code)?;
            return Ok(Value::Bool(false));
        }
    };
    give(interp, args, 2, Value::Int(outcome.code.into()));
    if args.len() > 6 {
        let controls = to_array(&link.conn.ldap, &outcome.controls, false);
        give(interp, args, 6, controls);
    }
    give(interp, args, 5, list(outcome.referrals));
    give(interp, args, 4, text_or_empty(outcome.message));
    give(interp, args, 3, text_or_empty(outcome.matched));
    Ok(Value::Bool(true))
}

fn parse_exop(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let message = message(interp, args, 1)?;
    match link.conn.ldap.parse_extended_result(&message) {
        Ok((oid, data)) => {
            give(interp, args, 3, text_or_empty(oid));
            give(interp, args, 2, text_or_empty(data));
            Ok(Value::Bool(true))
        }
        Err(code) => {
            warn_code(interp, args, "Unable to parse extended operation result", code)?;
            Ok(Value::Bool(false))
        }
    }
}

fn parse_reference(interp: &Interp, args: &mut Args) -> Result<Value> {
    let link = link(interp, args, 0)?;
    let state = entry(interp, args, 1)?;
    let Some(referrals) = link.conn.ldap.parse_reference(&state.entry) else {
        return Ok(Value::Bool(false));
    };
    give(interp, args, 2, list(referrals));
    Ok(Value::Bool(true))
}
