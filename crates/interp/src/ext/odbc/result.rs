//! Results: running statements, binding their columns and telling about them.
//
// A port of `ext/odbc/php_odbc.c` of php-src 8.6, Copyright (c) The PHP Group
// and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
// Authors: Stig Sæther Bakken, Andreas Karajannis, Frank M. Kromann, Daniel
// R. Kalowsky and others.

use super::{Conn, connection, sql_error};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_odbc as odbc;
use blitz_runtime::Value;
use std::cell::{RefCell, RefMut};
use std::fs::OpenOptions;
use std::rc::Rc;

/// What an `Odbc\Result` holds: nothing once freed.
pub(super) type ResultSlot = RefCell<Option<Rc<RefCell<Data>>>>;

pub(super) struct Column {
    pub name: Vec<u8>,
    pub kind: i16,
    /// The bytes a bound value can have; None for a column that is read when
    /// it is asked for.
    pub bound: Option<usize>,
}

pub(super) struct Data {
    pub conn: Rc<Conn>,
    pub statement: odbc::Statement,
    pub columns: Vec<Column>,
    params: Vec<odbc::Param>,
    pub long_read_length: i64,
    pub binary_mode: i64,
    /// Whether rows can be fetched by number.
    pub fetch_absolute: bool,
    pub fetched: i64,
}

impl Data {
    pub(super) fn report(&self, interp: &Interp, function: &str, during: &str) -> Result<()> {
        sql_error(interp, function, Some(&self.conn), self.statement.diagnostic(1), during)
    }

    /// Fetches the row `row`, or the next one.
    pub(super) fn fetch(&mut self, row: Option<i64>) -> i16 {
        match (self.fetch_absolute, row) {
            (true, Some(row)) => self.statement.fetch_scroll(odbc::FETCH_ABSOLUTE, row),
            (true, None) => self.statement.fetch_scroll(odbc::FETCH_NEXT, 1),
            (false, _) => self.statement.fetch(),
        }
    }

    /// Binds a buffer to each column that is not of the long or binary kinds.
    pub(super) fn bind_columns(&mut self, interp: &Interp, function: &str) -> Result<()> {
        self.long_read_length = interp.ini.get_int("odbc.defaultlrl");
        self.binary_mode = interp.ini.get_int("odbc.defaultbinmode");
        self.columns.clear();
        for number in 1..=self.statement.column_count() as u16 {
            let (_, name) = self.statement.column_text(number, odbc::DESC_NAME);
            let (_, kind) = self.statement.column_number(number, odbc::COLUMN_TYPE);
            let mut column = Column { name, kind: kind as i16, bound: None };
            let text = matches!(column.kind, odbc::CHAR | odbc::VARCHAR | odbc::WCHAR | odbc::WVARCHAR);
            if !matches!(
                column.kind,
                odbc::BINARY | odbc::VARBINARY | odbc::LONGVARBINARY | odbc::LONGVARCHAR | odbc::WLONGVARCHAR
            ) {
                let field = if text { odbc::DESC_OCTET_LENGTH } else { odbc::COLUMN_DISPLAY_SIZE };
                let (code, mut size) = self.statement.column_number(number, field);
                if code != odbc::SUCCESS {
                    size = 0;
                }
                // Some drivers cannot tell the length in bytes.
                let mut allow_more = 1;
                if !odbc::succeeded(code) && text {
                    if let Some(record) = self.statement.diagnostic(1) {
                        let mut message = format!(
                            "{function}(): SQLColAttribute can't handle SQL_DESC_OCTET_LENGTH: [{}] ",
                            record.state
                        )
                        .into_bytes();
                        message.extend_from_slice(&record.message);
                        interp.warning(message)?;
                    }
                    allow_more = 4;
                    let (code, display) = self.statement.column_number(number, odbc::COLUMN_DISPLAY_SIZE);
                    size = if code == odbc::SUCCESS { display } else { 0 };
                }
                // Drivers say size 0 for the NVARCHAR(MAX) and VARCHAR(MAX)
                // of SQL Server (bugs 69975 and 73725).
                if column.kind == odbc::WVARCHAR && size == 0 {
                    column.kind = odbc::WLONGVARCHAR;
                } else if column.kind == odbc::VARCHAR && size == 0 {
                    column.kind = odbc::LONGVARCHAR;
                } else {
                    // Oracle's driver is short for timestamps (bug 50162).
                    if column.kind == odbc::TIMESTAMP {
                        size += 3;
                    }
                    let size = usize::try_from(size.saturating_mul(allow_more)).unwrap_or(0);
                    // A column too long to hold is left to be read on demand.
                    if size < i32::MAX as usize {
                        interp.check_buffer(size + 1)?;
                        self.statement.bind_column(number, odbc::C_CHAR, size + 1);
                        column.bound = Some(size);
                    }
                }
            }
            self.columns.push(column);
        }
        Ok(())
    }
}

