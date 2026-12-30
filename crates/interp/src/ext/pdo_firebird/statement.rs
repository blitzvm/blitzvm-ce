//! A statement of the Firebird driver: its handle with the descriptors of its
//! parameters and columns.
//
// A port of `ext/pdo_firebird/firebird_statement.c` and of the statement parts of
// `firebird_driver.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Author: Ard Biesheuvel.

use super::{fb, Server};
use crate::ext::pdo::{self, Fail, Op, Param, Statement};
use crate::interp::Interp;
use blitz_runtime::numeric::{self, Number};
use blitz_runtime::{convert, float, Array, Value};
use std::cell::RefCell;
use std::rc::Rc;

const ATTR_CURSOR_NAME: i64 = 9;
/// The room for a cursor's name, with its NUL.
const CURSOR_NAME_SIZE: usize = 32;

struct State {
    handle: fb::Statement,
    input: fb::Sqlda,
    output: fb::Sqlda,
    cursor_name: Vec<u8>,
    cursor_open: bool,
    /// Whether the last row has been read.
    exhausted: bool,
    executed: bool,
    rows: i64,
}

pub struct FirebirdStatement {
    state: RefCell<State>,
    /// The named parameters that were rewritten, with their positions.
    names: Vec<(Vec<u8>, usize)>,
    kind: u8,
    /// Dropped after the handle above, which belongs to it.
    server: Rc<Server>,
}

/// The types the values of the newer types are asked for in: text.
fn coerce_output(output: &mut fb::Sqlda) {
    for index in 0..output.len() {
        match output.kind(index) {
            fb::SQL_INT128 => {
                output.coerce(index, fb::SQL_VARYING, Some(46));
                output.set_scale(index, 0);
            }
            fb::SQL_DEC16 => output.coerce(index, fb::SQL_VARYING, Some(24)),
            fb::SQL_DEC34 => output.coerce(index, fb::SQL_VARYING, Some(43)),
            // Values with a time zone can be taken apart only through the
            // library's C++ interface: the server words them, as for the
            // client libraries before 4.0.
            fb::SQL_TIMESTAMP_TZ => output.coerce(index, fb::SQL_VARYING, Some(58)),
            fb::SQL_TIME_TZ => output.coerce(index, fb::SQL_VARYING, Some(46)),
            fb::SQL_TEXT => output.coerce(index, fb::SQL_VARYING, None),
            _ => {}
        }
    }
}

fn refused(detail: &str) -> Fail {
    Fail::Pdo("HY093", detail.to_string())
}

/// A whole number with `scale` digits after its point.
fn scaled(n: i64, scale: u32) -> String {
    let factor = 10u64.pow(scale);
    let sign = if n < 0 { "-" } else { "" };
    let (whole, fraction) = (n.unsigned_abs() / factor, n.unsigned_abs() % factor);
    format!("{sign}{whole}.{fraction:0width$}", width = scale as usize)
}

fn bytes<const N: usize>(data: &[u8]) -> [u8; N] {
    let mut out = [0; N];
    let length = N.min(data.len());
    out[..length].copy_from_slice(&data[..length]);
    out
}

impl FirebirdStatement {
    pub fn prepare(server: Rc<Server>, sql: &[u8]) -> Op<FirebirdStatement> {
        let (mut handle, mut output, names) = server.prepare(sql)?;
        let kind = handle.statement_type().map_err(|error| server.failed(error))?;
        let count = output.described();
        if count > 0 {
            output = handle.describe(count).map_err(|error| server.failed(error))?;
        }
        coerce_output(&mut output);
        let mut input = handle.describe_parameters().map_err(|error| server.failed(error))?;
        for index in 0..input.len() {
            input.allow_null(index);
        }
        let state = State {
            handle,
            input,
            output,
            cursor_name: Vec::new(),
            cursor_open: false,
            exhausted: false,
            executed: false,
            rows: 0,
        };
        Ok(FirebirdStatement { state: RefCell::new(state), names, kind, server })
    }

