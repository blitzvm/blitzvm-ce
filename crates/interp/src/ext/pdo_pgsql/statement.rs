//! A statement of the PostgreSQL driver: prepared by the server, sent with its
//! values apart, or put together here; optionally over a cursor or with the
//! rows fetched as they arrive.
//
// A port of `ext/pdo_pgsql/pgsql_statement.c` and of the statement parts of
// `pgsql_driver.c` and `ext/pdo/pdo_sql_parser.re`, php-src 8.6, Copyright
// (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Edin Kadribasic, Ilia Alshanetsky, George
// Schlossnagle, Wez Furlong.

use super::{pq, read_large_object, Server, ATTR_CHUNK_SIZE, ATTR_DISABLE_PREPARES, ATTR_PREFETCH, ATTR_RESULT_MEMORY_SIZE};
use crate::ext::pdo::sql_parser::{self, is_escaped_question, Parsed};
use crate::ext::pdo::{self, Fail, Op, Param, Statement};
use crate::ext::standard::file::memory_stream;
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Key, Value};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

const CURSOR_SCROLL: i64 = 1;

const BOOL: u32 = 16;
const BYTEA: u32 = 17;
const INT8: u32 = 20;
const INT2: u32 = 21;
const INT4: u32 = 23;
const OID: u32 = 26;
const FLOAT4: u32 = 700;
const FLOAT8: u32 = 701;

/// What an executed statement holds on the client and the server.
pub(super) struct Held {
    rows: Weak<RefCell<Rows>>,
    /// The name and state of its prepared statement.
    prepared: Option<(Vec<u8>, Weak<Cell<bool>>)>,
}

impl Held {
    fn release(self, server: &Server) {
        if let Some(rows) = self.rows.upgrade() {
            rows.take();
        }
        if let Some((name, done)) = self.prepared
            && let Some(done) = done.upgrade()
            && done.replace(false)
        {
            server.close_statement(&name);
        }
    }
}

/// How the statement reaches the server.
enum Way {
    /// Prepared under a name, which is done when first executed.
    Prepared { name: Vec<u8>, done: Rc<Cell<bool>> },
    /// Sent with its values apart each time.
    Parameters,
    /// With the values written into the text.
    Emulated,
    /// Behind a scrollable cursor.
    Cursor { name: String, declared: Cell<bool> },
}

/// A parameter as it was when the statement was last executed.
struct Bound {
    number: i64,
    name: Option<Vec<u8>>,
    kind: i64,
    value: Value,
    /// The OID, if the value is the stream of a large object.
    large_object: Option<u32>,
}

#[derive(Default)]
pub(super) struct Rows {
    result: Option<pq::QueryResult>,
    /// The row after the current one.
    next: i32,
    count: i64,
}

pub struct PgsqlStatement {
    server: Rc<Server>,
    /// Tells this statement from the others of the connection.
    serial: u64,
    query: Vec<u8>,
    parsed: Parsed,
    /// The text for the server, with `$1` and so on.
    rewritten: Vec<u8>,
    /// The names, or positions, behind `$1` and so on.
    names: Vec<Vec<u8>>,
    way: Way,
    lazy: bool,
    chunk_size: i64,
    bound: RefCell<Vec<Bound>>,
    sent: RefCell<Option<Vec<u8>>>,
    rows: Rc<RefCell<Rows>>,
}

fn refused(detail: &str) -> Fail {
    Fail::Pdo("HY093", detail.to_string())
}

fn usable(status: i32) -> bool {
    matches!(status, pq::COMMAND_OK | pq::TUPLES_OK | pq::SINGLE_TUPLE | pq::TUPLES_CHUNK)
}

