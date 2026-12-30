//! A DB-Library statement: the values are written into its text, which is sent
//! as a batch.
//
// A close port of `ext/pdo_dblib/dblib_stmt.c` and of the parts of
// `ext/pdo/pdo_sql_parser.re` that fill in a statement, php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Wez Furlong, Frank M. Kromann, George
// Schlossnagle.

use super::{Error, Server};
use crate::ext::pdo::sql_parser::{self, Parsed};
use crate::ext::pdo::{self, Fail, Op, Param, Statement};
use crate::interp::Interp;
use blitz_dblib::{self as db, types, Data, Process};
use blitz_runtime::{convert, Array, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// A parameter as it was when the statement was last executed.
struct Bound {
    number: i64,
    name: Option<Vec<u8>>,
    kind: i64,
    value: Value,
}

pub struct DblibStatement {
    server: Rc<Server>,
    query: Vec<u8>,
    parsed: Parsed,
    /// Why the placeholders cannot be filled in, told at execution.
    unusable: Option<&'static str>,
    bound: RefCell<Vec<Bound>>,
    sent: RefCell<Option<Vec<u8>>>,
    error: RefCell<Error>,
    columns: Cell<usize>,
    row_count: Cell<i64>,
}

fn refused(detail: &str) -> Fail {
    Fail::Pdo("HY093", detail.to_string())
}

/// The name of a type (`pdo_dblib_get_field_name`).
fn type_name(kind: i32) -> &'static str {
    match kind {
        31 => "nvarchar",
        34 => "image",
        35 => "text",
        36 => "uniqueidentifier",
        37 | 165 => "varbinary",
        38 | 127 => "bigint",
        39 | 167 => "varchar",
        40 => "date",
        41 => "time",
        42 => "datetime2",
        43 => "datetimeoffset",
        45 | 173 => "binary",
        47 | 175 => "char",
        48 => "tinyint",
        50 | 104 => "bit",
        52 => "smallint",
        55 | 106 => "decimal",
        56 => "int",
        58 => "smalldatetime",
        59 => "real",
        60 => "money",
        61 => "datetime",
        62 => "float",
        63 | 108 => "numeric",
        98 => "sql_variant",
        99 => "ntext",
        122 => "smallmoney",
        189 => "timestamp",
        231 => "nvarchar",
        239 => "nchar",
        240 => "geometry",
        241 => "xml",
        _ => "unknown",
    }
}

/// The text of a value the library converts, without the padding
/// (`pdo_dblib_stmt_stringify_col`).
fn stringified(data: &Data<'_>, kind: i32) -> Value {
    let mut capacity = 32 + 2 * data.bytes().len();
    if matches!(kind, types::DATETIME | types::DATETIME4) {
        // The longest date and time FreeTDS writes.
        capacity = capacity.max(63);
    }
    let mut text = data.to_text(kind, capacity).unwrap_or_default();
    while text.last() == Some(&b' ') {
        text.pop();
    }
    Value::str(text)
}

/// The bytes of a number of fixed size.
fn fixed<const N: usize>(data: &Data<'_>) -> [u8; N] {
    data.bytes().first_chunk::<N>().copied().unwrap_or([0; N])
}

impl DblibStatement {
    pub fn new(server: Rc<Server>, sql: &[u8]) -> DblibStatement {
        let (parsed, unusable) = match sql_parser::placeholders(sql) {
            Ok(parsed) => (parsed, None),
            Err(detail) => (Parsed { placeholders: Vec::new(), named: false }, Some(detail)),
        };
        DblibStatement {
            server,
            query: sql.to_vec(),
            parsed,
            unusable,
            bound: RefCell::default(),
            sent: RefCell::new(None),
            error: RefCell::default(),
            columns: Cell::new(0),
            row_count: Cell::new(0),
        }
    }

    /// The statement with the values written into it (`pdo_parse_params`).
    fn filled_in(&self, interp: &Interp, bound: &[Bound]) -> Op<Vec<u8>> {
        if let Some(detail) = self.unusable {
            return Err(refused(detail));
        }
        let placeholders = &self.parsed.placeholders;
        if bound.is_empty() {
            return Ok(self.query.clone());
        }
        let value_at = |position: usize| {
            if self.parsed.named {
                let placeholder = &placeholders[position];
                let name = &self.query[placeholder.start..placeholder.end];
                bound.iter().find(|b| b.name.as_deref() == Some(name))
            } else {
                bound.iter().find(|b| b.number == position as i64)
            }
        };
        let used_twice = self.parsed.named
            && placeholders.len() > bound.len()
            && (0..placeholders.len()).all(|i| value_at(i).is_some());
        if placeholders.len() != bound.len() && !used_twice {
            return Err(refused("number of bound variables does not match number of tokens"));
        }
        let mut values = Vec::new();
        for position in 0..placeholders.len() {
            let Some(parameter) = value_at(position) else {
                return Err(refused("parameter was not defined"));
            };
            let value = &parameter.value;
            values.push(match parameter.kind {
                _ if value.is_null() => b"NULL".to_vec(),
                pdo::PARAM_BOOL => vec![b'0' + u8::from(convert::to_bool(value))],
                pdo::PARAM_INT => convert::to_int(value).to_string().into_bytes(),
                pdo::PARAM_NULL => b"NULL".to_vec(),
                kind => self.server.literal(&interp.to_string(value)?, kind),
            });
        }
        Ok(sql_parser::replace(&self.query, placeholders, &values))
    }

