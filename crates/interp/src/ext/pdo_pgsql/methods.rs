//! The methods of `Pdo\Pgsql`: `COPY`, large objects and notifications.
//
// A port of those of `ext/pdo_pgsql/pgsql_driver.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Edin Kadribasic, Ilia Alshanetsky.

use super::{pq, sqlstate, PgsqlConnection, Server};
use crate::builtin::{Args, Builtin};
use crate::control::Result;
use crate::ext::pdo::{self, add_method, Dbh, Fail};
use crate::ext::standard::file::{basedir, device_stream, stream::Device};
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use indexmap::IndexMap;
use std::io::Write;
use std::rc::Rc;

const FETCH_DEFAULT: i64 = 0;
const FETCH_ASSOC: i64 = 2;
const FETCH_NUM: i64 = 3;
const FETCH_BOTH: i64 = 4;
const SEEK_SET: i32 = 0;
const SEEK_END: i32 = 2;
const READ: i32 = 0x40000;
const WRITE: i32 = 0x20000;

type Method = fn(&Interp, &mut Args) -> Result<Value>;

const METHODS: &[(&str, &str, &str, usize, Method)] = &[
    ("escapeIdentifier", "", "input:string:", 1, escape_identifier),
    ("copyFromArray", "pgsqlCopyFromArray", "tableName:string:;rows:Traversable|array:;separator:string:o;nullAs:string:o;fields:?string:o", 2, copy_from_array),
    ("copyFromFile", "pgsqlCopyFromFile", "tableName:string:;filename:string:;separator:string:o;nullAs:string:o;fields:?string:o", 2, copy_from_file),
    ("copyToArray", "pgsqlCopyToArray", "tableName:string:;separator:string:o;nullAs:string:o;fields:?string:o", 1, copy_to_array),
    ("copyToFile", "pgsqlCopyToFile", "tableName:string:;filename:string:;separator:string:o;nullAs:string:o;fields:?string:o", 2, copy_to_file),
    ("lobCreate", "pgsqlLOBCreate", "", 0, lob_create),
    ("lobOpen", "pgsqlLOBOpen", "oid:string:;mode:string:o", 1, lob_open),
    ("lobUnlink", "pgsqlLOBUnlink", "oid:string:", 1, lob_unlink),
    ("getNotify", "pgsqlGetNotify", "fetchMode:int:o;timeoutMilliseconds:int:o", 0, get_notify),
    ("getPid", "pgsqlGetPid", "", 0, get_pid),
    ("setNoticeCallback", "", "callback:?callable:", 1, set_notice_callback),
];

/// The methods of the class, and under their old names those a plain `PDO`
/// object has too.
pub fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    for &(name, old, params, required, handler) in METHODS {
        add_method(table, &format!("Pdo\\Pgsql::{name}"), params, required, handler);
        if !old.is_empty() {
            add_method(table, &format!("PDO::{old}"), params, required, handler);
        }
    }
}

/// The connection of the object, with its error forgotten.
fn open(interp: &Interp, args: &Args) -> Result<(Rc<Dbh>, Rc<Server>)> {
    let (_, dbh) = pdo::dbh_of(interp, args)?;
    let server = match dbh.connection.as_any().downcast_ref::<PgsqlConnection>() {
        Some(connection) => connection.0.clone(),
        None => return Err(interp.error("PDO object is not a PostgreSQL connection")),
    };
    dbh.clear_error();
    Ok((dbh, server))
}

/// Reports what the server or the library refused, giving `false`.
fn failed(interp: &Interp, args: &Args, dbh: &Dbh, fail: Fail) -> Result<Value> {
    dbh.target().fail(interp, &args.function.name, fail)?;
    Ok(Value::Bool(false))
}

fn library_failed(interp: &Interp, args: &Args, dbh: &Dbh, server: &Server) -> Result<Value> {
    failed(interp, args, dbh, server.failed(pq::FATAL_ERROR, None))
}

fn escape_identifier(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (dbh, server) = open(interp, args)?;
    match server.pq.escape_identifier(&args.str(0)) {
        Some(escaped) => Ok(Value::str(escaped)),
        None => library_failed(interp, args, &dbh, &server),
    }
}

