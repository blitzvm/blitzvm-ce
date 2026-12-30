//! Large objects.
//
// A port of parts of `ext/pgsql/pgsql.c` of php-src 8.6, Copyright (c) The PHP
// Group and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: Zeev Suraski, Jouni Ahto, Yasuo Ohgaki, Chris Kings-Lynne.

use super::{default_link, link_from, Conn};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::file::basedir::checked;
use crate::interp::Interp;
use blitz_runtime::Value;
use std::rc::{Rc, Weak};

const READ_BUFFER: usize = 8192;
const INV_WRITE: i32 = 0x20000;
const INV_READ: i32 = 0x40000;
const SEEK_CUR: i64 = 1;

/// What a `PgSql\Lob` holds.
struct Lob {
    conn: Weak<Conn>,
    descriptor: i32,
}

pub fn register(table: &mut Table) {
    table.add("pg_lo_create", create);
    table.add("pg_locreate", create);
    table.add("pg_lo_unlink", unlink);
    table.add("pg_lounlink", unlink);
    table.add("pg_lo_open", open);
    table.add("pg_loopen", open);
    table.add("pg_lo_close", close);
    table.add("pg_loclose", close);
    table.add("pg_lo_read", read);
    table.add("pg_loread", read);
    table.add("pg_lo_write", write);
    table.add("pg_lowrite", write);
    table.add("pg_lo_read_all", read_all);
    table.add("pg_loreadall", read_all);
    table.add("pg_lo_import", import);
    table.add("pg_loimport", import);
    table.add("pg_lo_export", export);
    table.add("pg_loexport", export);
    table.add("pg_lo_seek", |interp, args| {
        let whence = args.int_or(2, SEEK_CUR);
        if !(0..=2).contains(&whence) {
            let why = "must be one of PGSQL_SEEK_SET, PGSQL_SEEK_CUR, or PGSQL_SEEK_END";
            return Err(interp.argument_value_error(args, 2, why));
        }
        let (conn, lob) = lob(interp, args)?;
        Ok(Value::Bool(conn.pq.large_seek(lob.descriptor, args.int(1), whence as i32) > -1))
    });
    table.add("pg_lo_tell", |interp, args| {
        let (conn, lob) = lob(interp, args)?;
        Ok(Value::Int(conn.pq.large_tell(lob.descriptor)))
    });
    table.add("pg_lo_truncate", |interp, args| {
        let (conn, lob) = lob(interp, args)?;
        Ok(Value::Bool(conn.pq.large_truncate(lob.descriptor, args.int(1)) == 0))
    });
}

fn lob(interp: &Interp, args: &Args) -> Result<(Rc<Conn>, Rc<Lob>)> {
    let lob = args.object(0).and_then(|o| o.internal::<Lob>()).expect("a large object has its descriptor");
    match lob.conn.upgrade() {
        Some(conn) => Ok((conn, lob)),
        None => Err(interp.error("PostgreSQL large object has already been closed")),
    }
}

/// The link given as first argument, or the default one; with the position of
/// the arguments after it.
fn connection(interp: &Interp, args: &Args) -> Result<(Rc<Conn>, usize)> {
    match args.get(0) {
        value @ Value::Object(_) => Ok((link_from(interp, &args.function.name, 1, &value)?, 1)),
        _ => Ok((default_link(interp, &args.function.name)?, 0)),
    }
}

/// An OID written as an integer or a string of digits.
fn oid(interp: &Interp, value: &Value) -> Result<u32> {
    let invalid = || interp.value_error("Invalid OID value passed");
    match value {
        Value::Int(number) if *number >= 0 => Ok(*number as u32),
        Value::String(text) => {
            std::str::from_utf8(text).ok().and_then(|t| t.parse::<u64>().ok()).map(|n| n as u32).ok_or_else(invalid)
        }
        Value::Int(_) => Err(invalid()),
        value => Err(interp.type_error(format!("OID value must be of type string|int, {} given", value.type_name()))),
    }
}

fn oid_value(oid: u32) -> Value {
    Value::Int(oid.into())
}

/// The warning and `false` of an object that could not be made.
fn refused(interp: &Interp, args: &Args, what: &str) -> Result<Value> {
    interp.warning(format!("{}(): {what}", args.function.name))?;
    Ok(Value::Bool(false))
}

fn create(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (conn, wanted) = match args.len() {
        0 => (default_link(interp, &args.function.name)?, None),
        1 if !matches!(args.get(0), Value::Object(_)) => {
            (default_link(interp, &args.function.name)?, Some(args.get(0)))
        }
        _ => match args.get(0) {
            value @ Value::Object(_) => (link_from(interp, &args.function.name, 1, &value)?, args.non_null(1)),
            _ => {
                return Err(interp.type_error(format!(
                    "{}(): Argument #1 ($connection) must be of type PgSql\\Connection when the connection is provided",
                    args.function.name
                )));
            }
        },
    };
    let wanted = wanted.map(|value| oid(interp, &value)).transpose()?;
    match conn.pq.large_create(wanted) {
        0 => refused(interp, args, "Unable to create PostgreSQL large object"),
        made => Ok(oid_value(made)),
    }
}