    /// Gives the parameter at `index` its value.
    fn set_parameter(&self, interp: &Interp, index: usize, value: &Value) -> Op<()> {
        let (kind, nullable) = {
            let state = self.state.borrow();
            (state.input.kind(index), state.input.nullable(index))
        };
        let required = || Fail::Pdo("HY105", "Parameter requires non-null value".into());
        let unsupported = || Fail::Pdo("HY105", "Binding arrays/objects is not supported".into());
        match kind {
            fb::SQL_ARRAY => return Err(Fail::Pdo("HY000", "Cannot bind to array field".into())),
            fb::SQL_BLOB => {
                if value.is_null() {
                    if !nullable {
                        return Err(required());
                    }
                    self.state.borrow_mut().input.set_null(index);
                    return Ok(());
                }
                let data = interp.to_string(value)?;
                let id = self.server.database.write_blob(&data).map_err(|error| self.server.failed(error))?;
                self.state.borrow_mut().input.set_value(index, &id);
                return Ok(());
            }
            fb::SQL_BOOLEAN => {
                let truth = match value {
                    Value::Null => {
                        self.state.borrow_mut().input.set_null(index);
                        return Ok(());
                    }
                    Value::Bool(_) | Value::Int(_) | Value::Float(_) => convert::to_bool(value),
                    Value::String(text) if text.is_empty() => false,
                    Value::String(text) => {
                        let begins = |word: &[u8]| {
                            text.get(..word.len()).is_some_and(|start| start.eq_ignore_ascii_case(word))
                        };
                        match numeric::parse(text) {
                            Some(Number::Int(n)) => n != 0,
                            Some(Number::Float(n)) => n != 0.0,
                            None if begins(b"true") => true,
                            None if begins(b"false") => false,
                            None => return Err(Fail::Pdo("HY105", "Cannot convert string to boolean".into())),
                        }
                    }
                    _ => return Err(unsupported()),
                };
                self.state.borrow_mut().input.set_value(index, &[u8::from(truth)]);
                return Ok(());
            }
            _ => {}
        }
        let input = &mut self.state.borrow_mut().input;
        match value {
            Value::Int(n) => input.set_typed(index, fb::SQL_INT64, &n.to_ne_bytes()),
            Value::Float(n) => input.set_typed(index, fb::SQL_DOUBLE, &n.to_ne_bytes()),
            Value::String(text) => {
                // For these types an empty string stands for NULL.
                let numeric = matches!(
                    kind,
                    fb::SQL_SHORT
                        | fb::SQL_LONG
                        | fb::SQL_INT64
                        | fb::SQL_FLOAT
                        | fb::SQL_DOUBLE
                        | fb::SQL_TIMESTAMP
                        | fb::SQL_TYPE_DATE
                        | fb::SQL_TYPE_TIME
                        | fb::SQL_INT128
                        | fb::SQL_DEC16
                        | fb::SQL_DEC34
                        | fb::SQL_TIMESTAMP_TZ
                        | fb::SQL_TIME_TZ
                );
                if !(numeric && text.is_empty()) {
                    input.set_typed(index, fb::SQL_TEXT, text);
                } else if nullable {
                    input.set_null(index);
                } else {
                    return Err(required());
                }
            }
            Value::Null if nullable => input.set_null(index),
            Value::Null => return Err(required()),
            _ => return Err(unsupported()),
        }
        Ok(())
    }
}

impl Statement for FirebirdStatement {
    fn register(&self, _interp: &Interp, param: &mut Param) -> Op<()> {
        let state = self.state.borrow();
        let input = &state.input;
        if input.is_empty() || usize::try_from(param.number).is_ok_and(|n| n >= input.len()) {
            return Err(refused("Invalid parameter index"));
        }
        let Some(name) = param.name.as_deref().filter(|_| param.number == -1) else {
            return Ok(());
        };
        if let Some(&(_, position)) = self.names.iter().rev().find(|(known, _)| known == name) {
            param.number = position as i64;
        } else {
            // Or by what the server calls the parameter.
            let matches = |known: &[u8]| {
                let length = name.len().min(known.len());
                length > 0 && name[..length].eq_ignore_ascii_case(&known[..length])
            };
            let found =
                (0..input.len()).find(|&i| matches(input.alias_name(i)) || matches(input.column_name(i)));
            match found {
                Some(position) => param.number = position as i64,
                None => return Err(refused("Invalid parameter name")),
            }
        }
        if usize::try_from(param.number).is_ok_and(|n| n >= input.len()) {
            return Err(refused("Invalid parameter index"));
        }
        Ok(())
    }