impl PgsqlStatement {
    pub fn prepare(
        interp: &Interp,
        server: Rc<Server>,
        sql: &[u8],
        options: Option<&Array>,
    ) -> Op<PgsqlStatement> {
        let option = |attribute: i64| options.and_then(|o| o.get(&Key::Int(attribute)));
        let number = |attribute: i64| option(attribute).map(|v| convert::to_int(&v));
        let scrollable = number(pdo::ATTR_CURSOR) == Some(CURSOR_SCROLL);
        let prefetch = number(ATTR_PREFETCH);
        let lazy = prefetch.map_or(server.lazy.get(), |v| v == 0);
        // Without chunked rows the option means nothing and is not looked at.
        let given_size = if pq::has_chunked_rows() { number(ATTR_CHUNK_SIZE) } else { None };
        let mut size = match (given_size, prefetch) {
            (Some(size), _) => size,
            (None, Some(_)) => 0,
            (None, None) => server.chunk_size.get(),
        };
        size = super::chunk_size(interp, size)?;
        if size >= 1 && scrollable {
            if given_size.is_some() {
                let message = "Pdo\\Pgsql::ATTR_CHUNK_SIZE cannot be combined with PDO::ATTR_CURSOR set to \
                               PDO::CURSOR_SCROLL";
                return Err(Fail::Raised(interp.value_error(message)));
            }
            size = 0;
        }
        let lazy = !scrollable && (lazy || size >= 1);

        // With driver options the connection's settings stand in for the
        // options left out.
        let flag = |attribute: i64, default: bool| number(attribute).map_or(default, |v| v == 1);
        let emulate = flag(pdo::ATTR_EMULATE_PREPARES, server.emulate.get());
        let execute_only = flag(ATTR_DISABLE_PREPARES, server.disable_prepares.get());

        let (parsed, quoted_escape) = sql_parser::pgsql_placeholders(sql).map_err(refused)?;
        if quoted_escape {
            interp.deprecated(
                "PDO::prepare(): Escaping question marks inside dollar quoted strings is not required anymore \
                 and is deprecated",
            )?;
        }
        let serial = server.statements.get() + 1;
        server.statements.set(serial);
        let counter = || {
            server.counter.set(server.counter.get() + 1);
            server.counter.get()
        };
        let way = if scrollable {
            Way::Cursor { name: format!("pdo_crsr_{:08x}", counter()), declared: Cell::new(false) }
        } else if emulate {
            Way::Emulated
        } else if execute_only {
            Way::Parameters
        } else {
            Way::Prepared { name: format!("pdo_stmt_{:08x}", counter()).into_bytes(), done: Rc::default() }
        };
        let mut names: Vec<Vec<u8>> = Vec::new();
        let replacements: Vec<Vec<u8>> = parsed
            .placeholders
            .iter()
            .map(|placeholder| {
                if is_escaped_question(sql, placeholder) {
                    return b"?".to_vec();
                }
                let text = sql[placeholder.start..placeholder.end].to_vec();
                if matches!(way, Way::Emulated | Way::Cursor { .. }) {
                    return text;
                }
                let found = names.iter().position(|n| parsed.named && *n == text);
                let index = found.unwrap_or_else(|| {
                    names.push(text);
                    names.len() - 1
                });
                format!("${}", index + 1).into_bytes()
            })
            .collect();
        let rewritten = sql_parser::replace(sql, &parsed.placeholders, &replacements);
        Ok(PgsqlStatement {
            server: server.clone(),
            serial,
            query: sql.to_vec(),
            parsed,
            rewritten,
            names,
            way,
            lazy,
            chunk_size: size,
            bound: RefCell::default(),
            sent: RefCell::new(None),
            rows: Rc::default(),
        })
    }

    /// The statement with the values written into it.
    fn emulated_query(&self, interp: &Interp, bound: &[Bound]) -> Op<Vec<u8>> {
        if bound.is_empty() {
            return Ok(self.rewritten.clone());
        }
        let sql = &self.query;
        let marks: Vec<_> =
            self.parsed.placeholders.iter().filter(|p| !is_escaped_question(sql, p)).collect();
        let find = |position: usize| {
            if self.parsed.named {
                let name = &sql[marks[position].start..marks[position].end];
                bound.iter().find(|b| b.name.as_deref() == Some(name))
            } else {
                bound.iter().find(|b| b.number == position as i64)
            }
        };
        let used_twice = self.parsed.named
            && marks.len() > bound.len()
            && (0..marks.len()).all(|i| find(i).is_some());
        if marks.len() != bound.len() && !used_twice {
            return Err(refused("number of bound variables does not match number of tokens"));
        }
        let mut values = Vec::new();
        let mut position = 0;
        for placeholder in &self.parsed.placeholders {
            if is_escaped_question(sql, placeholder) {
                values.push(b"?".to_vec());
                continue;
            }
            let Some(parameter) = find(position) else {
                return Err(refused("parameter was not defined"));
            };
            position += 1;
            let value = &parameter.value;
            values.push(match parameter.kind & 0xFFFF {
                _ if value.is_null() => b"NULL".to_vec(),
                pdo::PARAM_BOOL => if convert::to_bool(value) { b"'t'".to_vec() } else { b"'f'".to_vec() },
                pdo::PARAM_INT => convert::to_int(value).to_string().into_bytes(),
                pdo::PARAM_NULL => b"NULL".to_vec(),
                _ => {
                    let text = interp.to_string(value)?;
                    self.server.literal(&text, parameter.kind).ok_or(Fail::Quiet)?
                }
            });
        }
        Ok(sql_parser::replace(sql, &self.parsed.placeholders, &values))
    }