    /// Hears the handlers and keeps the failure, if the call did not work.
    fn checked<T>(&self, outcome: Option<T>) -> Op<T> {
        let mut error = self.error.borrow_mut();
        error.hear();
        outcome.ok_or_else(|| self.server.failed(&error, &self.active_query()))
    }

    fn active_query(&self) -> Vec<u8> {
        self.sent.borrow().clone().unwrap_or_else(|| self.query.clone())
    }

    fn take_shape(&self, link: &Process) {
        self.row_count.set(i64::from(link.count()));
        self.columns.set(usize::try_from(link.columns()).unwrap_or(0));
    }

    /// Goes to the next result of the batch
    /// (`pdo_dblib_stmt_next_rowset_no_cancel`).
    fn advance_result(&self) -> Op<bool> {
        let skip = self.server.skip_empty_rowsets.get();
        let mut link = self.server.link.borrow_mut();
        let (results, columns) = loop {
            let results = link.results();
            let columns = link.columns();
            if !(skip && columns <= 0 && results == db::SUCCEED) {
                break (results, columns);
            }
        };
        self.error.borrow_mut().hear();
        if results == db::FAIL {
            return Err(Fail::Pdo("HY000", "PDO_DBLIB: dbresults() returned FAIL".to_string()));
        }
        if results == db::NO_MORE_RESULTS || (skip && columns <= 0) {
            return Ok(false);
        }
        self.take_shape(&link);
        Ok(true)
    }

    /// The next row of the current result: `NO_MORE_ROWS` after the last.
    fn next_row(&self) -> Op<i32> {
        let row = self.server.link.borrow_mut().next_row();
        self.error.borrow_mut().hear();
        if row == db::FAIL {
            return Err(Fail::Pdo("HY000", "PDO_DBLIB: dbnextrow() returned FAIL".to_string()));
        }
        Ok(row)
    }

    /// Whether the driver gives a column of this type as text.
    fn as_text(&self, kind: i32) -> bool {
        match kind {
            types::DECIMAL | types::NUMERIC | types::MONEY | types::MONEY4 | types::MONEYN | types::REAL
            | types::FLOAT8 | types::INT8 | types::INT4 | types::INT2 | types::INT1 | types::BIT => {
                self.server.stringify.get()
            }
            types::DATETIME2 | types::DATETIME | types::DATETIME4 => self.server.convert_datetime.get(),
            _ => false,
        }
    }

    /// A value that is not NULL (`pdo_dblib_stmt_get_col`).
    fn value(&self, data: &Data<'_>, kind: i32) -> Value {
        if self.as_text(kind) && db::will_convert(kind, types::CHAR) {
            return stringified(data, kind);
        }
        match kind {
            types::CHAR | types::VARCHAR | types::TEXT | types::VARBINARY | types::BINARY | types::IMAGE => {
                Value::str(data.bytes().to_vec())
            }
            types::DATETIME2 | types::DATETIME | types::DATETIME4 => {
                let [year, month, day, hour, minute, second] = data.date_parts(kind);
                let mut text = format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}");
                text.truncate(20);
                Value::from(text.as_str())
            }
            types::REAL => Value::Float(f64::from(f32::from_ne_bytes(fixed(data)))),
            types::FLOAT8 => Value::Float(f64::from_ne_bytes(fixed(data))),
            types::INT8 => Value::Int(i64::from_ne_bytes(fixed(data))),
            types::INT4 => Value::Int(i64::from(i32::from_ne_bytes(fixed(data)))),
            types::INT2 => Value::Int(i64::from(i16::from_ne_bytes(fixed(data)))),
            types::INT1 | types::BIT => Value::Int(i64::from(u8::from_ne_bytes(fixed(data)))),
            types::DECIMAL | types::NUMERIC | types::MONEY | types::MONEY4 | types::MONEYN => {
                Value::Float(data.to_double(kind))
            }
            types::UNIQUE if self.server.stringify_unique.get() => {
                // 36 characters of hexadecimal digits and dashes.
                let mut text = data.to_text(kind, 36).unwrap_or_default();
                text.make_ascii_uppercase();
                Value::str(text)
            }
            types::UNIQUE => Value::str(fixed::<16>(data).to_vec()),
            _ if db::will_convert(kind, types::CHAR) => stringified(data, kind),
            _ => Value::Null,
        }
    }
}

