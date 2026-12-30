//! `ldap_read`, `ldap_list` and `ldap_search` (`php_ldap_do_search`).
//!
//! Follows `ext/ldap/ldap.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{Link, LinkState, controls, link_of, warn};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_ldap as ldap;
use blitz_runtime::{Array, Key, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// What an `LDAP\Result` holds: nothing once freed.
pub(super) type ResultState = RefCell<Option<Rc<ldap::Message>>>;

pub(super) fn register(table: &mut Table) {
    table.add("ldap_read", |interp, args| search(interp, args, ldap::SCOPE_BASE));
    table.add("ldap_list", |interp, args| search(interp, args, ldap::SCOPE_ONELEVEL));
    table.add("ldap_search", |interp, args| search(interp, args, ldap::SCOPE_SUBTREE));
}

pub(super) fn result_object(interp: &Interp, message: Option<Rc<ldap::Message>>) -> Result<Value> {
    let object = interp.new_internal_object(b"LDAP\\Result")?;
    object.set_internal(Rc::new(ResultState::new(message)));
    Ok(Value::Object(object))
}

fn parameter(args: &Args, index: usize) -> String {
    let name = args.function.params.get(index).map_or("", |p| p.name.as_str());
    format!("{}(): Argument #{} (${name})", args.function.name, index + 1)
}

fn type_error(interp: &Interp, args: &Args, index: usize, text: &str) -> crate::control::Unwind {
    interp.type_error(format!("{} {text}", parameter(args, index)))
}

/// The names of the attributes asked for, when any are.
fn attributes(interp: &Interp, args: &Args) -> Result<Option<Vec<Vec<u8>>>> {
    let Some(Value::Array(table)) = args.non_null(3) else {
        return Ok(None);
    };
    if table.is_empty() {
        return Ok(None);
    }
    if table.keys().any(|key| matches!(key, Key::Str(_))) {
        return Err(interp.argument_value_error(args, 3, "must be an array with numeric keys"));
    }
    let mut names = Vec::new();
    for value in table.values() {
        let Value::String(name) = value else {
            let text = format!("must be a list of strings, {} given", value.type_name());
            return Err(type_error(interp, args, 3, &text));
        };
        if name.contains(&0) {
            return Err(interp.argument_value_error(args, 3, "must not contain strings with any null bytes"));
        }
        names.push(name.to_vec());
    }
    Ok(Some(names))
}

/// The limits of one search, -1 where the session's own stands.
#[derive(Clone, Copy)]
struct Limits {
    size: i32,
    time: i32,
    deref: i32,
}

const OPT_DEREF: i32 = 2;
const OPT_SIZELIMIT: i32 = 3;
const OPT_TIMELIMIT: i32 = 4;

/// Sets the limits on the session and says what they were.
fn apply(session: &ldap::Connection, limits: Limits) -> Limits {
    let set = |option, value: i32| {
        if value <= -1 {
            return -1;
        }
        let old = session.get_int(option).unwrap_or(-1);
        session.set_int(option, value);
        old
    };
    Limits {
        size: set(OPT_SIZELIMIT, limits.size),
        time: set(OPT_TIMELIMIT, limits.time),
        deref: set(OPT_DEREF, limits.deref),
    }
}

struct Request {
    scope: i32,
    attributes: Option<Vec<Vec<u8>>>,
    attributes_only: bool,
    limits: Limits,
}

impl Request {
    fn with<'a>(&'a self, base: &'a [u8], filter: &'a [u8]) -> ldap::Search<'a> {
        ldap::Search {
            base,
            scope: self.scope,
            filter,
            attributes: self.attributes.as_deref(),
            attributes_only: self.attributes_only,
            sizelimit: self.limits.size,
        }
    }
}

fn search(interp: &Interp, args: &mut Args, scope: i32) -> Result<Value> {
    let given = |index: usize| if args.len() > index { args.int(index) as i32 } else { -1 };
    let limits = Limits { size: given(5), time: given(6), deref: given(7) };
    let attributes_only = args.len() > 4 && args.int(4) != 0;
    let request = Request { scope, attributes: attributes(interp, args)?, attributes_only, limits };
    match args.get(0) {
        Value::Array(links) => parallel(interp, args, &links, &request),
        value => match link_of(interp, &value)? {
            Some(link) => single(interp, args, &link, &request),
            None => {
                let text = format!("must be of type LDAP\\Connection|array, {} given", value.type_name());
                Err(type_error(interp, args, 0, &text))
            }
        },
    }
}