    /// The values for `$1` and so on, and their types where they matter.
    fn parameters(&self, interp: &Interp, bound: &[Bound]) -> Op<(Vec<pq::Parameter>, Vec<u32>)> {
        let mut values: Vec<pq::Parameter> = (0..self.names.len()).map(|_| pq::Parameter::Null).collect();
        let mut types = vec![0; self.names.len()];
        // A statement without placeholders has nowhere to put values.
        for parameter in bound.iter().filter(|_| !self.names.is_empty()) {
            let index = usize::try_from(parameter.number).ok().filter(|&i| i < values.len());
            let Some(index) = index else {
                return Err(refused("parameter was not defined"));
            };
            let slot = &mut values[index];
            if let Some(oid) = parameter.large_object {
                *slot = pq::Parameter::Binary(oid.to_be_bytes().to_vec());
                types[index] = OID;
                continue;
            }
            let kind = parameter.kind & 0xFFFF;
            *slot = match &parameter.value {
                _ if kind == pdo::PARAM_NULL => pq::Parameter::Null,
                Value::Null => pq::Parameter::Null,
                Value::Bool(b) => pq::Parameter::Text(if *b { b"t".to_vec() } else { b"f".to_vec() }),
                value if kind == pdo::PARAM_BOOL => {
                    pq::Parameter::Text(if convert::to_bool(value) { b"t".to_vec() } else { b"f".to_vec() })
                }
                value if kind == pdo::PARAM_LOB => pq::Parameter::Binary(interp.to_string(value)?.to_vec()),
                value => pq::Parameter::Text(interp.to_string(value)?.to_vec()),
            };
        }
        // Too few or too many values are for the server to complain about.
        values.resize_with(bound.len(), || pq::Parameter::Null);
        if !self.names.is_empty() {
            types.truncate(bound.len());
        }
        Ok((values, types))
    }

    /// Ends the rows that are still arriving, and forgets the result.
    fn finish(&self) {
        let rows = self.rows.take();
        if self.server.running.get() == self.serial {
            if rows.result.is_some() {
                let _ = self.server.pq.cancel();
            }
            self.server.drain();
        }
    }

    fn command(&self, interp: &Interp, sql: &str) -> Op<pq::QueryResult> {
        self.server.exec(interp, sql.as_bytes())
    }

    /// Sends the statement; the result, or the first rows of it.
    fn send(&self, interp: &Interp, bound: &[Bound]) -> Op<Option<pq::QueryResult>> {
        let server = &self.server;
        let connection = &server.pq;
        Ok(match &self.way {
            Way::Cursor { name, declared } => {
                if declared.get() {
                    if server.close_cursor_named(name) {
                        declared.set(false);
                    }
                }
                let query = self.emulated_query(interp, bound)?;
                let mut declare = format!("DECLARE {name} SCROLL CURSOR WITH HOLD FOR ").into_bytes();
                declare.extend_from_slice(&query);
                *self.sent.borrow_mut() = Some(query);
                server.exec(interp, &declare)?;
                declared.set(true);
                Some(self.command(interp, &format!("FETCH FORWARD 0 FROM {name}"))?)
            }
            Way::Prepared { name, done } => {
                let (values, types) = self.parameters(interp, bound)?;
                if !done.get() {
                    let mut result = connection.prepare(name, &self.rewritten, &types);
                    // Left over from an earlier script on a kept connection.
                    if sqlstate_is(result.as_ref(), "42P05") {
                        server.close_statement(name);
                        result = connection.prepare(name, &self.rewritten, &types);
                    }
                    server.notices(interp)?;
                    if !result.as_ref().is_some_and(|r| usable(r.status())) {
                        return Err(server.failed_result(result.as_ref()));
                    }
                    done.set(true);
                    server.prepared.borrow_mut().push(name.clone());
                }
                if self.lazy {
                    self.arriving(connection.send_query_prepared(name, &values))?
                } else {
                    connection.exec_prepared(name, &values)
                }
            }
            Way::Parameters => {
                let (values, _) = self.parameters(interp, bound)?;
                if self.lazy {
                    self.arriving(connection.send_query_params(&self.rewritten, &values))?
                } else {
                    connection.exec_params(&self.rewritten, &values)
                }
            }
            Way::Emulated => {
                let query = self.emulated_query(interp, bound)?;
                *self.sent.borrow_mut() = Some(query.clone());
                if self.lazy {
                    self.arriving(connection.send_query(&query))?
                } else {
                    connection.exec(&query)
                }
            }
        })
    }