/// The result of the argument, which the signature has checked to be an
/// `Odbc\Result`.
pub(super) fn shared(interp: &Interp, args: &Args, index: usize) -> Result<Rc<RefCell<Data>>> {
    let slot = args.object(index).and_then(|object| object.internal::<ResultSlot>());
    let data = slot.and_then(|slot| slot.borrow().clone());
    data.ok_or_else(|| interp.error("ODBC result has already been closed"))
}

/// The result, unless an error handler is called from inside its use.
pub(super) fn hold<'a>(interp: &Interp, data: &'a Rc<RefCell<Data>>) -> Result<RefMut<'a, Data>> {
    data.try_borrow_mut().map_err(|_| interp.error("ODBC result is in use"))
}

/// A statement on a connection, with what its cursor can do.
fn statement(interp: &Interp, function: &str, conn: &Conn) -> Result<Option<odbc::Statement>> {
    match conn.odbc.statement() {
        Ok(statement) => Ok(Some(statement)),
        Err(odbc::INVALID_HANDLE) => {
            interp.warning(format!("{function}(): SQLAllocStmt error 'Invalid Handle'"))?;
            Ok(None)
        }
        Err(_) => {
            sql_error(interp, function, Some(conn), conn.odbc.diagnostic(), "SQLAllocStmt")?;
            Ok(None)
        }
    }
}

/// Asks for the cursor of the settings if rows can be fetched by number.
fn set_cursor(interp: &Interp, conn: &Conn, statement: &mut odbc::Statement) -> bool {
    let absolute = conn.odbc.info_number(odbc::FETCH_DIRECTION).is_some_and(|d| d & odbc::FD_FETCH_ABSOLUTE != 0);
    if absolute {
        let cursor = interp.ini.get_int("odbc.default_cursortype");
        statement.set_attribute(odbc::ATTR_CURSOR_TYPE, cursor as usize);
    }
    absolute
}

pub(super) fn new_data(conn: Rc<Conn>, statement: odbc::Statement, fetch_absolute: bool) -> Data {
    Data {
        conn,
        statement,
        columns: Vec::new(),
        params: Vec::new(),
        long_read_length: 0,
        binary_mode: 0,
        fetch_absolute,
        fetched: 0,
    }
}

/// The object for a result, known to its connection.
pub(super) fn wrap(interp: &Interp, data: Data) -> Result<Value> {
    let conn = data.conn.clone();
    let object = interp.new_internal_object(b"Odbc\\Result")?;
    let slot = Rc::new(ResultSlot::new(Some(Rc::new(RefCell::new(data)))));
    let mut results = conn.results.borrow_mut();
    results.retain(|result| result.strong_count() > 0);
    results.push(Rc::downgrade(&slot));
    drop(results);
    object.set_internal(slot);
    super::set_handlers(&object);
    Ok(Value::Object(object))
}

