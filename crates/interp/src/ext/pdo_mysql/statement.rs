//! A MySQL statement: put together here and sent as text (emulated prepares,
//! the default), or prepared by the server.
//
// A close port of `ext/pdo_mysql/mysql_statement.c` and of the parts of
// `ext/pdo/pdo_sql_parser.re` that fill in a statement, php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: George Schlossnagle, Wez Furlong, Johannes
// Schlüter.

use super::Server;
use crate::ext::mysqlnd::{self, codec, types, Column, Parameter, Reply};
use crate::ext::pdo::sql_parser::{self, Parsed};
use crate::ext::pdo::{self, Fail, Op, Param, Statement};
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// The most the server accepts as the name of a command it cannot prepare.
const UNSUPPORTED_PREPARE: u32 = 1295;

/// A parameter as it was when the statement was last executed.
struct Bound {
    number: i64,
    name: Option<Vec<u8>>,
    kind: i64,
    value: Value,
}

#[derive(Default)]
struct Outcome {
    columns: Vec<Column>,
    rows: std::vec::IntoIter<Vec<Value>>,
    row: Vec<Value>,
    row_count: i64,
    /// The error the server sent after the rows of an unbuffered statement.
    row_error: Option<mysqlnd::Error>,
}

pub struct MysqlStatement {
    server: Rc<Server>,
    /// Tells this statement from the others of the connection.
    serial: u64,
    query: Vec<u8>,
    parsed: Parsed,
    /// Why the placeholders cannot be filled in, told at execution.
    unusable: Option<&'static str>,
    /// Set if the server prepared the statement.
    prepared: Option<mysqlnd::Statement>,
    bound: RefCell<Vec<Bound>>,
    sent: RefCell<Option<Vec<u8>>>,
    outcome: RefCell<Outcome>,
}

fn refused(detail: &str) -> Fail {
    Fail::Pdo("HY093", detail.to_string())
}

impl MysqlStatement {
    pub fn prepare(_interp: &Interp, server: Rc<Server>, sql: &[u8]) -> Op<MysqlStatement> {
        let (parsed, unusable) = match sql_parser::mysql_placeholders(sql) {
            Ok(parsed) => (parsed, None),
            Err(detail) => (Parsed { placeholders: Vec::new(), named: false }, Some(detail)),
        };
        let serial = server.statements.get() + 1;
        server.statements.set(serial);
        let mut statement = MysqlStatement {
            server,
            serial,
            query: sql.to_vec(),
            parsed,
            unusable,
            prepared: None,
            bound: RefCell::default(),
            sent: RefCell::new(None),
            outcome: RefCell::default(),
        };
        if statement.server.emulate.get() {
            return Ok(statement);
        }
        if let Some(detail) = unusable {
            return Err(refused(detail));
        }
        // The server only knows `?`.
        let marks = vec![b"?".to_vec(); statement.parsed.placeholders.len()];
        let rewritten = sql_parser::replace(sql, &statement.parsed.placeholders, &marks);
        let prepared = statement.server.client.borrow_mut().prepare(&rewritten);
        match prepared {
            Ok(prepared) => statement.prepared = Some(prepared),
            Err(error) if error.code == UNSUPPORTED_PREPARE => {}
            Err(error) => return Err(statement.server.failed(error)),
        }
        Ok(statement)
    }

    /// The name of the placeholder at a position.
    fn name_at(&self, position: usize) -> &[u8] {
        let placeholder = &self.parsed.placeholders[position];
        &self.query[placeholder.start..placeholder.end]
    }