/// A `COPY` command from the arguments from `first` on: separator, the text
/// of NULL and the columns.
fn copy_command(args: &Args, table: &[u8], direction: &str, first: usize) -> Vec<u8> {
    let given = |index: usize| (args.len() > index).then(|| args.str(index).to_vec());
    let separator = given(first).and_then(|s| s.first().copied()).unwrap_or(b'\t');
    let null_as = given(first + 1).filter(|s| !s.is_empty()).unwrap_or_else(|| b"\\\\N".to_vec());
    let mut command = b"COPY ".to_vec();
    command.extend_from_slice(table);
    if args.non_null(first + 2).is_some() {
        command.extend_from_slice(b" (");
        command.extend_from_slice(&args.str(first + 2));
        command.push(b')');
    }
    command.extend_from_slice(format!(" {direction} WITH DELIMITER E'").as_bytes());
    command.push(separator);
    command.extend_from_slice(b"' NULL AS E'");
    command.extend_from_slice(&null_as);
    command.push(b'\'');
    command
}

/// Starts a `COPY`, which must answer with `status`.
fn start_copy(server: &Server, command: &[u8], status: i32) -> std::result::Result<(), Fail> {
    while server.pq.get_result().is_some() {}
    match server.pq.exec(command) {
        Some(result) if result.status() == status => Ok(()),
        result => Err(server.failed(pq::FATAL_ERROR, sqlstate(result.as_ref()))),
    }
}

/// Sends the lines and ends the copy.
fn send_lines(interp: &Interp, args: &Args, dbh: &Dbh, server: &Server, lines: &Array) -> Result<Value> {
    for (_, line) in lines.iter() {
        let mut line = interp.to_string(&line.get())?.to_vec();
        if line.last().is_some_and(|&b| b != b'\n') {
            line.push(b'\n');
        }
        if server.pq.put_copy_data(&line) != 1 {
            return library_failed(interp, args, dbh, server);
        }
    }
    if server.pq.put_copy_end(None) != 1 {
        return library_failed(interp, args, dbh, server);
    }
    let mut refused = None;
    while let Some(result) = server.pq.get_result() {
        if result.status() != pq::COMMAND_OK {
            refused = Some(server.failed(pq::FATAL_ERROR, sqlstate(Some(&result))));
        }
    }
    server.notices(interp)?;
    match refused {
        Some(fail) => failed(interp, args, dbh, fail),
        None => Ok(Value::Bool(true)),
    }
}

fn copy_from_array(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (dbh, server) = open(interp, args)?;
    let command = copy_command(args, &args.str(0), "FROM STDIN", 2);
    if let Err(fail) = start_copy(&server, &command, pq::COPY_IN) {
        return failed(interp, args, &dbh, fail);
    }
    let rows = match args.get(1) {
        rows @ Value::Array(_) => rows,
        rows => interp.call_value(&Value::str("iterator_to_array"), vec![rows, Value::Bool(false)])?,
    };
    let Value::Array(rows) = rows else {
        return Ok(Value::Bool(false));
    };
    send_lines(interp, args, &dbh, &server, &rows)
}

fn copy_from_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (dbh, server) = open(interp, args)?;
    let filename = Value::String(args.str(1));
    if !basedir::allowed(interp, &args.function.name, &args.str(1))? {
        return failed(interp, args, &dbh, server.refuse("Unable to open the file"));
    }
    let readable = interp.call_value(&Value::str("is_readable"), vec![filename.clone()])?;
    if !blitz_runtime::convert::to_bool(&readable) {
        return failed(interp, args, &dbh, server.refuse("Unable to open the file"));
    }
    let lines = interp.call_value(&Value::str("file"), vec![filename])?;
    let command = copy_command(args, &args.str(0), "FROM STDIN", 2);
    if let Err(fail) = start_copy(&server, &command, pq::COPY_IN) {
        return failed(interp, args, &dbh, fail);
    }
    let Value::Array(lines) = lines else {
        return Ok(Value::Bool(false));
    };
    send_lines(interp, args, &dbh, &server, &lines)
}