    /// The first rows of a query just sent.
    fn arriving(&self, sent: i32) -> Op<Option<pq::QueryResult>> {
        if sent == 0 {
            return Err(self.server.failed(0, None));
        }
        let connection = &self.server.pq;
        if self.chunk_size >= 1 {
            connection.chunked_rows_mode(self.chunk_size as i32);
        } else {
            connection.single_row_mode();
        }
        self.server.running.set(self.serial);
        Ok(connection.get_result())
    }

    fn type_name(&self, oid: u32) -> Option<Vec<u8>> {
        let name: &str = match oid {
            BOOL => "bool",
            BYTEA => "bytea",
            INT8 => "int8",
            INT2 => "int2",
            INT4 => "int4",
            FLOAT4 => "float4",
            FLOAT8 => "float8",
            25 => "text",
            1043 => "varchar",
            1082 => "date",
            1114 => "timestamp",
            _ => return self.first_value(&format!("SELECT TYPNAME FROM PG_TYPE WHERE OID={oid}")),
        };
        Some(name.as_bytes().to_vec())
    }

    fn first_value(&self, sql: &str) -> Option<Vec<u8>> {
        let result = self.server.pq.exec(sql.as_bytes())?;
        (result.status() == pq::TUPLES_OK && result.rows() == 1 && !result.is_null(0, 0))
            .then(|| result.value(0, 0).to_vec())
    }
}

fn sqlstate_is(result: Option<&pq::QueryResult>, state: &str) -> bool {
    super::sqlstate(result).is_some_and(|s| s == state)
}

fn double(text: &[u8]) -> f64 {
    String::from_utf8_lossy(text).parse().unwrap_or(0.0)
}

impl Statement for PgsqlStatement {
    fn register(&self, _interp: &Interp, param: &mut Param) -> Op<()> {
        if !matches!(self.way, Way::Prepared { .. } | Way::Parameters) {
            if param.base_kind() == pdo::PARAM_BOOL {
                let text = if convert::to_bool(&param.value.borrow()) { "t" } else { "f" };
                param.kind = pdo::PARAM_STR;
                param.value = Value::str(text).cell();
            }
            return Ok(());
        }
        match &param.name {
            Some(name) if name.first() == Some(&b'$') => {
                param.number = convert::to_int(&Value::str(name[1..].to_vec())) - 1;
            }
            Some(name) => match self.names.iter().position(|n| n == name) {
                Some(index) => param.number = index as i64,
                None => return Err(Fail::Pdo("HY093", String::from_utf8_lossy(name).into_owned())),
            },
            None => {}
        }
        if !self.names.is_empty() && !usize::try_from(param.number).is_ok_and(|n| n < self.names.len()) {
            return Err(refused("parameter was not defined"));
        }
        Ok(())
    }

    fn bind(&self, interp: &Interp, param: &mut Param) -> Op<()> {
        let mut value = param.value.borrow().clone();
        let mut large_object = None;
        if let Value::Resource(resource) = &value {
            let streams = self.server.lobs.borrow();
            large_object =
                streams.iter().find(|s| std::ptr::eq(s.0.as_ptr(), Rc::as_ptr(resource))).map(|s| s.1);
        }
        if param.base_kind() == pdo::PARAM_LOB && large_object.is_none() && matches!(value, Value::Resource(_)) {
            value = interp.call_value(&Value::str("stream_get_contents"), vec![value])?;
            // Only the values sent apart take the place of the stream.
            if matches!(self.way, Way::Prepared { .. } | Way::Parameters) {
                let old = param.value.replace(value.clone());
                drop(old);
            }
        }
        let bound =
            Bound { number: param.number, name: param.name.clone(), kind: param.kind, value, large_object };
        self.bound.borrow_mut().push(bound);
        Ok(())
    }