    /// What was bound for the placeholder at a position.
    fn value_at<'a>(&self, bound: &'a [Bound], position: usize) -> Option<&'a Bound> {
        if self.parsed.named {
            let name = self.name_at(position);
            bound.iter().find(|b| b.name.as_deref() == Some(name))
        } else {
            bound.iter().find(|b| b.number == position as i64)
        }
    }

    /// The statement with the values written into it.
    fn emulated_query(&self, interp: &Interp, bound: &[Bound]) -> Op<Vec<u8>> {
        if let Some(detail) = self.unusable {
            return Err(refused(detail));
        }
        let placeholders = &self.parsed.placeholders;
        if bound.is_empty() {
            return Ok(self.query.clone());
        }
        let used_twice = self.parsed.named
            && placeholders.len() > bound.len()
            && (0..placeholders.len()).all(|i| self.value_at(&bound, i).is_some());
        if placeholders.len() != bound.len() && !used_twice {
            return Err(refused("number of bound variables does not match number of tokens"));
        }
        let mut values = Vec::new();
        for position in 0..placeholders.len() {
            let Some(parameter) = self.value_at(&bound, position) else {
                return Err(refused("parameter was not defined"));
            };
            let kind = parameter.kind & 0xFFFF;
            let value = &parameter.value;
            values.push(match kind {
                _ if value.is_null() => b"NULL".to_vec(),
                pdo::PARAM_BOOL => vec![b'0' + u8::from(convert::to_bool(value))],
                pdo::PARAM_INT => convert::to_int(value).to_string().into_bytes(),
                pdo::PARAM_NULL => b"NULL".to_vec(),
                _ => {
                    let text = interp.to_string(value)?;
                    self.server.literal(&text, parameter.kind)
                }
            });
        }
        Ok(sql_parser::replace(&self.query, placeholders, &values))
    }

    /// The values of a prepared statement's parameters, in order.
    fn parameters(&self, interp: &Interp, bound: &[Bound], count: usize) -> Op<Vec<Parameter>> {
        // Too few, which a name used twice also makes: the state alone.
        if bound.len() < count {
            self.server.last_error.replace(None);
            return Err(Fail::Driver("HY093".into()));
        }
        let mut parameters = Vec::new();
        for position in 0..count {
            let Some(parameter) = self.value_at(&bound, position) else {
                return Err(refused("parameter was not defined"));
            };
            let value = &parameter.value;
            parameters.push(match value {
                _ if parameter.kind & 0xFFFF == pdo::PARAM_NULL => Parameter::Null,
                Value::Null => Parameter::Null,
                Value::Bool(b) => Parameter::Int(i64::from(*b)),
                Value::Int(i) => Parameter::Int(*i),
                Value::Float(f) => Parameter::Double(*f),
                other => Parameter::Bytes(interp.to_string(other)?.to_vec()),
            });
        }
        Ok(parameters)
    }

    /// Unbuffered rows keep the connection busy until they are fetched.
    fn hold(&self) {
        if !self.server.buffered.get() && !self.outcome.borrow().columns.is_empty() {
            self.server.unread.set(self.serial);
            self.outcome.borrow_mut().row_count = 0;
        }
    }

    fn release(&self) {
        if self.server.unread.get() == self.serial {
            self.server.unread.set(0);
        }
    }

    /// Takes a result as the current one.
    fn keep(&self, reply: Reply) {
        let mut outcome = self.outcome.borrow_mut();
        *outcome = match reply {
            Reply::Ok { affected } => Outcome { row_count: affected as i64, ..Outcome::default() },
            Reply::Rows { columns, rows } => {
                let row_count = rows.len() as i64;
                Outcome { columns, row_count, rows: rows.into_iter(), ..Outcome::default() }
            }
        };
    }
}