fn single(interp: &Interp, args: &Args, link: &Link, request: &Request) -> Result<Value> {
    let string = |index: usize| match args.get(index) {
        Value::String(text) => Ok(text),
        _ => Err(type_error(
            interp,
            args,
            index,
            "must be of type string when argument #1 ($ldap) is an LDAP\\Connection instance",
        )),
    };
    let base = string(1)?;
    let filter = string(2)?;
    let Ok(controls) = controls::argument(interp, args, 8, &link.conn.ldap)? else {
        return Ok(Value::Bool(false));
    };
    let old = apply(&link.conn.ldap, request.limits);
    let found = link.run(interp, |session| session.search(&request.with(&base, &filter), controls.as_deref()));
    apply(&link.conn.ldap, old);
    let (code, message) = found?;
    match code {
        ldap::SUCCESS | ldap::REFERRAL => {}
        ldap::SIZELIMIT_EXCEEDED => warn(interp, args, "Partial search results returned: Sizelimit exceeded")?,
        ldap::ADMINLIMIT_EXCEEDED => warn(interp, args, "Partial search results returned: Adminlimit exceeded")?,
        _ => {
            super::warn_code(interp, args, "Search", code)?;
            return Ok(Value::Bool(false));
        }
    }
    result_object(interp, message)
}

/// One base or filter for all the links, or a list with one for each.
fn each(interp: &Interp, args: &Args, index: usize, links: usize) -> Result<Vec<Rc<Vec<u8>>>> {
    match args.get(index) {
        Value::Array(table) => {
            if !table.is_list() {
                return Err(interp.argument_value_error(args, index, "must be a list"));
            }
            if table.len() != links {
                return Err(interp.argument_value_error(args, index, "must be the same size as argument #1"));
            }
            let mut all = Vec::new();
            for value in table.values() {
                let Value::String(text) = value else {
                    let text = format!("must be a list of strings, {} given", value.type_name());
                    return Err(type_error(interp, args, index, &text));
                };
                if text.contains(&0) {
                    return Err(interp.argument_value_error(args, index, "must not contain null bytes"));
                }
                all.push(text);
            }
            Ok(all)
        }
        _ => {
            let text = args.str(index);
            if text.contains(&0) {
                return Err(interp.argument_value_error(args, index, "must not contain null bytes"));
            }
            Ok(vec![text; links])
        }
    }
}

/// The same search on several links at once.
fn parallel(interp: &Interp, args: &Args, links: &Array, request: &Request) -> Result<Value> {
    if links.is_empty() {
        return Err(interp.argument_value_error(args, 0, "must not be empty"));
    }
    if !links.is_list() {
        return Err(interp.argument_value_error(args, 0, "must be a list"));
    }
    let bases = each(interp, args, 1, links.len())?;
    let filters = each(interp, args, 2, links.len())?;
    let mut sent = Vec::new();
    for ((value, base), filter) in links.values().zip(&bases).zip(&filters) {
        let is_link = matches!(&value, Value::Object(object) if object.internal::<LinkState>().is_some());
        if !is_link {
            return Err(interp.argument_value_error(args, 0, "must be a list of LDAP\\Connection"));
        }
        let Some(link) = link_of(interp, &value)? else {
            continue;
        };
        let Ok(controls) = controls::argument(interp, args, 8, &link.conn.ldap)? else {
            sent.push((link, None));
            continue;
        };
        apply(&link.conn.ldap, request.limits);
        let id = link.run(interp, |session| session.start_search(&request.with(base, filter), controls.as_deref()))?;
        sent.push((link, id.ok()));
    }
    let mut results = Array::new();
    for (link, id) in sent {
        let message = match id {
            Some(_) => link.run(interp, |session| session.result(-1))?,
            None => None,
        };
        results.push(match message {
            Some(message) => result_object(interp, Some(message))?,
            None => Value::Bool(false),
        });
    }
    Ok(Value::array(results))
}