    fn bind(&self, interp: &Interp, param: &mut Param) -> Op<()> {
        let count = self.state.borrow().input.len();
        let Some(index) = usize::try_from(param.number).ok().filter(|&n| n < count) else {
            return Err(refused("Invalid parameter index"));
        };
        let mut value = param.value.borrow().clone();
        if matches!(value, Value::Resource(_)) {
            // The stream's contents take its place.
            value = interp.call_value(&Value::str("stream_get_contents"), vec![value])?;
            let old = param.value.replace(value.clone());
            drop(old);
        }
        self.set_parameter(interp, index, &value)
    }

    fn execute(&self, _interp: &Interp) -> Op<()> {
        let server = &self.server;
        let state = &mut *self.state.borrow_mut();
        let failed = |error| server.failed(error);
        // A named or open cursor is closed first.
        if !state.cursor_name.is_empty() || state.cursor_open {
            state.handle.close_cursor().map_err(failed)?;
        }
        state.cursor_open = false;
        state.output.allocate_output();
        let input = (!state.input.is_empty()).then_some(&mut state.input);
        if self.kind == fb::STMT_EXEC_PROCEDURE {
            state.handle.execute_returning(&server.database, input, &mut state.output).map_err(failed)?;
        } else {
            state.handle.execute(&server.database, input).map_err(failed)?;
        }
        state.rows = 0;
        if matches!(self.kind, fb::STMT_INSERT | fb::STMT_UPDATE | fb::STMT_DELETE | fb::STMT_EXEC_PROCEDURE) {
            match state.handle.affected_rows() {
                Ok(Some(rows)) => state.rows = rows,
                Ok(None) => return Err(Fail::Driver("HY000".into())),
                // PHP runs on without the count.
                Err(_) => {}
            }
        }
        server.autocommit()?;
        state.cursor_name.clear();
        state.cursor_open = !state.output.is_empty() && self.kind != fb::STMT_EXEC_PROCEDURE;
        state.exhausted = state.output.is_empty();
        state.executed = true;
        Ok(())
    }

    fn fetch(&self, _interp: &Interp, _orientation: i64, _offset: i64) -> Op<bool> {
        let state = &mut *self.state.borrow_mut();
        if !state.executed {
            return Err(Fail::Pdo("HY000", "Cannot fetch from a closed cursor".into()));
        }
        if state.exhausted {
            return Ok(false);
        }
        if self.kind == fb::STMT_EXEC_PROCEDURE {
            state.rows = 1;
            state.exhausted = true;
            return Ok(true);
        }
        match state.handle.fetch(&mut state.output) {
            Ok(true) => {
                state.rows += 1;
                Ok(true)
            }
            Ok(false) => {
                state.exhausted = true;
                Ok(false)
            }
            Err(error) => {
                state.exhausted = true;
                Err(self.server.failed(error))
            }
        }
    }

    fn column_count(&self) -> usize {
        self.state.borrow().output.len()
    }

    fn column_name(&self, index: usize) -> Vec<u8> {
        let state = self.state.borrow();
        let output = &state.output;
        if index >= output.len() {
            return Vec::new();
        }
        let (table, alias) = (output.relation_name(index), output.alias_name(index));
        if self.server.fetch_table_names.get() && !table.is_empty() {
            [table, b".", alias].concat()
        } else {
            alias.to_vec()
        }
    }