fn type_name(kind: u8) -> Option<&'static str> {
    Some(match kind {
        types::DECIMAL => "DECIMAL",
        types::TINY => "TINY",
        types::SHORT => "SHORT",
        types::LONG => "LONG",
        types::FLOAT => "FLOAT",
        types::DOUBLE => "DOUBLE",
        types::NULL => "NULL",
        types::TIMESTAMP => "TIMESTAMP",
        types::LONGLONG => "LONGLONG",
        types::INT24 => "INT24",
        types::DATE => "DATE",
        types::TIME => "TIME",
        types::DATETIME => "DATETIME",
        types::YEAR => "YEAR",
        types::NEWDATE => "NEWDATE",
        types::BIT => "BIT",
        types::VECTOR => "VECTOR",
        types::JSON => "JSON",
        types::NEWDECIMAL => "NEWDECIMAL",
        types::ENUM => "ENUM",
        types::SET => "SET",
        types::TINY_BLOB => "TINY_BLOB",
        types::MEDIUM_BLOB => "MEDIUM_BLOB",
        types::LONG_BLOB => "LONG_BLOB",
        types::BLOB => "BLOB",
        types::VAR_STRING => "VAR_STRING",
        types::STRING => "STRING",
        types::GEOMETRY => "GEOMETRY",
        _ => return None,
    })
}

impl Statement for MysqlStatement {
    fn bind(&self, interp: &Interp, param: &mut Param) -> Op<()> {
        // A prepared statement takes no parameters it has no place for.
        if let Some(prepared) = &self.prepared
            && !self.parsed.named
            && !(0..prepared.parameters as i64).contains(&param.number)
        {
            self.server.last_error.replace(None);
            return Err(Fail::Driver("HY093".into()));
        }
        // A name the text has no place for.
        if self.prepared.is_some()
            && self.parsed.named
            && param.name.as_deref().is_some_and(|name| (0..self.parsed.placeholders.len()).all(|i| self.name_at(i) != name))
        {
            return Err(refused("parameter was not defined"));
        }
        let mut value = param.value.borrow().clone();
        if param.base_kind() == pdo::PARAM_LOB && matches!(value, Value::Resource(_)) {
            value = interp.call_value(&Value::str("stream_get_contents"), vec![value])?;
            let old = param.value.replace(value.clone());
            drop(old);
        }
        let mut bound = self.bound.borrow_mut();
        let bound_as = Bound { number: param.number, name: param.name.clone(), kind: param.kind, value };
        bound.push(bound_as);
        Ok(())
    }

    fn execute(&self, interp: &Interp) -> Op<()> {
        // Taken now: making text of a value may run PHP code that executes
        // again, with values of its own.
        let bound = self.bound.take();
        self.release();
        self.server.available(self.serial)?;
        let outcome: Op<Reply> = (|| {
            Ok(match &self.prepared {
                Some(prepared) => {
                    let parameters = self.parameters(interp, &bound, prepared.parameters)?;
                    let reply = {
                        let mut client = self.server.client.borrow_mut();
                        // Unbuffered rows, and with them an error among them,
                        // come when they are fetched.
                        client.defer_row_errors = !self.server.buffered.get();
                        let reply = client.execute(prepared, &parameters);
                        client.defer_row_errors = false;
                        reply
                    };
                    self.server.done(reply)?
                }
                None => {
                    let sql = self.emulated_query(interp, &bound)?;
                    *self.sent.borrow_mut() = Some(sql.clone());
                    let reply = self.server.client.borrow_mut().query(&sql);
                    self.server.done(reply)?
                }
            })
        })();
        self.keep(outcome?);
        self.outcome.borrow_mut().row_error = self.server.client.borrow_mut().take_row_error();
        self.server.pending.set(self.serial);
        self.hold();
        Ok(())
    }

    fn sent_query(&self) -> Option<Vec<u8>> {
        match self.prepared {
            Some(_) => None,
            None => Some(self.sent.borrow().clone().unwrap_or_else(|| self.query.clone())),
        }
    }

    fn fetch(&self, _interp: &Interp, _orientation: i64, _offset: i64) -> Op<bool> {
        let mut outcome = self.outcome.borrow_mut();
        match outcome.rows.next() {
            Some(row) => {
                outcome.row = row;
                Ok(true)
            }
            None => {
                self.release();
                match outcome.row_error.take() {
                    Some(error) => Err(self.server.failed(error)),
                    None => Ok(false),
                }
            }
        }
    }

