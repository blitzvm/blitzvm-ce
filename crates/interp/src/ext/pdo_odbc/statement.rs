//! A prepared ODBC statement.
//
// A port of `ext/pdo_odbc/odbc_stmt.c` of php-src 8.6, Copyright (c) The PHP Group
// and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: Wez Furlong.

use super::{ATTR_ASSUME_UTF8, Server};
use crate::ext::pdo::sql_parser::{self, Parsed};
use crate::ext::pdo::{self, Fail, Op, Param, Statement};
use crate::interp::Interp;
use blitz_odbc as odbc;
use blitz_runtime::{convert, Array, Cell, Key, Value};
use std::cell::{Cell as Flag, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

/// Columns at least this wide are read when asked for.
const LONG_COLUMN: usize = 4064;
/// How much of a stream is sent at once.
const STREAM_PIECE: usize = 8192;
const CURSOR_FORWARD_ONLY: i64 = 0;
const ATTR_CURSOR_NAME: i64 = 9;
const PARAM_INPUT_OUTPUT: i64 = 0x8000_0000;

struct Column {
    name: Vec<u8>,
    /// The display size.
    size: usize,
    /// Read with SQLGetData, not from a bound buffer.
    long: bool,
}

/// A parameter whose value comes back.
struct Output {
    number: u16,
    variable: Cell,
    room: usize,
}

pub struct OdbcStatement {
    server: Rc<Server>,
    statement: RefCell<odbc::Statement>,
    query: Vec<u8>,
    parsed: Parsed,
    /// What each parameter takes, as first asked.
    described: RefCell<HashMap<u16, odbc::Param>>,
    outputs: RefCell<Vec<Output>>,
    columns: RefCell<Option<Vec<Column>>>,
    executed: Flag<bool>,
    assume_utf8: Flag<bool>,
}

fn refused(state: &'static str, detail: &str) -> Fail {
    Fail::Pdo(state, detail.to_string())
}

impl OdbcStatement {
    pub(super) fn prepare(server: Rc<Server>, sql: &[u8], options: Option<&Array>) -> Op<OdbcStatement> {
        let parsed = sql_parser::generic_placeholders(sql).map_err(|detail| refused("HY093", detail))?;
        // The database only knows `?`.
        let rewritten = match parsed.named {
            true => sql_parser::replace(sql, &parsed.placeholders, &vec![b"?".to_vec(); parsed.placeholders.len()]),
            false => sql.to_vec(),
        };
        let Ok(mut statement) = server.odbc.statement() else {
            return Err(server.failed("SQLAllocStmt", None));
        };
        let cursor = options.and_then(|o| o.get(&Key::Int(pdo::ATTR_CURSOR)));
        if cursor.is_some_and(|v| convert::to_int(&v) != CURSOR_FORWARD_ONLY)
            && !odbc::succeeded(statement.set_attribute(odbc::ATTR_CURSOR_SCROLLABLE, odbc::SCROLLABLE))
        {
            return Err(server.failed("SQLSetStmtAttr: SQL_ATTR_CURSOR_SCROLLABLE", Some(&statement)));
        }
        let code = statement.prepare(&rewritten);
        if code != odbc::SUCCESS {
            let fail = server.failed("SQLPrepare", Some(&statement));
            if code != odbc::SUCCESS_WITH_INFO {
                return Err(fail);
            }
        }
        Ok(OdbcStatement {
            assume_utf8: Flag::new(server.assume_utf8.get()),
            server,
            statement: RefCell::new(statement),
            query: sql.to_vec(),
            parsed,
            described: RefCell::default(),
            outputs: RefCell::default(),
            columns: RefCell::default(),
            executed: Flag::new(false),
        })
    }

    fn failed(&self, what: &str) -> Fail {
        self.server.failed(what, Some(&self.statement.borrow()))
    }

    /// Looks at the result's columns and binds those that are not long.
    fn describe(&self) -> Op<()> {
        let mut statement = self.statement.borrow_mut();
        let mut columns = Vec::new();
        // Once a column is long, so are all after it.
        let mut long = false;
        for number in 1..=statement.column_count() as u16 {
            let (code, column) = statement.describe_column(number);
            long |= column.size == 0
                && matches!(
                    column.kind,
                    odbc::VARCHAR
                        | odbc::LONGVARCHAR
                        | odbc::WVARCHAR
                        | odbc::WLONGVARCHAR
                        | odbc::VARBINARY
                        | odbc::LONGVARBINARY
                );
            if !odbc::succeeded(code) {
                return Err(self.server.failed("SQLDescribeCol", Some(&statement)));
            }
            let (code, size) = statement.column_number(number, odbc::COLUMN_DISPLAY_SIZE);
            if !odbc::succeeded(code) {
                return Err(self.server.failed("SQLColAttribute", Some(&statement)));
            }
            let size = usize::try_from(size).unwrap_or(0);
            long |= size >= LONG_COLUMN;
            if !long && !odbc::succeeded(statement.bind_column(number, odbc::C_CHAR, size + 1)) {
                return Err(self.server.failed("SQLBindCol", Some(&statement)));
            }
            columns.push(Column { name: column.name, size, long });
        }
        *self.columns.borrow_mut() = Some(columns);
        Ok(())
    }

    /// Reads a long column piece by piece.
    fn read_long(&self, interp: &Interp, number: u16) -> Op<Value> {
        let mut statement = self.statement.borrow_mut();
        let mut piece = vec![0; LONG_COLUMN];
        let mut whole = Vec::new();
        let mut first = true;
        loop {
            let (code, length) = statement.get_data(number, odbc::C_CHAR, &mut piece);
            if !odbc::succeeded(code) {
                return Ok(if first { Value::Null } else { Value::str(whole) });
            }
            if length == odbc::NULL_DATA {
                return Ok(Value::Null);
            }
            first = false;
            // A full piece ends with a NUL and more follows.
            let room = piece.len() - 1;
            let more = code == odbc::SUCCESS_WITH_INFO && (length == odbc::NO_TOTAL || length as usize > room);
            let held = if more { room } else { usize::try_from(length).unwrap_or(0).min(room) };
            interp.check_string_growth(whole.len() + held)?;
            whole.extend_from_slice(&piece[..held]);
            if !more {
                return Ok(Value::str(whole));
            }
        }
    }
}

impl Statement for OdbcStatement {
    fn register(&self, _interp: &Interp, param: &mut Param) -> Op<()> {
        if self.parsed.named {
            let mut places = self.parsed.placeholders.iter().enumerate();
            let name_of = |p: &sql_parser::Placeholder| &self.query[p.start..p.end];
            match &param.name {
                Some(name) => {
                    let mut found = places.filter(|(_, p)| name_of(p) == name.as_slice());
                    let Some((position, _)) = found.next() else {
                        return Err(refused("HY093", "parameter was not defined"));
                    };
                    if found.next().is_some() {
                        let detail = "PDO refuses to handle repeating the same :named parameter for multiple \
                                      positions with this driver, as it might be unsafe to do so.  Consider using a \
                                      separate name for each parameter instead";
                        return Err(refused("IM001", detail));
                    }
                    param.number = position as i64;
                }
                None => {
                    let Some((_, placeholder)) = places.nth(usize::try_from(param.number).unwrap_or(usize::MAX))
                    else {
                        return Err(refused("HY093", "parameter was not defined"));
                    };
                    param.name = Some(name_of(placeholder).to_vec());
                }
            }
        }
        self.described.borrow_mut().remove(&((param.number + 1) as u16));
        Ok(())
    }

    fn bind(&self, interp: &Interp, param: &mut Param) -> Op<()> {
        let number = (param.number + 1) as u16;
        let kind = param.base_kind();
        if kind == pdo::PARAM_STMT {
            return Err(Fail::Quiet);
        }
        let max_length = usize::try_from(param.max_length).unwrap_or(0);
        let direction = if param.kind & PARAM_INPUT_OUTPUT != 0 {
            odbc::PARAM_INPUT_OUTPUT
        } else if max_length == 0 {
            odbc::PARAM_INPUT
        } else {
            odbc::PARAM_OUTPUT
        };
        let known = self.described.borrow().get(&number).copied();
        let what = match known {
            Some(what) => what,
            None => {
                let (code, mut what) = self.statement.borrow().describe_parameter(number);
                if !odbc::succeeded(code) || what.kind == odbc::UNKNOWN_TYPE {
                    // MS Access, for one, cannot tell, so it is guessed.
                    what.kind = match kind {
                        pdo::PARAM_INT => odbc::INTEGER,
                        pdo::PARAM_LOB => odbc::LONGVARBINARY,
                        _ => odbc::LONGVARCHAR,
                    };
                    what.precision = if max_length > 0 { max_length } else { 4000 };
                    what.scale = 5;
                }
                self.described.borrow_mut().insert(number, what);
                what
            }
        };
        if kind == pdo::PARAM_LOB && direction != odbc::PARAM_INPUT {
            *self.server.last_error.borrow_mut() = Some((0, b"Can't bind a lob for output".to_vec()));
            return Err(Fail::Driver("HY000".into()));
        }
        let binary = matches!(what.kind, odbc::BINARY | odbc::VARBINARY | odbc::LONGVARBINARY);
        let value_kind = if binary { odbc::C_BINARY } else { odbc::C_CHAR };
        let value = param.value.borrow().clone();
        let null = kind != pdo::PARAM_LOB && (value.is_null() || kind == pdo::PARAM_NULL);
        let mut bytes = Vec::new();
        let mut from_stream = false;
        if !null {
            match value {
                Value::Resource(_) if kind == pdo::PARAM_LOB => {
                    let read = interp.call_value(&Value::str("stream_get_contents"), vec![value])?;
                    bytes = interp.to_string(&read)?.to_vec();
                    from_stream = true;
                }
                value => {
                    let text = interp.to_string(&value)?;
                    bytes = text.to_vec();
                    let old = param.value.replace(Value::String(text));
                    drop(old);
                }
            }
        }
        // A value coming back has a buffer of the length asked for.
        let out = direction != odbc::PARAM_INPUT && kind != pdo::PARAM_NULL;
        let room = if !out {
            bytes.len()
        } else if max_length > 0 {
            max_length
        } else {
            what.precision
        };
        bytes.truncate(room);
        // One byte more for the NUL a driver adds to text.
        interp.check_buffer(room.saturating_add(1))?;
        let indicator = if null { odbc::NULL_DATA } else { bytes.len() as isize };
        let mut statement = self.statement.borrow_mut();
        // An input value is sent while the statement runs: a string at once, a
        // stream's contents piece by piece.
        let code = if direction == odbc::PARAM_INPUT && !null {
            let (length, piece) = (bytes.len(), if from_stream { STREAM_PIECE } else { usize::MAX });
            statement.bind_deferred(number, value_kind, what, odbc::Source::Bytes(bytes), length, piece, !from_stream)
        } else {
            statement.bind_parameter(number, direction, value_kind, what, bytes, room, indicator)
        };
        if !odbc::succeeded(code) {
            return Err(self.server.failed("SQLBindParameter", Some(&statement)));
        }
        let mut outputs = self.outputs.borrow_mut();
        outputs.retain(|output| output.number != number);
        if out {
            outputs.push(Output { number, variable: param.value.clone(), room });
        }
        Ok(())
    }

    fn execute(&self, _interp: &Interp) -> Op<()> {
        if self.executed.get() {
            self.statement.borrow_mut().close_cursor();
        }
        let code = self.statement.borrow_mut().execute();
        match code {
            odbc::SUCCESS => {}
            odbc::NO_DATA | odbc::SUCCESS_WITH_INFO => {
                self.failed("SQLExecute");
            }
            _ => return Err(self.failed("SQLExecute")),
        }
        self.executed.set(true);
        if self.columns.borrow().is_none() {
            self.describe()?;
        }
        let mut replaced = Vec::new();
        for output in self.outputs.borrow().iter() {
            let statement = self.statement.borrow();
            let Some((length, buffer)) = statement.parameter(output.number) else {
                continue;
            };
            let value = match usize::try_from(length) {
                Ok(length) => Value::str(buffer[..length.min(output.room).min(buffer.len())].to_vec()),
                Err(_) => Value::Null,
            };
            replaced.push(output.variable.replace(value));
        }
        // Dropped with nothing borrowed, as that may run a destructor.
        drop(replaced);
        Ok(())
    }

    fn fetch(&self, _interp: &Interp, orientation: i64, offset: i64) -> Op<bool> {
        // In the order of PDO::FETCH_ORI_*.
        let orientation = match orientation {
            0 => odbc::FETCH_NEXT,
            1 => odbc::FETCH_PRIOR,
            2 => odbc::FETCH_FIRST,
            3 => odbc::FETCH_LAST,
            4 => odbc::FETCH_ABSOLUTE,
            5 => odbc::FETCH_RELATIVE,
            _ => return Err(Fail::Driver("HY106".into())),
        };
        let code = self.statement.borrow_mut().fetch_scroll(orientation, offset);
        match code {
            odbc::SUCCESS => Ok(true),
            odbc::SUCCESS_WITH_INFO => {
                self.failed("SQLFetchScroll");
                Ok(true)
            }
            odbc::NO_DATA => Ok(false),
            _ => Err(self.failed("SQLFetchScroll")),
        }
    }

    fn column_count(&self) -> usize {
        self.columns.borrow().as_ref().map_or(0, Vec::len)
    }

    fn column_name(&self, index: usize) -> Vec<u8> {
        self.columns.borrow().as_ref().and_then(|c| c.get(index)).map_or_else(Vec::new, |c| c.name.clone())
    }

    fn column(&self, interp: &Interp, index: usize) -> Op<Value> {
        let Some((size, long)) = self.columns.borrow().as_ref().and_then(|c| c.get(index)).map(|c| (c.size, c.long))
        else {
            return Ok(Value::Null);
        };
        let number = index as u16 + 1;
        if long {
            return self.read_long(interp, number);
        }
        Ok(match self.statement.borrow().bound_column(number) {
            Some((length, buffer)) if length >= 0 => {
                let length = (length as usize).min(size).min(buffer.len());
                Value::str(buffer[..length].to_vec())
            }
            _ => Value::Null,
        })
    }

    fn row_count(&self) -> i64 {
        if self.executed.get() { self.statement.borrow().row_count() } else { 0 }
    }

    fn column_size(&self, index: usize) -> (i64, i64) {
        let size = self.columns.borrow().as_ref().and_then(|c| c.get(index)).map_or(-1, |c| c.size as i64);
        (size, 0)
    }

    fn has_meta_before_execute(&self) -> bool {
        true
    }

    /// The column is not looked at: PDO itself refuses one there is none of.
    fn column_meta(&self, _interp: &Interp, _index: usize) -> Op<Option<Array>> {
        let mut meta = Array::new();
        meta.set_str("pdo_type", pdo::PARAM_STR);
        Ok(Some(meta))
    }

    fn attribute(&self, _interp: &Interp, attribute: i64) -> Op<Option<Value>> {
        match attribute {
            ATTR_CURSOR_NAME => {
                let (code, name) = self.statement.borrow().cursor_name(255);
                if !odbc::succeeded(code) {
                    self.failed("SQLGetCursorName");
                    return Ok(None);
                }
                Ok(Some(Value::str(name)))
            }
            // PHP answers that it has no such attribute, though it sets one.
            ATTR_ASSUME_UTF8 => Ok(None),
            // False, with no error raised.
            _ => Err(Fail::Quiet),
        }
    }

    fn set_attribute(&self, interp: &Interp, attribute: i64, value: &Value) -> Op<bool> {
        match attribute {
            ATTR_CURSOR_NAME => {
                let name = interp.to_string(value)?;
                let code = self.statement.borrow_mut().set_cursor_name(&name);
                if !odbc::succeeded(code) {
                    return Err(self.failed("SQLSetCursorName"));
                }
                Ok(true)
            }
            // Only Windows converts the text. PHP reports failure here too.
            ATTR_ASSUME_UTF8 => {
                self.assume_utf8.set(convert::to_bool(value));
                Ok(false)
            }
            // PHP's driver answers -1 here, which PDO takes for success.
            _ => Ok(true),
        }
    }

    fn next_rowset(&self, _interp: &Interp) -> Op<Option<bool>> {
        let code = self.statement.borrow_mut().more_results();
        if !odbc::succeeded(code) {
            return Ok(Some(false));
        }
        self.statement.borrow_mut().unbind_columns();
        *self.columns.borrow_mut() = None;
        self.describe()?;
        Ok(Some(true))
    }

    fn close_cursor(&self, _interp: &Interp) -> Op<()> {
        let code = self.statement.borrow_mut().close_cursor();
        if odbc::succeeded(code) { Ok(()) } else { Err(Fail::Quiet) }
    }
}