/// The rows a `COPY` to the client gives.
fn receive(server: &Server, mut take: impl FnMut(Vec<u8>)) -> std::result::Result<(), Fail> {
    loop {
        match server.pq.get_copy_data(false) {
            Ok(row) => take(row),
            Err(-1) => break,
            Err(_) => return Err(server.failed(pq::FATAL_ERROR, None)),
        }
    }
    while server.pq.get_result().is_some() {}
    Ok(())
}

fn copy_to_array(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (dbh, server) = open(interp, args)?;
    let command = copy_command(args, &args.str(0), "TO STDIN", 1);
    let mut rows = Array::new();
    let outcome = start_copy(&server, &command, pq::COPY_OUT)
        .and_then(|()| receive(&server, |row| {
            rows.push(Value::str(row));
        }));
    match outcome {
        Ok(()) => Ok(Value::array(rows)),
        Err(fail) => failed(interp, args, &dbh, fail),
    }
}

fn copy_to_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (dbh, server) = open(interp, args)?;
    let created = match basedir::checked(interp, &args.function.name, &args.str(1))? {
        Some(full) => {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true);
            basedir::open(interp, &full, &mut options, true).ok()
        }
        None => None,
    };
    let Some(mut file) = created else {
        return failed(interp, args, &dbh, server.refuse("Unable to open the file for writing"));
    };
    let command = copy_command(args, &args.str(0), "TO STDIN", 2);
    let mut written = true;
    let outcome = start_copy(&server, &command, pq::COPY_OUT)
        .and_then(|()| receive(&server, |row| written &= file.write_all(&row).is_ok()));
    match outcome {
        Ok(()) if written => Ok(Value::Bool(true)),
        Ok(()) => failed(interp, args, &dbh, server.refuse("Unable to write to file")),
        Err(fail) => failed(interp, args, &dbh, fail),
    }
}

fn lob_create(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (dbh, server) = open(interp, args)?;
    match server.pq.large_create(None) {
        0 => library_failed(interp, args, &dbh, &server),
        oid => Ok(Value::str(oid.to_string().into_bytes())),
    }
}

/// The number at the start of a text, as `strtoul` reads it.
fn oid_of(text: &[u8]) -> u32 {
    let digits: String = text.trim_ascii_start().iter().take_while(|b| b.is_ascii_digit()).map(|&b| b as char).collect();
    digits.parse().unwrap_or(0)
}

/// A large object as a stream.
struct LobStream {
    server: Rc<Server>,
    descriptor: i32,
}

impl Device for LobStream {
    fn read(&mut self, position: u64, buffer: &mut [u8]) -> std::result::Result<usize, String> {
        let pq = &self.server.pq;
        pq.large_seek(self.descriptor, position as i64, SEEK_SET);
        let data = pq.large_read(self.descriptor, buffer.len()).ok_or_else(String::new)?;
        buffer[..data.len()].copy_from_slice(&data);
        Ok(data.len())
    }

    fn write(&mut self, position: u64, data: &[u8]) -> std::result::Result<usize, String> {
        let pq = &self.server.pq;
        pq.large_seek(self.descriptor, position as i64, SEEK_SET);
        usize::try_from(pq.large_write(self.descriptor, data)).map_err(|_| String::new())
    }

    fn size(&self) -> u64 {
        u64::try_from(self.server.pq.large_seek(self.descriptor, 0, SEEK_END)).unwrap_or(0)
    }

    fn kind(&self) -> (Option<&'static str>, &'static str) {
        (None, "pdo_pgsql lob stream")
    }

    fn close(&mut self, _: &Interp) -> bool {
        self.server.pq.large_close(self.descriptor);
        true
    }
}