    fn column_count(&self) -> usize {
        self.outcome.borrow().columns.len()
    }

    fn column_name(&self, index: usize) -> Vec<u8> {
        let outcome = self.outcome.borrow();
        let Some(column) = outcome.columns.get(index) else {
            return Vec::new();
        };
        if self.server.table_names.get() {
            [&column.table[..], b".", &column.name].concat()
        } else {
            column.name.clone()
        }
    }

    fn column(&self, _interp: &Interp, index: usize) -> Op<Value> {
        let outcome = self.outcome.borrow();
        let (Some(value), Some(column)) = (outcome.row.get(index), outcome.columns.get(index)) else {
            return Ok(Value::Null);
        };
        let value = value.clone();
        if self.prepared.is_some() {
            return Ok(value);
        }
        Ok(match &value {
            Value::String(bytes) if column.kind == types::BIT => codec::bit(bytes),
            _ if self.server.stringify.get() => value,
            _ => codec::native(value, column),
        })
    }

    fn row_count(&self) -> i64 {
        self.outcome.borrow().row_count
    }

    fn column_size(&self, index: usize) -> (i64, i64) {
        let outcome = self.outcome.borrow();
        outcome.columns.get(index).map_or((-1, 0), |c| (i64::from(c.length), i64::from(c.decimals)))
    }

    fn column_meta(&self, _interp: &Interp, index: usize) -> Op<Option<Array>> {
        let outcome = self.outcome.borrow();
        let Some(column) = outcome.columns.get(index) else {
            return Ok(None);
        };
        let mut meta = Array::new();
        let mut flags = Array::new();
        for (bit, name) in
            [(1, "not_null"), (2, "primary_key"), (8, "multiple_key"), (4, "unique_key"), (16, "blob")]
        {
            if column.flags & bit != 0 {
                flags.push(Value::from(name));
            }
        }
        if let Some(name) = type_name(column.kind) {
            meta.set_str("native_type", Value::from(name));
        }
        let integer = matches!(
            column.kind,
            types::BIT | types::YEAR | types::TINY | types::SHORT | types::INT24 | types::LONG | types::LONGLONG
        );
        meta.set_str("pdo_type", if integer { pdo::PARAM_INT } else { pdo::PARAM_STR });
        meta.set_str("flags", Value::array(flags));
        meta.set_str("table", Value::str(column.table.clone()));
        Ok(Some(meta))
    }

    fn attribute(&self, _interp: &Interp, _attribute: i64) -> Op<Option<Value>> {
        Ok(None)
    }

    fn set_attribute(&self, _interp: &Interp, _attribute: i64, _value: &Value) -> Op<bool> {
        Ok(false)
    }

    fn next_rowset(&self, _interp: &Interp) -> Op<Option<bool>> {
        if !self.server.client.borrow().more_results() {
            return Ok(Some(false));
        }
        let reply = self.server.client.borrow_mut().next_result(self.prepared.is_some());
        let reply = self.server.done(reply)?;
        self.keep(reply);
        self.server.pending.set(self.serial);
        Ok(Some(true))
    }

    fn close_cursor(&self, _interp: &Interp) -> Op<()> {
        self.release();
        *self.outcome.borrow_mut() = Outcome::default();
        if self.server.pending.get() != self.serial {
            return Ok(());
        }
        let drained = self.server.client.borrow_mut().drain(self.prepared.is_some());
        self.server.done(drained)
    }
}

impl Drop for MysqlStatement {
    fn drop(&mut self) {
        self.release();
        let Ok(mut client) = self.server.client.try_borrow_mut() else {
            return;
        };
        // Results never asked for would block the next command.
        if self.server.pending.get() == self.serial {
            let _ = client.drain(self.prepared.is_some());
        }
        if let Some(prepared) = &self.prepared {
            client.close(prepared);
        }
    }
}