    fn execute(&self, interp: &Interp) -> Op<()> {
        // Taken now: making text of a value may run PHP code that executes
        // again, with values of its own.
        let bound = self.bound.take();
        let server = &self.server;
        // Rows that arrive one by one need the connection for themselves.
        if self.lazy {
            if server.running.get() != 0 {
                server.drain();
            }
            let last = server.last.take();
            if let Some(last) = last {
                last.release(server);
            }
        }
        self.finish();
        let in_transaction = server.in_transaction();
        let outcome = self.send(interp, &bound);
        let prepared = match &self.way {
            Way::Prepared { name, done } => Some((name.clone(), Rc::downgrade(done))),
            _ => None,
        };
        *server.last.borrow_mut() = Some(Held { rows: Rc::downgrade(&self.rows), prepared });
        let result = outcome?;
        server.notices(interp)?;
        let result = match result {
            Some(result) if usable(result.status()) => result,
            refused => {
                let fail = server.failed_result(refused.as_ref());
                drop(refused);
                server.drain();
                return Err(fail);
            }
        };
        server.transaction_over(interp, in_transaction)?;
        let count = match result.status() {
            pq::COMMAND_OK => result.command_tuples(),
            _ => i64::from(result.rows()),
        };
        *self.rows.borrow_mut() = Rows { result: Some(result), next: 0, count };
        Ok(())
    }

    fn sent_query(&self) -> Option<Vec<u8>> {
        match self.way {
            Way::Emulated => Some(self.sent.borrow().clone().unwrap_or_else(|| self.query.clone())),
            _ => None,
        }
    }

    fn fetch(&self, interp: &Interp, orientation: i64, offset: i64) -> Op<bool> {
        if let Way::Cursor { name, .. } = &self.way {
            let how = match orientation {
                0 => "NEXT".to_string(),
                1 => "BACKWARD".to_string(),
                2 => "FIRST".to_string(),
                3 => "LAST".to_string(),
                4 => format!("ABSOLUTE {offset}"),
                5 => format!("RELATIVE {offset}"),
                _ => return Ok(false),
            };
            let result = self.command(interp, &format!("FETCH {how} FROM {name}"))?;
            let found = result.rows() > 0;
            let mut rows = self.rows.borrow_mut();
            rows.next = 1;
            rows.result = Some(result);
            return Ok(found);
        }
        let mut rows = self.rows.borrow_mut();
        // Another statement ran on the connection while rows were arriving.
        if self.lazy && self.server.running.get() != self.serial && rows.result.is_none() {
            return Ok(false);
        }
        let used = rows.result.as_ref().is_some_and(|r| rows.next >= r.rows());
        if used && self.server.running.get() == self.serial {
            let next = self.server.pq.get_result();
            self.server.notices(interp)?;
            let Some(next) = next else {
                self.server.running.set(0);
                *rows = Rows::default();
                return Ok(false);
            };
            if !usable(next.status()) {
                return Err(self.server.failed_result(Some(&next)));
            }
            rows.count = i64::from(next.rows());
            rows.next = 0;
            if next.rows() == 0 {
                while self.server.pq.get_result().is_some() {}
                self.server.running.set(0);
            }
            rows.result = Some(next);
        }
        if rows.result.as_ref().is_some_and(|r| rows.next < r.rows()) {
            rows.next += 1;
            return Ok(true);
        }
        Ok(false)
    }

    fn column_count(&self) -> usize {
        self.rows.borrow().result.as_ref().map_or(0, |r| r.columns() as usize)
    }

    fn column_name(&self, index: usize) -> Vec<u8> {
        self.rows.borrow().result.as_ref().map_or_else(Vec::new, |r| r.column_name(index as i32))
    }