fn exec(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = connection(interp, args, 0)?;
    let function = args.function.name.clone();
    let Some(mut statement) = statement(interp, &function, &conn)? else {
        return Ok(Value::Bool(false));
    };
    let absolute = set_cursor(interp, &conn, &mut statement);
    let query = args.str(1);
    let code = statement.execute_direct_text(&query);
    if !odbc::succeeded(code) && code != odbc::NO_DATA {
        sql_error(interp, &function, Some(&conn), statement.diagnostic(1), "SQLExecDirect")?;
        return Ok(Value::Bool(false));
    }
    let mut data = new_data(conn, statement, absolute);
    if data.statement.column_count() > 0 {
        data.bind_columns(interp, &function)?;
    }
    wrap(interp, data)
}

fn prepare(interp: &Interp, args: &mut Args) -> Result<Value> {
    let conn = connection(interp, args, 0)?;
    let function = args.function.name.clone();
    let Some(mut statement) = statement(interp, &function, &conn)? else {
        return Ok(Value::Bool(false));
    };
    let absolute = set_cursor(interp, &conn, &mut statement);
    let code = statement.prepare(&args.str(1));
    if code != odbc::SUCCESS {
        sql_error(interp, &function, Some(&conn), statement.diagnostic(1), "SQLPrepare")?;
        if code != odbc::SUCCESS_WITH_INFO {
            return Ok(Value::Bool(false));
        }
    }
    let mut data = new_data(conn, statement, absolute);
    if data.statement.column_count() > 0 {
        data.bind_columns(interp, &function)?;
    }
    for number in 1..=data.statement.parameter_count() as u16 {
        let (code, param) = data.statement.describe_parameter(number);
        if code == odbc::ERROR {
            data.report(interp, &function, "SQLDescribeParameter")?;
            return Ok(Value::Bool(false));
        }
        data.params.push(param);
    }
    wrap(interp, data)
}

/// How much of a parameter's file is sent at once.
const FILE_PIECE: usize = 4096;

fn execute(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = shared(interp, args, 0)?;
    let function = args.function.name.clone();
    let values: Vec<Value> = match args.non_null(1) {
        Some(_) => args.array(1).values().collect(),
        None => Vec::new(),
    };
    let params = hold(interp, &data)?.params.clone();
    if values.len() < params.len() {
        let message = format!(
            "{function}(): Not enough parameters ({} should be {}) given",
            values.len(),
            params.len()
        );
        interp.warning(message)?;
        return Ok(Value::Bool(false));
    }
    // The values become text before the statement is held, as that may run
    // PHP code.
    let mut given = Vec::with_capacity(params.len());
    for value in values.iter().take(params.len()) {
        given.push((value.is_null(), interp.to_string(value)?.to_vec()));
    }
    let mut data = hold(interp, &data)?;
    for (index, (null, bytes)) in given.into_iter().enumerate() {
        let param = params[index];
        let binary = matches!(param.kind, odbc::BINARY | odbc::VARBINARY | odbc::LONGVARBINARY);
        let value_kind = if binary { odbc::C_BINARY } else { odbc::C_CHAR };
        let number = index as u16 + 1;
        // A value in single quotes names the file that holds the data.
        let code = if bytes.len() > 2 && bytes.first() == Some(&b'\'') && bytes.last() == Some(&b'\'') {
            let name = &bytes[1..bytes.len() - 1];
            let judged = match bytes.contains(&0) {
                true => None,
                false => basedir::checked(interp, &function, name)?,
            };
            let Some(judged) = judged else {
                data.statement.reset_parameters();
                return Ok(Value::Bool(false));
            };
            // The file is read while the statement runs, a piece at a time.
            let file = match basedir::open(interp, &judged, OpenOptions::new().read(true), false) {
                Ok(file) => file,
                Err(_) => {
                    let mut message = format!("{function}(): Can't open file ").into_bytes();
                    message.extend_from_slice(name);
                    data.statement.reset_parameters();
                    interp.warning(message)?;
                    return Ok(Value::Bool(false));
                }
            };
            data.statement.bind_deferred(number, value_kind, param, odbc::Source::Reader(Box::new(file)), 0, FILE_PIECE, false)
        } else {
            let length = bytes.len();
            let indicator = if null { odbc::NULL_DATA } else { length as isize };
            data.statement.bind_parameter(number, odbc::PARAM_INPUT, value_kind, param, bytes, length, indicator)
        };
        if code == odbc::ERROR {
            data.report(interp, &function, "SQLBindParameter")?;
            data.statement.reset_parameters();
            return Ok(Value::Bool(false));
        }
    }
    // A cursor left open keeps the statement from running again.
    if data.statement.close() == odbc::ERROR {
        data.report(interp, &function, "SQLFreeStmt")?;
    }
    data.fetched = 0;
    let code = data.statement.execute();
    if code != odbc::SUCCESS {
        data.report(interp, &function, "SQLExecute")?;
    }
    let done = odbc::succeeded(code) || code == odbc::NO_DATA;
    if !params.is_empty() {
        data.statement.reset_parameters();
    }
    if data.columns.is_empty() && data.statement.column_count() > 0 {
        data.bind_columns(interp, &function)?;
    }
    Ok(Value::Bool(done))
}

