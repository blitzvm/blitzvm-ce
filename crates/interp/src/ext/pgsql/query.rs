//! Sending statements, at once or without waiting.
//
// A port of parts of `ext/pgsql/pgsql.c` of php-src 8.6, Copyright (c) The PHP
// Group and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: Zeev Suraski, Jouni Ahto, Yasuo Ohgaki, Chris Kings-Lynne.

use super::{leading_link, link, Conn};
use super::result;
use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::ext::standard::file::{descriptor_stream, stream_descriptor};
use crate::interp::Interp;
use blitz_pq as pq;
use blitz_runtime::{Array, Key, Value};
use std::os::fd::AsFd;
use std::rc::Rc;
use std::time::Duration;

const ASSOC: i64 = 1;
const NUM: i64 = 2;

pub fn register(table: &mut Table) {
    table.add("pg_query", query);
    table.add("pg_exec", query);
    table.add("pg_query_params", query_params);
    table.add("pg_prepare", prepare);
    table.add("pg_execute", execute);
    table.add("pg_send_query", send_query);
    table.add("pg_send_query_params", send_query_params);
    table.add("pg_send_prepare", send_prepare);
    table.add("pg_send_execute", send_execute);
    table.add("pg_get_result", |interp, args| {
        let conn = link(interp, args, 0)?;
        let found = conn.pq.get_result();
        conn.collect(interp, &args.function.name)?;
        found.map_or(Ok(Value::Bool(false)), |r| result::object(interp, &conn, r))
    });
    table.add("pg_cancel_query", cancel_query);
    table.add("pg_connection_busy", |interp, args| {
        let conn = link(interp, args, 0)?;
        if !nonblocking(interp, &conn, &args.function.name, true)? {
            return Ok(Value::Bool(false));
        }
        conn.pq.consume_input();
        let busy = conn.pq.is_busy() != 0;
        nonblocking(interp, &conn, &args.function.name, false)?;
        Ok(Value::Bool(busy))
    });
    table.add("pg_consume_input", |interp, args| Ok(Value::Bool(link(interp, args, 0)?.pq.consume_input() != 0)));
    table.add("pg_flush", flush);
    table.add("pg_get_notify", get_notify);
    table.add("pg_socket", |interp, args| {
        let conn = link(interp, args, 0)?;
        Ok(conn.pq.socket_owned().map_or(Value::Bool(false), |fd| descriptor_stream(interp, fd)))
    });
    table.add("pg_socket_poll", socket_poll);
    // These two are only there with a libpq that can do them, as in PHP.
    if pq::has_chunked_rows() {
        add_chunked_rows(table);
    }
    if pq::has_close_prepared() {
        add_close_stmt(table);
    }
    add_rest(table);
}

fn add_chunked_rows(table: &mut Table) {
    table.add("pg_set_chunked_rows_size", |interp, args| {
        let size = args.int(1);
        if size < 1 || i32::try_from(size).is_err() {
            return Err(interp.argument_value_error(args, 1, &format!("must be between 1 and {}", i32::MAX)));
        }
        Ok(Value::Bool(link(interp, args, 0)?.pq.chunked_rows_mode(size as i32) == 1))
    });
}

fn add_close_stmt(table: &mut Table) {
    table.add("pg_close_stmt", |interp, args| {
        let name = args.str(1);
        if name.is_empty() {
            return Err(interp.argument_value_error(args, 1, "must not be empty"));
        }
        let conn = link(interp, args, 0)?;
        match conn.pq.close_prepared(&name).filter(|r| r.status() == pq::COMMAND_OK) {
            Some(closed) => result::object(interp, &conn, closed),
            None => Ok(Value::Bool(false)),
        }
    });
}

fn add_rest(table: &mut Table) {
    table.add("pg_change_password", |interp, args| {
        for index in [1, 2] {
            if args.str(index).is_empty() {
                return Err(interp.argument_value_error(args, index, "must not be empty"));
            }
        }
        let conn = link(interp, args, 0)?;
        let changed = conn.pq.change_password(&args.str(1), &args.str(2));
        Ok(Value::Bool(changed.is_some_and(|r| r.status() == pq::COMMAND_OK)))
    });
    table.add("pg_put_copy_data", |interp, args| {
        let conn = link(interp, args, 0)?;
        Ok(Value::Int(conn.pq.put_copy_data(&args.str(1)).into()))
    });
    table.add("pg_put_copy_end", |interp, args| {
        let conn = link(interp, args, 0)?;
        let error = args.non_null(1).map(|_| args.str(1)).filter(|e| !e.is_empty());
        Ok(Value::Int(conn.pq.put_copy_end(error.as_ref().map(|e| e.as_slice())).into()))
    });
    table.add("pg_end_copy", |interp, args| {
        let conn = super::link_or_default(interp, args)?;
        let failed = conn.pq.end_copy() != 0;
        if failed {
            conn.warn(interp, &args.function.name, "Query failed")?;
            if interp.ini.get_int("pgsql.auto_reset_persistent") & 2 != 0 && conn.pq.status() != pq::CONNECTION_OK {
                conn.pq.reset();
            }
        }
        conn.collect(interp, &args.function.name)?;
        Ok(Value::Bool(!failed))
    });
    table.add("pg_set_client_encoding", set_client_encoding);
    table.add("pg_setclientencoding", set_client_encoding);
}