impl Statement for DblibStatement {
    fn bind(&self, interp: &Interp, param: &mut Param) -> Op<()> {
        let mut value = param.value.borrow().clone();
        if param.kind == pdo::PARAM_LOB && matches!(value, Value::Resource(_)) {
            value = interp.call_value(&Value::str("stream_get_contents"), vec![value])?;
        }
        let bound_as = Bound { number: param.number, name: param.name.clone(), kind: param.kind, value };
        self.bound.borrow_mut().push(bound_as);
        Ok(())
    }

    fn execute(&self, interp: &Interp) -> Op<()> {
        // Taken now: making text of a value may run PHP code that executes
        // again, with values of its own.
        let bound = self.bound.take();
        let sql = self.filled_in(interp, &bound)?;
        *self.sent.borrow_mut() = Some(sql.clone());
        self.close_cursor(interp)?;
        self.error.borrow_mut().state = None;
        let sent = {
            let mut link = self.server.link.borrow_mut();
            (link.command(&sql) && link.execute()).then_some(())
        };
        self.checked(sent)?;
        self.advance_result()?;
        self.take_shape(&self.server.link.borrow());
        Ok(())
    }

    fn sent_query(&self) -> Option<Vec<u8>> {
        Some(self.active_query())
    }

    fn fetch(&self, _interp: &Interp, _orientation: i64, _offset: i64) -> Op<bool> {
        Ok(self.next_row()? != db::NO_MORE_ROWS)
    }

    fn column_count(&self) -> usize {
        self.columns.get()
    }

    /// Columns without a name are `computed`, `computed1` and so on.
    fn column_name(&self, index: usize) -> Vec<u8> {
        let link = self.server.link.borrow();
        let name = link.column_name(index);
        if !name.is_empty() {
            return name;
        }
        match (0..index).filter(|&earlier| link.column_name(earlier).is_empty()).count() {
            0 => b"computed".to_vec(),
            unnamed => format!("computed{unnamed}").into_bytes(),
        }
    }

    fn column(&self, _interp: &Interp, index: usize) -> Op<Value> {
        let link = self.server.link.borrow();
        let kind = link.column_type(index);
        let value = link.data(index).map_or(Value::Null, |data| self.value(&data, kind));
        self.error.borrow_mut().hear();
        Ok(value)
    }

    fn row_count(&self) -> i64 {
        self.row_count.get()
    }

    fn column_size(&self, index: usize) -> (i64, i64) {
        (i64::from(self.server.link.borrow().column_length(index)), 0)
    }

    fn column_meta(&self, _interp: &Interp, index: usize) -> Op<Option<Array>> {
        if index >= self.columns.get() {
            return Ok(None);
        }
        let link = self.server.link.borrow();
        let Some((precision, scale)) = link.column_precision(index) else {
            return Ok(None);
        };
        let kind = link.column_type(index);
        let mut meta = Array::new();
        meta.set_str("max_length", i64::from(link.column_length(index)));
        meta.set_str("precision", i64::from(precision));
        meta.set_str("scale", i64::from(scale));
        meta.set_str("column_source", Value::str(link.column_source(index)));
        meta.set_str("native_type", Value::from(type_name(kind)));
        meta.set_str("native_type_id", i64::from(kind));
        meta.set_str("native_usertype_id", i64::from(link.column_user_type(index)));
        let integer = matches!(kind, types::BIT | types::INT1 | types::INT2 | types::INT4);
        meta.set_str("pdo_type", if integer { pdo::PARAM_INT } else { pdo::PARAM_STR });
        Ok(Some(meta))
    }

    fn attribute(&self, _interp: &Interp, _attribute: i64) -> Op<Option<Value>> {
        Ok(None)
    }

    fn set_attribute(&self, _interp: &Interp, _attribute: i64, _value: &Value) -> Op<bool> {
        Ok(false)
    }

    fn next_rowset(&self, _interp: &Interp) -> Op<Option<bool>> {
        self.error.borrow_mut().state = None;
        // The rows left are read away: FreeTDS has had a faulty `dbcanquery`.
        while self.next_row()? != db::NO_MORE_ROWS {}
        Ok(Some(self.advance_result()?))
    }

    fn close_cursor(&self, _interp: &Interp) -> Op<()> {
        self.server.link.borrow_mut().cancel();
        self.error.borrow_mut().hear();
        *self.server.error.borrow_mut() = Error::default();
        Ok(())
    }
}
