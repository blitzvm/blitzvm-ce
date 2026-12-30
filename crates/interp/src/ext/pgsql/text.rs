//! Escaping, `COPY`, traces and how errors are worded.
//
// A port of parts of `ext/pgsql/pgsql.c` of php-src 8.6, Copyright (c) The PHP
// Group and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: Zeev Suraski, Jouni Ahto, Yasuo Ohgaki, Chris Kings-Lynne.

use super::{default_link, leading_link, link, link_or_default, Conn, State};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::file::basedir::checked;
use crate::interp::Interp;
use blitz_pq as pq;
use blitz_runtime::{Array, Value};
use std::rc::Rc;

const TRACE_FLAGS: i64 = 3;

pub fn register(table: &mut Table) {
    table.add("pg_escape_string", escape_string);
    table.add("pg_escape_bytea", escape_bytea);
    table.add("pg_escape_literal", |interp, args| escape_quoted(interp, args, pq::Connection::escape_literal));
    table.add("pg_escape_identifier", |interp, args| escape_quoted(interp, args, pq::Connection::escape_identifier));
    table.add("pg_unescape_bytea", |_, args| Ok(Value::str(pq::unescape_bytea(&args.str(0)).unwrap_or_default())));
    table.add("pg_client_encoding", client_encoding);
    table.add("pg_clientencoding", client_encoding);
    table.add("pg_set_error_verbosity", |interp, args| {
        let (conn, first) = leading_link(interp, args, 1)?;
        let verbosity = args.int(first);
        // Every level but terse has a bit of the four.
        if verbosity & 3 == 0 {
            return Ok(Value::Bool(false));
        }
        Ok(Value::Int(conn.pq.set_error_verbosity(verbosity as i32).into()))
    });
    table.add("pg_set_error_context_visibility", |interp, args| {
        let conn = link(interp, args, 0)?;
        let visibility = args.int(1);
        if visibility != 0 && visibility & 3 == 0 {
            let why = "must be one of PGSQL_SHOW_CONTEXT_NEVER, PGSQL_SHOW_CONTEXT_ERRORS or PGSQL_SHOW_CONTEXT_ALWAYS";
            return Err(interp.argument_value_error(args, 1, why));
        }
        Ok(Value::Int(conn.pq.set_error_context_visibility(visibility as i32).into()))
    });
    table.add("pg_trace", trace);
    table.add("pg_untrace", |interp, args| {
        link_or_default(interp, args)?.pq.untrace();
        Ok(Value::Bool(true))
    });
    table.add("pg_put_line", |interp, args| {
        let (conn, first) = leading_link(interp, args, 1)?;
        let line = interp.to_string(&args.get(first))?;
        if conn.pq.put_line(&line) == -1 {
            conn.warn(interp, &args.function.name, "Query failed")?;
            return Ok(Value::Bool(false));
        }
        Ok(Value::Bool(true))
    });
    table.add("pg_copy_to", copy_to);
    table.add("pg_copy_from", copy_from);
}

/// The link and the text of an escaping function. Without a link the last
/// connected one is used, if there is one.
fn escaped_with(interp: &Interp, args: &Args) -> Result<(Option<Rc<Conn>>, Vec<u8>)> {
    if args.len() == 1 {
        let conn = interp.state::<State>().default.borrow().as_ref().and_then(super::connection_of);
        let function = &args.function.name;
        interp.deprecated(format!("{function}(): Automatic fetching of PostgreSQL connection is deprecated"))?;
        return Ok((conn, interp.to_string(&args.get(0))?.to_vec()));
    }
    let conn = link(interp, args, 0)?;
    Ok((Some(conn), interp.to_string(&args.get(1))?.to_vec()))
}

fn escape_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (conn, text) = escaped_with(interp, args)?;
    let escaped = match conn {
        Some(conn) => conn.pq.escape_string(&text),
        None => Some(pq::escape_string_unconnected(&text)),
    };
    match escaped {
        Some(escaped) => Ok(Value::str(escaped)),
        None => Err(interp.argument_value_error(args, args.len() - 1, "Escaping string failed")),
    }
}

fn escape_bytea(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (conn, text) = escaped_with(interp, args)?;
    let escaped = match conn {
        Some(conn) => conn.pq.escape_bytea(&text),
        None => pq::escape_bytea_unconnected(&text),
    };
    match escaped {
        Some(escaped) => Ok(Value::str(escaped)),
        None => Err(interp.argument_value_error(args, args.len() - 1, "Escape failure")),
    }
}

fn escape_quoted(interp: &Interp, args: &mut Args, escape: fn(&pq::Connection, &[u8]) -> Option<Vec<u8>>) -> Result<Value> {
    let (conn, first) = leading_link(interp, args, 1)?;
    let text = interp.to_string(&args.get(first))?;
    match escape(&conn.pq, &text) {
        Some(escaped) => Ok(Value::str(escaped)),
        None => {
            interp.warning(format!("{}(): Failed to escape", args.function.name))?;
            Ok(Value::Bool(false))
        }
    }
}