    fn column(&self, interp: &Interp, index: usize) -> Op<Value> {
        let rows = self.rows.borrow();
        let Some(result) = &rows.result else {
            return Ok(Value::Null);
        };
        let (row, column) = (rows.next - 1, index as i32);
        if result.is_null(row, column) {
            return Ok(Value::Null);
        }
        let text = result.value(row, column);
        Ok(match result.column_type(column) {
            BOOL => Value::Bool(text.first() == Some(&b't')),
            INT2 | INT4 | INT8 | OID => Value::Int(convert::to_int(&Value::str(text.to_vec()))),
            FLOAT4 | FLOAT8 => Value::Float(match text {
                b"Infinity" => f64::INFINITY,
                b"-Infinity" => f64::NEG_INFINITY,
                b"NaN" => f64::NAN,
                _ => double(text),
            }),
            BYTEA => match pq::unescape_bytea(text) {
                Some(bytes) => memory_stream(interp, bytes),
                None => Value::Bool(false),
            },
            _ => Value::str(text.to_vec()),
        })
    }

    fn large_column(&self, interp: &Interp, index: usize) -> Op<Option<Value>> {
        let oid = {
            let rows = self.rows.borrow();
            let Some(result) = &rows.result else {
                return Ok(None);
            };
            let (row, column) = (rows.next - 1, index as i32);
            if result.column_type(column) != OID || result.is_null(row, column) {
                return Ok(None);
            }
            convert::to_int(&Value::str(result.value(row, column).to_vec())) as u32
        };
        Ok(Some(read_large_object(interp, &self.server, oid).unwrap_or(Value::Bool(false))))
    }

    fn row_count(&self) -> i64 {
        self.rows.borrow().count
    }

    fn column_size(&self, index: usize) -> (i64, i64) {
        let rows = self.rows.borrow();
        rows.result.as_ref().map_or((-1, 0), |r| {
            (i64::from(r.column_size(index as i32)), i64::from(r.column_modifier(index as i32)))
        })
    }

    fn column_meta(&self, _interp: &Interp, index: usize) -> Op<Option<Array>> {
        let (oid, table) = {
            let rows = self.rows.borrow();
            match &rows.result {
                Some(r) if (index as i32) < r.columns() => {
                    (r.column_type(index as i32), r.column_table(index as i32))
                }
                _ => return Ok(None),
            }
        };
        let mut meta = Array::new();
        meta.set_str("pgsql:oid", i64::from(oid));
        meta.set_str("pgsql:table_oid", i64::from(table));
        if let Some(name) = self.first_value(&format!("SELECT RELNAME FROM PG_CLASS WHERE OID={table}")) {
            meta.set_str("table", Value::str(name));
        }
        if let Some(name) = self.type_name(oid) {
            meta.set_str("native_type", Value::str(name));
        }
        let kind = match oid {
            BOOL => pdo::PARAM_BOOL,
            INT2 | INT4 | INT8 => pdo::PARAM_INT,
            OID | BYTEA => pdo::PARAM_LOB,
            _ => pdo::PARAM_STR,
        };
        meta.set_str("pdo_type", kind);
        Ok(Some(meta))
    }

    fn attribute(&self, _interp: &Interp, attribute: i64) -> Op<Option<Value>> {
        Ok(match attribute {
            ATTR_CHUNK_SIZE if pq::has_chunked_rows() => Some(Value::Int(self.chunk_size)),
            ATTR_RESULT_MEMORY_SIZE => match &self.rows.borrow().result {
                Some(result) => Some(Value::Int(result.memory_size() as i64)),
                None => {
                    let name = match &self.way {
                        Way::Prepared { name, .. } => String::from_utf8_lossy(name).into_owned(),
                        _ => "(null)".to_string(),
                    };
                    return Err(Fail::Pdo("HY000", format!("statement '{name}' has not been executed yet")));
                }
            },
            _ => None,
        })
    }

    fn set_attribute(&self, _interp: &Interp, _attribute: i64, _value: &Value) -> Op<bool> {
        Ok(false)
    }

    fn next_rowset(&self, _interp: &Interp) -> Op<Option<bool>> {
        Ok(None)
    }

    fn close_cursor(&self, _interp: &Interp) -> Op<()> {
        Ok(())
    }
}

impl Drop for PgsqlStatement {
    fn drop(&mut self) {
        self.finish();
        match &self.way {
            Way::Prepared { name, done } if done.get() => {
                self.server.close_statement(name);
            }
            Way::Cursor { name, declared } if declared.get() => {
                self.server.close_cursor_named(name);
            }
            _ => {}
        }
    }
}