fn lob_open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let oid = oid_of(&args.str(0));
    if oid == 0 {
        return Ok(Value::Bool(false));
    }
    let writes = args.len() > 1 && args.str(1).iter().any(|b| matches!(b, b'+' | b'w'));
    let (dbh, server) = open(interp, args)?;
    let mode = if writes { READ | WRITE } else { READ };
    let descriptor = server.pq.large_open(oid, mode);
    if descriptor < 0 {
        return library_failed(interp, args, &dbh, &server);
    }
    Ok(large_object_stream(interp, server, descriptor, oid))
}

fn large_object_stream(interp: &Interp, server: Rc<Server>, descriptor: i32, oid: u32) -> Value {
    let stream = device_stream(interp, Box::new(LobStream { server: server.clone(), descriptor }), "r+b");
    if let Value::Resource(resource) = &stream {
        server.lobs.borrow_mut().push((Rc::downgrade(resource), oid));
    }
    stream
}

/// The stream of the large object of that OID, to read; None if there is none.
pub(super) fn read_large_object(interp: &Interp, server: &Rc<Server>, oid: u32) -> Option<Value> {
    let descriptor = server.pq.large_open(oid, READ);
    (descriptor >= 0).then(|| large_object_stream(interp, server.clone(), descriptor, oid))
}

fn lob_unlink(interp: &Interp, args: &mut Args) -> Result<Value> {
    let oid = oid_of(&args.str(0));
    if oid == 0 {
        return Ok(Value::Bool(false));
    }
    let (dbh, server) = open(interp, args)?;
    if server.pq.large_unlink(oid) == 1 {
        return Ok(Value::Bool(true));
    }
    library_failed(interp, args, &dbh, &server)
}

fn get_notify(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (dbh, server) = open(interp, args)?;
    let mut mode = args.int_or(0, FETCH_DEFAULT);
    let timeout = args.int_or(1, 0);
    if mode == FETCH_DEFAULT {
        mode = dbh.default_fetch();
    }
    if !matches!(mode, FETCH_ASSOC | FETCH_NUM | FETCH_BOTH) {
        return Err(interp.value_error(format!(
            "{}(): Argument #1 ($fetchMode) must be one of PDO::FETCH_BOTH, PDO::FETCH_ASSOC, or PDO::FETCH_NUM",
            args.function.name
        )));
    }
    if timeout < 0 {
        return Err(interp.value_error(format!(
            "{}(): Argument #2 ($timeoutMilliseconds) must be greater than or equal to 0",
            args.function.name
        )));
    }
    let milliseconds = i32::try_from(timeout).unwrap_or(i32::MAX);
    if i64::from(milliseconds) != timeout {
        interp.warning(format!("{}(): Timeout was shrunk to {}", args.function.name, i32::MAX))?;
    }
    if server.pq.consume_input() == 0 {
        return library_failed(interp, args, &dbh, &server);
    }
    let mut found = server.pq.notification();
    if found.is_none() && milliseconds > 0 {
        server.pq.wait(false, milliseconds);
        if server.pq.consume_input() == 0 {
            return library_failed(interp, args, &dbh, &server);
        }
        found = server.pq.notification();
    }
    let Some(found) = found else {
        return Ok(Value::Bool(false));
    };
    let mut row = Array::new();
    let payload = (!found.payload.is_empty()).then_some(found.payload);
    if mode != FETCH_ASSOC {
        row.push(Value::str(found.channel.clone()));
        row.push(Value::Int(i64::from(found.pid)));
        if let Some(payload) = &payload {
            row.push(Value::str(payload.clone()));
        }
    }
    if mode != FETCH_NUM {
        row.set_str("message", Value::str(found.channel));
        row.set_str("pid", i64::from(found.pid));
        if let Some(payload) = payload {
            row.set_str("payload", Value::str(payload));
        }
    }
    Ok(Value::array(row))
}

fn get_pid(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, server) = open(interp, args)?;
    Ok(Value::Int(i64::from(server.pq.backend_pid())))
}

fn set_notice_callback(interp: &Interp, args: &mut Args) -> Result<Value> {
    let callback = args.non_null(0).map(|_| args.get(0));
    let (_, server) = open(interp, args)?;
    let old = server.notice_callback.replace(callback);
    drop(old);
    Ok(Value::Null)
}