/// The link and the OID, with `more` arguments after them.
fn target(interp: &Interp, args: &Args, more: usize) -> Result<(Rc<Conn>, u32)> {
    let given = usize::from(matches!(args.get(0), Value::Object(_)));
    if args.len() != given + 1 + more {
        let message = format!("{}(): Requires 1 or 2 arguments, {} given", args.function.name, args.len());
        return Err(interp.argument_count_error(message));
    }
    let oid = oid(interp, &args.get(given))?;
    let (conn, _) = connection(interp, args)?;
    Ok((conn, oid))
}

fn unlink(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (conn, oid) = target(interp, args, 0)?;
    if conn.pq.large_unlink(oid) == -1 {
        return refused(interp, args, &format!("Unable to delete PostgreSQL large object {oid}"));
    }
    Ok(Value::Bool(true))
}

fn open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (conn, mut oid) = target(interp, args, 1)?;
    let (mode, create) = match args.str(args.len() - 1).as_slice() {
        b"r" => (INV_READ, false),
        b"w" => (INV_WRITE, true),
        b"r+" => (INV_READ | INV_WRITE, false),
        b"w+" => (INV_READ | INV_WRITE, true),
        _ => return Err(interp.value_error("Mode must be one of 'r', 'r+', 'w', or 'w+'")),
    };
    const UNOPENED: &str = "Unable to open PostgreSQL large object";
    let mut descriptor = conn.pq.large_open(oid, mode);
    if descriptor == -1 && create {
        oid = conn.pq.large_create(None);
        if oid == 0 {
            return refused(interp, args, "Unable to create PostgreSQL large object");
        }
        descriptor = conn.pq.large_open(oid, mode);
        if descriptor == -1 {
            conn.pq.large_unlink(oid);
        }
    }
    if descriptor == -1 {
        return refused(interp, args, UNOPENED);
    }
    let object = interp.new_internal_object(b"PgSql\\Lob")?;
    object.set_internal(Rc::new(Lob { conn: Rc::downgrade(&conn), descriptor }));
    Ok(Value::Object(object))
}

fn close(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (conn, lob) = lob(interp, args)?;
    if conn.pq.large_close(lob.descriptor) < 0 {
        let what = format!("Unable to close PostgreSQL large object descriptor {}", lob.descriptor);
        return refused(interp, args, &what);
    }
    Ok(Value::Bool(true))
}

fn read(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = args.int_or(1, READ_BUFFER as i64);
    if length < 0 {
        return Err(interp.argument_value_error(args, 1, "must be greater or equal than 0"));
    }
    let (conn, lob) = lob(interp, args)?;
    Ok(conn.pq.large_read(lob.descriptor, length as usize).map_or(Value::Bool(false), Value::str))
}

fn write(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(1);
    let mut length = data.len();
    if args.non_null(2).is_some() {
        let given = args.int(2);
        if given < 0 {
            return Err(interp.argument_value_error(args, 2, "must be greater than or equal to 0"));
        }
        if given as usize > data.len() {
            let why = "must be less than or equal to the length of argument #2 ($buf)";
            return Err(interp.argument_value_error(args, 2, why));
        }
        length = given as usize;
    }
    let (conn, lob) = lob(interp, args)?;
    let written = conn.pq.large_write(lob.descriptor, &data[..length]);
    Ok(if written < 0 { Value::Bool(false) } else { Value::Int(written.into()) })
}

fn read_all(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (conn, lob) = lob(interp, args)?;
    let mut total = 0;
    while let Some(part) = conn.pq.large_read(lob.descriptor, READ_BUFFER).filter(|p| !p.is_empty()) {
        total += part.len() as i64;
        interp.echo(&part)?;
    }
    Ok(Value::Int(total))
}

fn import(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (conn, first) = connection(interp, args)?;
    let path = interp.to_string(&args.get(first))?;
    let Some(full) = checked(interp, &args.function.name, &path)? else {
        return Ok(Value::Bool(false));
    };
    let wanted = args.non_null(first + 1).map(|value| oid(interp, &value)).transpose()?;
    Ok(match conn.pq.large_import(&full, wanted) {
        0 => Value::Bool(false),
        made => oid_value(made),
    })
}

fn export(interp: &Interp, args: &mut Args) -> Result<Value> {
    let given = usize::from(matches!(args.get(0), Value::Object(_)));
    if args.len() != given + 2 {
        let message = format!("{}(): Requires 2 or 3 arguments, {} given", args.function.name, args.len());
        return Err(interp.argument_count_error(message));
    }
    let oid = match args.get(given) {
        Value::Int(number) if number <= 0 => {
            return Err(interp.argument_value_error(args, given, "Invalid OID value passed"));
        }
        Value::Int(number) => number as u32,
        value => {
            let text = interp.to_string(&value)?;
            match std::str::from_utf8(&text).ok().and_then(|t| t.parse::<u64>().ok()) {
                Some(number) => number as u32,
                None => return Err(interp.argument_value_error(args, given, "Invalid OID value passed")),
            }
        }
    };
    let (conn, _) = connection(interp, args)?;
    let path = interp.to_string(&args.get(given + 1))?;
    let Some(full) = checked(interp, &args.function.name, &path)? else {
        return Ok(Value::Bool(false));
    };
    Ok(Value::Bool(conn.pq.large_export(oid, &full) != -1))
}