fn free_result(interp: &Interp, args: &mut Args) -> Result<Value> {
    shared(interp, args, 0)?;
    if let Some(slot) = args.object(0).and_then(|object| object.internal::<ResultSlot>()) {
        let old = slot.borrow_mut().take();
        drop(old);
    }
    Ok(Value::Bool(true))
}

fn cursor(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = shared(interp, args, 0)?;
    let mut data = hold(interp, &data)?;
    let Some(room) = data.conn.odbc.info_number(odbc::MAX_CURSOR_NAME_LEN).map(|n| n as u16).filter(|&n| n > 0)
    else {
        return Ok(Value::Bool(false));
    };
    let (code, name) = data.statement.cursor_name(usize::from(room));
    if odbc::succeeded(code) {
        return Ok(Value::str(name));
    }
    let function = &args.function.name;
    let (state, message) = match data.statement.diagnostic(1) {
        Some(record) => (record.state, record.message),
        None => ("HY000".to_string(), b"Failed to fetch error message".to_vec()),
    };
    // No name has been given yet.
    if state.starts_with("S1015") {
        let mut name = format!("php_curs_{:x}", std::ptr::from_ref::<Data>(&data) as usize).into_bytes();
        name.truncate(usize::from(room));
        if data.statement.set_cursor_name(&name) != odbc::SUCCESS {
            data.report(interp, function, "SQLSetCursorName")?;
            return Ok(Value::Bool(false));
        }
        return Ok(Value::str(name));
    }
    let mut text = format!("{function}(): SQL error: ").into_bytes();
    text.extend_from_slice(&message);
    text.extend_from_slice(format!(", SQL state {state}").as_bytes());
    interp.warning(text)?;
    Ok(Value::Bool(false))
}

fn num_rows(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = shared(interp, args, 0)?;
    let rows = hold(interp, &data)?.statement.row_count();
    Ok(Value::Int(rows))
}

fn num_fields(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = shared(interp, args, 0)?;
    let columns = hold(interp, &data)?.columns.len();
    Ok(Value::Int(columns as i64))
}

fn next_result(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = shared(interp, args, 0)?;
    let mut data = hold(interp, &data)?;
    data.columns.clear();
    data.statement.unbind_columns();
    data.fetched = 0;
    let function = &args.function.name;
    match data.statement.more_results() {
        code if odbc::succeeded(code) => {
            if data.statement.column_count() > 0 {
                data.bind_columns(interp, function)?;
            }
            Ok(Value::Bool(true))
        }
        odbc::NO_DATA => Ok(Value::Bool(false)),
        _ => {
            data.report(interp, function, "SQLMoreResults")?;
            Ok(Value::Bool(false))
        }
    }
}