fn set_client_encoding(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (conn, first) = leading_link(interp, args, 1)?;
    let name = interp.to_string(&args.get(first))?;
    Ok(Value::Int(conn.pq.set_client_encoding(&name).into()))
}

/// The values of parameters: null stays, the rest are texts.
fn parameters(interp: &Interp, values: &Value) -> Result<Vec<pq::Parameter>> {
    let Value::Array(values) = values else {
        return Ok(Vec::new());
    };
    let mut parameters = Vec::with_capacity(values.len());
    for (_, slot) in values.iter() {
        parameters.push(match slot.get() {
            Value::Null => pq::Parameter::Null,
            value => pq::Parameter::Text(interp.to_string(&value)?.to_vec()),
        });
    }
    Ok(parameters)
}

/// A call that waits for its answer.
fn run(interp: &Interp, function: &str, conn: &Rc<Conn>, send: impl Fn() -> Option<pq::QueryResult>) -> Result<Value> {
    if conn.pq.set_nonblocking(false) != 0 {
        interp.notice(format!("{function}(): Cannot set connection to blocking mode"))?;
        return Ok(Value::Bool(false));
    }
    if conn.discard() > 0 {
        interp.notice(format!(
            "{function}(): Found results on this connection. Use pg_get_result() to get these results first"
        ))?;
    }
    let mut found = send();
    if interp.ini.get_int("pgsql.auto_reset_persistent") & 2 != 0 && conn.pq.status() != pq::CONNECTION_OK {
        conn.pq.reset();
        found = send();
    }
    conn.collect(interp, function)?;
    match found {
        Some(found) if !failed(found.status()) => result::object(interp, conn, found),
        _ => {
            conn.warn(interp, function, "Query failed")?;
            Ok(Value::Bool(false))
        }
    }
}

pub fn failed(status: i32) -> bool {
    matches!(status, pq::EMPTY_QUERY | pq::BAD_RESPONSE | pq::NONFATAL_ERROR | pq::FATAL_ERROR)
}

fn query(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (conn, first) = leading_link(interp, args, 1)?;
    let sql = interp.to_string(&args.get(first))?;
    run(interp, &args.function.name, &conn, || conn.pq.exec(&sql))
}

fn query_params(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (conn, first) = leading_link(interp, args, 2)?;
    let sql = interp.to_string(&args.get(first))?;
    let values = parameters(interp, &args.get(first + 1))?;
    run(interp, &args.function.name, &conn, || conn.pq.exec_params(&sql, &values))
}

fn prepare(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (conn, first) = leading_link(interp, args, 2)?;
    let name = interp.to_string(&args.get(first))?;
    let sql = interp.to_string(&args.get(first + 1))?;
    run(interp, &args.function.name, &conn, || conn.pq.prepare(&name, &sql, &[]))
}

fn execute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (conn, first) = leading_link(interp, args, 2)?;
    let name = interp.to_string(&args.get(first))?;
    let values = parameters(interp, &args.get(first + 1))?;
    run(interp, &args.function.name, &conn, || conn.pq.exec_prepared(&name, &values))
}

/// Switches nonblocking mode on or off; false, after a notice, if it cannot.
fn nonblocking(interp: &Interp, conn: &Conn, function: &str, on: bool) -> Result<bool> {
    if conn.pq.set_nonblocking(on) == 0 {
        return Ok(true);
    }
    let mode = if on { "nonblocking" } else { "blocking" };
    interp.notice(format!("{function}(): Cannot set connection to {mode} mode"))?;
    Ok(false)
}