fn client_encoding(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(link_or_default(interp, args)?.pq.client_encoding_name()))
}

fn trace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0);
    let mode = if args.len() > 1 { args.str(1).to_vec() } else { b"w".to_vec() };
    let conn = match args.non_null(2) {
        Some(_) => link(interp, args, 2)?,
        None => default_link(interp, &args.function.name)?,
    };
    let Some(full) = checked(interp, &args.function.name, &path)? else {
        return Ok(Value::Bool(false));
    };
    if !conn.pq.trace(&full, &mode) {
        let reason = crate::ext::standard::file::reason(&std::io::Error::last_os_error());
        let shown = String::from_utf8_lossy(&path);
        interp.warning(format!("{}({shown}): Failed to open stream: {reason}", args.function.name))?;
        return Ok(Value::Bool(false));
    }
    let flags = args.int(3);
    if flags > 0 {
        if flags & TRACE_FLAGS == 0 {
            let why = "must be PGSQL_TRACE_SUPPRESS_TIMESTAMPS and/or PGSQL_TRACE_REGRESS_MODE";
            return Err(interp.argument_value_error(args, 3, why));
        }
        conn.pq.set_trace_flags(flags as i32);
    }
    Ok(Value::Bool(true))
}

/// `COPY table ... DELIMITER E'x' NULL AS E'y'`
fn copy_command(args: &Args, direction: &str, separator: usize) -> Vec<u8> {
    let delimiter = if args.len() > separator { args.str(separator)[0] } else { b'\t' };
    let null = if args.len() > separator + 1 { args.str(separator + 1).to_vec() } else { b"\\\\N".to_vec() };
    let table = args.str(1);
    let mut command = [b"COPY ", &table[..], format!(" {direction} DELIMITER E'").as_bytes()].concat();
    command.push(delimiter);
    command.extend_from_slice(b"' NULL AS E'");
    command.extend_from_slice(&null);
    command.push(b'\'');
    command
}

/// Starts a `COPY` that must answer with `status`; false after a warning.
fn start_copy(interp: &Interp, args: &Args, conn: &Conn, command: &[u8], status: i32) -> Result<bool> {
    conn.discard();
    let started = conn.pq.exec(command).is_some_and(|r| r.status() == status);
    conn.collect(interp, &args.function.name)?;
    if !started {
        conn.warn(interp, &args.function.name, "Copy command failed")?;
    }
    Ok(started)
}

fn one_byte(interp: &Interp, args: &Args, index: usize) -> Result<()> {
    if args.len() > index && args.str(index).len() != 1 {
        return Err(interp.argument_value_error(args, index, "must be one character"));
    }
    Ok(())
}

fn copy_to(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = link(interp, args, 0)?;
    one_byte(interp, args, 2)?;
    let command = copy_command(args, "TO STDOUT", 2);
    if !start_copy(interp, args, &conn, &command, pq::COPY_OUT)? {
        return Ok(Value::Bool(false));
    }
    let mut lines = Array::new();
    loop {
        match conn.pq.get_copy_data(false) {
            Ok(line) => {
                lines.push(Value::str(line));
            }
            Err(-1) => break,
            Err(_) => {
                conn.warn(interp, &args.function.name, "getline failed")?;
                return Ok(Value::Bool(false));
            }
        }
    }
    conn.discard();
    Ok(Value::array(lines))
}

fn copy_from(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = link(interp, args, 0)?;
    one_byte(interp, args, 3)?;
    let command = copy_command(args, "FROM STDIN", 3);
    if !start_copy(interp, args, &conn, &command, pq::COPY_IN)? {
        return Ok(Value::Bool(false));
    }
    let function = &args.function.name;
    let rows = match args.get(2) {
        rows @ Value::Array(_) => rows,
        rows => interp.call_value(&Value::str("iterator_to_array"), vec![rows, Value::Bool(false)])?,
    };
    if let Value::Array(rows) = rows {
        for (_, row) in rows.iter() {
            let mut line = interp.to_string(&row.get())?.to_vec();
            if line.last().is_some_and(|&b| b != b'\n') {
                line.push(b'\n');
            }
            if conn.pq.put_copy_data(&line) != 1 {
                conn.warn(interp, function, "copy failed")?;
                return Ok(Value::Bool(false));
            }
        }
    }
    if conn.pq.put_copy_end(None) != 1 {
        conn.warn(interp, function, "putcopyend failed")?;
        return Ok(Value::Bool(false));
    }
    let mut copied = true;
    while let Some(result) = conn.pq.get_result() {
        if result.status() != pq::COMMAND_OK {
            conn.warn(interp, function, "Copy command failed")?;
            copied = false;
        }
    }
    conn.collect(interp, function)?;
    Ok(Value::Bool(copied))
}