/// The column numbered by the second argument, from 0; None after the warning.
fn numbered(interp: &Interp, args: &Args, data: &Data) -> Result<Option<usize>> {
    let number = args.int(1);
    if number < 1 {
        return Err(interp.argument_value_error(args, 1, "must be greater than 0"));
    }
    let function = &args.function.name;
    if data.columns.is_empty() {
        interp.warning(format!("{function}(): No tuples available at this result index"))?;
        return Ok(None);
    }
    if number as u64 > data.columns.len() as u64 {
        interp.warning(format!("{function}(): Field index larger than number of fields"))?;
        return Ok(None);
    }
    Ok(Some(number as usize - 1))
}

fn field_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = shared(interp, args, 0)?;
    let data = hold(interp, &data)?;
    let column = numbered(interp, args, &data)?;
    Ok(column.map_or(Value::Bool(false), |index| Value::str(data.columns[index].name.clone())))
}

fn field_type(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = shared(interp, args, 0)?;
    let data = hold(interp, &data)?;
    let Some(index) = numbered(interp, args, &data)? else {
        return Ok(Value::Bool(false));
    };
    let (code, name) = data.statement.column_text(index as u16 + 1, odbc::COLUMN_TYPE_NAME);
    if !odbc::succeeded(code) {
        data.report(interp, &args.function.name, &format!("SQLColAttribute column #{}", index + 1))?;
        return Ok(Value::Bool(false));
    }
    Ok(Value::str(name))
}

/// The precision or the scale of a column.
fn field_size(interp: &Interp, args: &mut Args, field: u16) -> Result<Value> {
    let data = shared(interp, args, 0)?;
    let data = hold(interp, &data)?;
    let Some(index) = numbered(interp, args, &data)? else {
        return Ok(Value::Bool(false));
    };
    let (code, size) = data.statement.column_number(index as u16 + 1, field);
    if !odbc::succeeded(code) {
        data.report(interp, &args.function.name, &format!("SQLColAttribute column #{}", index + 1))?;
        return Ok(Value::Int(0));
    }
    Ok(Value::Int(size))
}

fn field_num(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = shared(interp, args, 0)?;
    let data = hold(interp, &data)?;
    if data.columns.is_empty() {
        interp.warning(format!("{}(): No tuples available at this result index", args.function.name))?;
        return Ok(Value::Bool(false));
    }
    let name = args.str(1);
    let found = data.columns.iter().rposition(|column| column.name.eq_ignore_ascii_case(&name));
    Ok(found.map_or(Value::Bool(false), |index| Value::Int(index as i64 + 1)))
}

/// Sets how long and binary columns are read.
fn read_setting(interp: &Interp, args: &mut Args, set: fn(&mut Data, i64)) -> Result<Value> {
    let data = shared(interp, args, 0)?;
    set(&mut *hold(interp, &data)?, args.int(1));
    Ok(Value::Bool(true))
}

/// Attributes of a statement whose value is the address of something the
/// driver reads or writes later (sql.h, sqlext.h): the bookmark, bind offset,
/// operation, status and count pointers, the asynchronous notification and the
/// descriptor handles.
const STATEMENT_ADDRESSES: [u16; 16] = [16, 17, 19, 20, 21, 23, 24, 25, 26, 29, 30, 31, 10010, 10011, 10012, 10013];

/// Attributes of a connection whose value is an address: the trace file, the
/// translation library, the catalog, the window of quiet mode, the information
/// token, the asynchronous notification and the transactions to join.
const CONNECTION_ADDRESSES: [u16; 10] = [105, 106, 109, 111, 118, 119, 120, 121, 1207, 1208];

/// The rowset size, the size of a parameter array and the row array size:
/// above 1 the driver goes past the single buffer bound to each column or
/// parameter.
const ARRAY_SIZES: [u16; 3] = [9, 22, 27];