/// Sends without waiting for the answer. A connection in blocking mode waits
/// until all of it is on the way.
fn send(interp: &Interp, function: &str, conn: &Conn, send: impl Fn() -> i32) -> Result<Value> {
    let was_nonblocking = conn.pq.is_nonblocking() != 0;
    if !was_nonblocking && !nonblocking(interp, conn, function, true)? {
        return Ok(Value::Bool(false));
    }
    if conn.pq.get_result().is_some() {
        interp.notice(format!(
            "{function}(): There are results on this connection. Call pg_get_result() until it returns FALSE"
        ))?;
    }
    if send() == 0 {
        if was_nonblocking {
            return Ok(Value::Bool(false));
        }
        if interp.ini.get_int("pgsql.auto_reset_persistent") & 2 != 0 && conn.pq.status() != pq::CONNECTION_OK {
            conn.pq.reset();
        }
        if send() == 0 {
            return Ok(Value::Bool(false));
        }
    }
    let mut left = conn.pq.flush();
    if !was_nonblocking {
        while left != 0 {
            if left == -1 {
                interp.notice(format!("{function}(): Could not empty PostgreSQL send buffer"))?;
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
            left = conn.pq.flush();
        }
        nonblocking(interp, conn, function, false)?;
    }
    Ok(match left {
        0 => Value::Bool(true),
        -1 => Value::Bool(false),
        _ => Value::Int(0),
    })
}

fn send_query(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = link(interp, args, 0)?;
    let sql = args.str(1);
    send(interp, &args.function.name, &conn, || conn.pq.send_query(&sql))
}

fn send_query_params(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = link(interp, args, 0)?;
    let sql = args.str(1);
    let values = parameters(interp, &args.get(2))?;
    send(interp, &args.function.name, &conn, || conn.pq.send_query_params(&sql, &values))
}

fn send_prepare(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = link(interp, args, 0)?;
    let (name, sql) = (args.str(1), args.str(2));
    send(interp, &args.function.name, &conn, || conn.pq.send_prepare(&name, &sql))
}

fn send_execute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = link(interp, args, 0)?;
    let name = args.str(1);
    let values = parameters(interp, &args.get(2))?;
    send(interp, &args.function.name, &conn, || conn.pq.send_query_prepared(&name, &values))
}

fn cancel_query(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = link(interp, args, 0)?;
    if !nonblocking(interp, &conn, &args.function.name, true)? {
        return Ok(Value::Bool(false));
    }
    let asked = conn.pq.cancel();
    if let Err(why) = &asked {
        interp.warning([b"cannot cancel the query: ", &why[..]].concat())?;
    }
    conn.discard();
    nonblocking(interp, &conn, &args.function.name, false)?;
    Ok(Value::Bool(asked.is_ok()))
}

fn flush(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = link(interp, args, 0)?;
    let function = &args.function.name;
    let was_nonblocking = conn.pq.is_nonblocking() != 0;
    if !was_nonblocking && !nonblocking(interp, &conn, function, true)? {
        return Ok(Value::Bool(false));
    }
    let left = conn.pq.flush();
    if !was_nonblocking && conn.pq.set_nonblocking(false) == -1 {
        interp.notice(format!("{function}(): Failed resetting connection to blocking mode"))?;
    }
    Ok(match left {
        0 => Value::Bool(true),
        1 => Value::Int(0),
        _ => Value::Bool(false),
    })
}

fn get_notify(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = link(interp, args, 0)?;
    let mode = args.int_or(1, ASSOC);
    if mode & (ASSOC | NUM) == 0 {
        return Err(interp.argument_value_error(args, 1, "must be one of PGSQL_ASSOC, PGSQL_NUM, or PGSQL_BOTH"));
    }
    conn.pq.consume_input();
    let Some(found) = conn.pq.notification() else {
        return Ok(Value::Bool(false));
    };
    let mut array = Array::new();
    let values = [Value::str(found.channel), Value::Int(found.pid.into()), Value::str(found.payload)];
    if mode & NUM != 0 {
        for (index, value) in values.iter().enumerate() {
            array.set(Key::Int(index as i64), value.clone());
        }
    }
    if mode & ASSOC != 0 {
        for (name, value) in ["message", "pid", "payload"].into_iter().zip(values) {
            array.set_str(name, value);
        }
    }
    Ok(Value::array(array))
}

fn socket_poll(interp: &Interp, args: &mut Args) -> Result<Value> {
    let wrong = || -> Unwind {
        interp.type_error(format!("{}(): Argument #1 ($socket) invalid resource socket", args.function.name))
    };
    let Some(descriptor) = stream_descriptor(interp, &args.function.name, args.resource(0))? else {
        return Err(wrong());
    };
    let end = args.int_or(3, -1);
    Ok(Value::Int(pq::socket_poll(descriptor.as_fd(), args.int(1) != 0, args.int(2) != 0, end).into()))
}