    fn column(&self, _interp: &Interp, index: usize) -> Op<Value> {
        let state = self.state.borrow();
        let output = &state.output;
        if index >= output.len() || !state.executed || output.data(index).is_empty() || output.is_null(index) {
            return Ok(Value::Null);
        }
        let (kind, data) = (output.kind(index), output.data(index));
        let text = |value: Vec<u8>| Value::str(value);
        let whole = || match kind {
            fb::SQL_SHORT => Some(i64::from(i16::from_ne_bytes(bytes(data)))),
            fb::SQL_LONG => Some(i64::from(i32::from_ne_bytes(bytes(data)))),
            fb::SQL_INT64 => Some(i64::from_ne_bytes(bytes(data))),
            _ => None,
        };
        let scale = i32::from(output.scale(index));
        if scale < 0 {
            let places = scale.unsigned_abs().min(18);
            if kind == fb::SQL_DOUBLE {
                let number = f64::from_ne_bytes(bytes(data));
                return Ok(Value::from(format!("{number:.*}", places as usize).as_str()));
            }
            if let Some(n) = whole() {
                return Ok(Value::from(scaled(n, places).as_str()));
            }
        }
        if let Some(n) = whole() {
            return Ok(Value::Int(n));
        }
        let moment = |moment: fb::Moment, format: &RefCell<Vec<u8>>| {
            text(fb::format_moment(moment, data, &format.borrow()))
        };
        Ok(match kind {
            fb::SQL_VARYING => {
                let length = usize::from(u16::from_ne_bytes(bytes(data)));
                text(data.get(2..).unwrap_or_default().iter().take(length).copied().collect())
            }
            fb::SQL_TEXT => text(data.iter().take(usize::from(output.length(index) as u16)).copied().collect()),
            fb::SQL_FLOAT => {
                let number = f64::from(f32::from_ne_bytes(bytes(data)));
                Value::from(float::format(number, 8, false).as_str())
            }
            fb::SQL_DOUBLE => {
                Value::from(float::format(f64::from_ne_bytes(bytes(data)), 16, false).as_str())
            }
            fb::SQL_BOOLEAN => Value::Bool(data[0] != 0),
            fb::SQL_TYPE_DATE => moment(fb::Moment::Date, &self.server.date_format),
            fb::SQL_TYPE_TIME => moment(fb::Moment::Time, &self.server.time_format),
            fb::SQL_TIMESTAMP => moment(fb::Moment::Timestamp, &self.server.timestamp_format),
            fb::SQL_BLOB => {
                let blob = self.server.database.read_blob(bytes(data));
                text(blob.map_err(|error| self.server.failed(error))?)
            }
            _ => Value::Null,
        })
    }

    fn row_count(&self) -> i64 {
        self.state.borrow().rows
    }

    fn column_size(&self, index: usize) -> (i64, i64) {
        let state = self.state.borrow();
        let output = &state.output;
        if index >= output.len() {
            return (-1, 0);
        }
        (i64::from(output.length(index)), -i64::from(output.scale(index)))
    }

    fn column_meta(&self, _interp: &Interp, index: usize) -> Op<Option<Array>> {
        let state = self.state.borrow();
        let output = &state.output;
        let mut meta = Array::new();
        if index < output.len() {
            let kind = match output.kind(index) {
                _ if output.scale(index) < 0 => pdo::PARAM_STR,
                fb::SQL_SHORT | fb::SQL_LONG | fb::SQL_INT64 => pdo::PARAM_INT,
                fb::SQL_BOOLEAN => pdo::PARAM_BOOL,
                _ => pdo::PARAM_STR,
            };
            meta.set_str("pdo_type", kind);
        }
        Ok(Some(meta))
    }

    fn attribute(&self, _interp: &Interp, attribute: i64) -> Op<Option<Value>> {
        if attribute != ATTR_CURSOR_NAME {
            return Ok(None);
        }
        let name = &self.state.borrow().cursor_name;
        Ok(Some(if name.is_empty() { Value::Null } else { Value::str(name.clone()) }))
    }

    fn set_attribute(&self, interp: &Interp, attribute: i64, value: &Value) -> Op<bool> {
        if attribute != ATTR_CURSOR_NAME {
            return Ok(false);
        }
        let name = interp.to_string(value)?.to_vec();
        if name.len() >= CURSOR_NAME_SIZE {
            let message = format!("Cursor name must not be longer than {} bytes", CURSOR_NAME_SIZE - 1);
            return Err(Fail::Raised(interp.value_error(message)));
        }
        let state = &mut *self.state.borrow_mut();
        state.handle.set_cursor_name(&name).map_err(|error| self.server.failed(error))?;
        state.cursor_name = name;
        Ok(true)
    }

    fn next_rowset(&self, _interp: &Interp) -> Op<Option<bool>> {
        Ok(None)
    }

    fn close_cursor(&self, _interp: &Interp) -> Op<()> {
        let state = &mut *self.state.borrow_mut();
        if !state.cursor_name.is_empty() || state.cursor_open {
            state.handle.close_cursor().map_err(|error| self.server.failed(error))?;
        }
        state.cursor_name.clear();
        state.cursor_open = false;
        state.executed = false;
        Ok(())
    }
}