/// Whether a number set by a script would have the driver use memory that was
/// never given to it. A connection takes the options of its statements too.
fn unsafe_option(connection: bool, option: i32, value: usize) -> bool {
    // A driver of ODBC 2 is given the low 16 bits only.
    let option = option as u16;
    STATEMENT_ADDRESSES.contains(&option)
        || (connection && CONNECTION_ADDRESSES.contains(&option))
        || (ARRAY_SIZES.contains(&option) && value != 1)
}

/// PHP passes every option to the driver; those of `unsafe_option` are
/// refused here as a driver refuses an option.
fn set_option(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (which, option, value) = (args.int(1), args.int(2) as i32, args.int(3) as usize);
    let function = args.function.name.clone();
    let class = args.object(0).map(|object| object.class_name().to_vec()).unwrap_or_default();
    let wrong = |wanted: &str| {
        interp.type_error(format!("{function}(): Argument #1 ($odbc) must be of type {wanted}"))
    };
    match which {
        1 => {
            if class != b"Odbc\\Connection" {
                return Err(wrong("Odbc\\Connection for SQLSetConnectOption()"));
            }
            let conn = connection(interp, args, 0)?;
            if conn.persistent {
                interp.warning(format!("{function}(): Unable to set option for persistent connection"))?;
                return Ok(Value::Bool(false));
            }
            if unsafe_option(true, option, value) {
                sql_error(interp, &function, Some(&conn), None, "SetConnectOption")?;
                return Ok(Value::Bool(false));
            }
            if !odbc::succeeded(conn.odbc.set_attribute(option, value)) {
                sql_error(interp, &function, Some(&conn), conn.odbc.diagnostic(), "SetConnectOption")?;
                return Ok(Value::Bool(false));
            }
        }
        2 => {
            if class != b"Odbc\\Result" {
                return Err(wrong("Odbc\\Result for SQLSetStmtOption()"));
            }
            let data = shared(interp, args, 0)?;
            let mut data = hold(interp, &data)?;
            if unsafe_option(false, option, value) {
                sql_error(interp, &function, Some(&data.conn), None, "SetStmtOption")?;
                return Ok(Value::Bool(false));
            }
            if !odbc::succeeded(data.statement.set_attribute(option, value)) {
                data.report(interp, &function, "SetStmtOption")?;
                return Ok(Value::Bool(false));
            }
        }
        _ => {
            let why = "must be 1 for SQLSetConnectOption(), or 2 for SQLSetStmtOption()";
            return Err(interp.argument_value_error(args, 1, why));
        }
    }
    Ok(Value::Bool(true))
}

pub(super) fn register(table: &mut Table) {
    table.add("odbc_exec", exec);
    table.add("odbc_do", exec);
    table.add("odbc_prepare", prepare);
    table.add("odbc_execute", execute);
    table.add("odbc_free_result", free_result);
    table.add("odbc_cursor", cursor);
    table.add("odbc_num_rows", num_rows);
    table.add("odbc_num_fields", num_fields);
    table.add("odbc_next_result", next_result);
    table.add("odbc_field_name", field_name);
    table.add("odbc_field_type", field_type);
    table.add("odbc_field_len", |interp, args| field_size(interp, args, odbc::COLUMN_PRECISION));
    table.add("odbc_field_precision", |interp, args| field_size(interp, args, odbc::COLUMN_PRECISION));
    table.add("odbc_field_scale", |interp, args| field_size(interp, args, odbc::COLUMN_SCALE));
    table.add("odbc_field_num", field_num);
    table.add("odbc_binmode", |interp, args| read_setting(interp, args, |data, mode| data.binary_mode = mode));
    table.add("odbc_longreadlen", |interp, args| {
        read_setting(interp, args, |data, length| data.long_read_length = length)
    });
    table.add("odbc_setoption", set_option);
}
