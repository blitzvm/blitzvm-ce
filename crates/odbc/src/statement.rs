//! A statement and the buffers bound to it.

use crate::ffi::Handle;
use crate::*;
use std::ffi::c_void;
use std::io::{ErrorKind, Read};
use std::ptr;
use std::rc::Rc;

/// Memory the driver writes into after the call that bound it: bytes and the
/// length or indicator beside them. Both are kept as raw pointers so that no
/// reference claims them while the driver holds them.
struct Buffer {
    data: *mut [u8],
    indicator: *mut isize,
}

impl Buffer {
    fn new(data: Vec<u8>, indicator: isize) -> Buffer {
        Buffer {
            data: Box::into_raw(data.into_boxed_slice()),
            indicator: Box::into_raw(Box::new(indicator)),
        }
    }

    /// The indicator and the bytes, as the driver left them.
    fn read(&self) -> (isize, &[u8]) {
        // Both live as long as the buffer, and the driver writes to them only
        // during calls on the statement, which take it by `&mut`.
        unsafe { (*self.indicator, &*self.data) }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // Made by `Box::into_raw` in `new` and freed only here, after the
        // statement has let go of them.
        unsafe {
            drop(Box::from_raw(self.data));
            drop(Box::from_raw(self.indicator));
        }
    }
}

/// Where the data of such a parameter comes from.
pub enum Source {
    Bytes(Vec<u8>),
    /// Read as it is sent, so that no more than a piece of it is held.
    Reader(Box<dyn Read>),
}

/// The data of a parameter that is handed over while the statement runs.
struct Deferred {
    number: u16,
    data: Source,
    /// The most bytes of one piece.
    piece: usize,
    /// Whether empty data is still sent, as a piece of no length.
    send_empty: bool,
}

/// The indicator of a parameter whose data of `length` bytes comes later
/// (SQL_LEN_DATA_AT_EXEC).
fn data_at_execution(length: usize) -> isize {
    -(length as isize) - 100
}

/// What `SQLDescribeCol` tells.
pub struct Column {
    pub name: Vec<u8>,
    pub kind: i16,
    pub size: usize,
}

/// What a parameter takes, as `SQLDescribeParam` tells it.
#[derive(Clone, Copy, Default)]
pub struct Param {
    pub kind: i16,
    pub precision: usize,
    pub scale: i16,
}

/// The catalog functions.
pub enum Catalog {
    Tables,
    Columns,
    ColumnPrivileges,
    ForeignKeys,
    PrimaryKeys,
    ProcedureColumns,
    Procedures,
    TablePrivileges,
    TypeInfo(i16),
    SpecialColumns { kind: u16, scope: u16, nullable: u16 },
    Statistics { unique: u16, accuracy: u16 },
}

pub struct Statement {
    connection: Rc<Connection>,
    handle: Handle,
    /// By column and by parameter, both from 1.
    columns: Vec<(u16, Buffer)>,
    params: Vec<(u16, Buffer)>,
    deferred: Vec<Deferred>,
}

impl Statement {
    pub(crate) fn new(connection: Rc<Connection>, handle: Handle) -> Statement {
        Statement { connection, handle, columns: Vec::new(), params: Vec::new(), deferred: Vec::new() }
    }

    /// The record `number` (from 1) about what the statement did last.
    pub fn diagnostic(&self, number: i16) -> Option<Diagnostic> {
        record(self.connection.api, HANDLE_STMT, self.handle, number)
    }

    /// Sets an attribute whose value is a number.
    pub fn set_attribute(&mut self, attribute: i32, value: usize) -> i16 {
        // The value goes in place of the pointer and no length is read.
        unsafe { (self.connection.api.SQLSetStmtAttr)(self.handle, attribute, value as *mut c_void, 0) }
    }

    pub fn prepare(&mut self, sql: &[u8]) -> i16 {
        let sql = terminated(sql);
        // NUL terminated.
        unsafe { (self.connection.api.SQLPrepare)(self.handle, sql.as_ptr(), i32::from(NTS)) }
    }

    pub fn execute_direct(&mut self, sql: &[u8]) -> i16 {
        let length = i32::try_from(sql.len()).unwrap_or(i32::MAX);
        // The length given is that of the text.
        unsafe { (self.connection.api.SQLExecDirect)(self.handle, sql.as_ptr(), length) }
    }

    /// As `execute_direct`, the text ending at its first NUL byte.
    pub fn execute_direct_text(&mut self, sql: &[u8]) -> i16 {
        let sql = terminated(sql);
        // NUL terminated.
        unsafe { (self.connection.api.SQLExecDirect)(self.handle, sql.as_ptr(), i32::from(NTS)) }
    }

    /// Runs the prepared statement, sending the deferred parameters in pieces
    /// as the driver asks for them.
    pub fn execute(&mut self) -> i16 {
        let api = self.connection.api;
        let handle = self.handle;
        // The buffers bound are alive until unbound or the statement is freed.
        let mut code = unsafe { (api.SQLExecute)(self.handle) };
        while code == NEED_DATA {
            let mut token = ptr::null_mut();
            // Writes the value given as the parameter's pointer: its number.
            code = unsafe { (api.SQLParamData)(self.handle, &mut token) };
            if code != NEED_DATA {
                break;
            }
            let Some(wanted) = self.deferred.iter_mut().find(|d| usize::from(d.number) == token as usize) else {
                break;
            };
            let mut send = |piece: &[u8]| {
                // The driver only reads the piece, of the length said.
                let put = unsafe {
                    (api.SQLPutData)(handle, piece.as_ptr().cast_mut().cast(), piece.len() as isize)
                };
                if !succeeded(put) {
                    code = put;
                }
            };
            match &mut wanted.data {
                Source::Bytes(data) => {
                    let empty = (data.is_empty() && wanted.send_empty).then_some(&[] as &[u8]);
                    empty.into_iter().chain(data.chunks(wanted.piece)).for_each(send);
                }
                // As the loop of odbc_execute: it ends where read() gives
                // nothing more or fails.
                Source::Reader(reader) => {
                    let mut buffer = vec![0; wanted.piece];
                    loop {
                        match reader.read(&mut buffer) {
                            Ok(0) => break,
                            Ok(length) => send(&buffer[..length]),
                            Err(error) if error.kind() == ErrorKind::Interrupted => {}
                            Err(_) => break,
                        }
                    }
                }
            }
        }
        code
    }

    /// Binds an input parameter whose `data` is sent while the statement runs,
    /// in pieces of at most `piece` bytes. `declared` is the length told
    /// beforehand, 0 where it is not.
    #[allow(clippy::too_many_arguments)]
    pub fn bind_deferred(
        &mut self,
        number: u16,
        value_kind: i16,
        param: Param,
        data: Source,
        declared: usize,
        piece: usize,
        send_empty: bool,
    ) -> i16 {
        let buffer = Buffer::new(Vec::new(), data_at_execution(declared));
        // In place of a buffer goes the number, which SQLParamData gives back;
        // the indicator is kept until the parameters are reset.
        let code = unsafe {
            (self.connection.api.SQLBindParameter)(
                self.handle,
                number,
                PARAM_INPUT,
                value_kind,
                param.kind,
                param.precision,
                param.scale,
                usize::from(number) as *mut c_void,
                0,
                buffer.indicator,
            )
        };
        if succeeded(code) {
            self.forget_parameter(number);
            self.params.push((number, buffer));
            self.deferred.push(Deferred { number, data, piece: piece.max(1), send_empty });
        }
        code
    }

    fn forget_parameter(&mut self, number: u16) {
        self.params.retain(|(bound, _)| *bound != number);
        self.deferred.retain(|d| d.number != number);
    }

    pub fn parameter_count(&self) -> usize {
        let mut count = 0i16;
        unsafe { (self.connection.api.SQLNumParams)(self.handle, &mut count) };
        usize::try_from(count).unwrap_or(0)
    }

    pub fn column_count(&self) -> usize {
        let mut count = 0i16;
        unsafe { (self.connection.api.SQLNumResultCols)(self.handle, &mut count) };
        usize::try_from(count).unwrap_or(0)
    }

    pub fn row_count(&self) -> i64 {
        let mut count = -1isize;
        unsafe { (self.connection.api.SQLRowCount)(self.handle, &mut count) };
        count as i64
    }

    pub fn describe_parameter(&self, number: u16) -> (i16, Param) {
        let mut param = Param::default();
        let mut nullable = 0i16;
        // Each result has its own place.
        let code = unsafe {
            (self.connection.api.SQLDescribeParam)(
                self.handle,
                number,
                &mut param.kind,
                &mut param.precision,
                &mut param.scale,
                &mut nullable,
            )
        };
        (code, param)
    }

    pub fn describe_column(&self, number: u16) -> (i16, Column) {
        let mut name = [0u8; 256];
        let (mut length, mut kind, mut digits, mut nullable) = (0i16, 0i16, 0i16, 0i16);
        let mut size = 0usize;
        // The name's buffer is as long as said.
        let code = unsafe {
            (self.connection.api.SQLDescribeCol)(
                self.handle,
                number,
                name.as_mut_ptr(),
                name.len() as i16 - 1,
                &mut length,
                &mut kind,
                &mut size,
                &mut digits,
                &mut nullable,
            )
        };
        (code, Column { name: written(&name, length), kind, size })
    }

    pub fn column_number(&self, column: u16, field: u16) -> (i16, i64) {
        let mut value = 0isize;
        // No text is asked for.
        let code = unsafe {
            (self.connection.api.SQLColAttribute)(
                self.handle,
                column,
                field,
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                &mut value,
            )
        };
        (code, value as i64)
    }

    pub fn column_text(&self, column: u16, field: u16) -> (i16, Vec<u8>) {
        let mut buffer = [0u8; 256];
        let mut length = 0i16;
        // The buffer is as long as said.
        let code = unsafe {
            (self.connection.api.SQLColAttribute)(
                self.handle,
                column,
                field,
                buffer.as_mut_ptr().cast(),
                buffer.len() as i16 - 1,
                &mut length,
                ptr::null_mut(),
            )
        };
        (code, c_text(&buffer))
    }

    /// Has the rows' values of a column written as text into a buffer of
    /// `size` bytes, one of them for the NUL.
    pub fn bind_column(&mut self, column: u16, kind: i16, size: usize) -> i16 {
        let buffer = Buffer::new(vec![0; size], 0);
        // The buffer is kept until the column is unbound.
        let code = unsafe {
            (self.connection.api.SQLBindCol)(
                self.handle,
                column,
                kind,
                buffer.data.cast(),
                buffer.data.len() as isize,
                buffer.indicator,
            )
        };
        // A binding that failed leaves the one before it in place.
        if succeeded(code) {
            self.columns.retain(|(bound, _)| *bound != column);
            self.columns.push((column, buffer));
        }
        code
    }

    /// The length or indicator and the buffer of a bound column.
    pub fn bound_column(&self, column: u16) -> Option<(isize, &[u8])> {
        self.columns.iter().find(|(bound, _)| *bound == column).map(|(_, buffer)| buffer.read())
    }

    pub fn unbind_columns(&mut self) {
        // The driver forgets the buffers before they are freed.
        unsafe { (self.connection.api.SQLFreeStmt)(self.handle, FREE_UNBIND) };
        self.columns.clear();
    }

    /// Binds a parameter to a buffer of its own holding `data`, padded to
    /// `capacity` for a value coming back.
    #[allow(clippy::too_many_arguments)]
    pub fn bind_parameter(
        &mut self,
        number: u16,
        direction: i16,
        value_kind: i16,
        param: Param,
        mut data: Vec<u8>,
        capacity: usize,
        indicator: isize,
    ) -> i16 {
        // One byte more for the NUL a driver adds to text.
        data.resize(data.len().max(capacity) + 1, 0);
        let room = capacity as isize;
        let buffer = Buffer::new(data, indicator);
        // The buffer is at least `capacity` long and the indicator says how
        // much of it an input holds; both are kept until the parameters are
        // reset.
        let code = unsafe {
            (self.connection.api.SQLBindParameter)(
                self.handle,
                number,
                direction,
                value_kind,
                param.kind,
                param.precision,
                param.scale,
                buffer.data.cast(),
                room,
                buffer.indicator,
            )
        };
        if succeeded(code) {
            self.forget_parameter(number);
            self.params.push((number, buffer));
        }
        code
    }

    /// The length or indicator and the buffer of a bound parameter.
    pub fn parameter(&self, number: u16) -> Option<(isize, &[u8])> {
        self.params.iter().find(|(bound, _)| *bound == number).map(|(_, buffer)| buffer.read())
    }

    pub fn reset_parameters(&mut self) -> i16 {
        // The driver forgets the buffers before they are freed.
        let code = unsafe { (self.connection.api.SQLFreeStmt)(self.handle, FREE_RESET_PARAMS) };
        if succeeded(code) {
            self.params.clear();
            self.deferred.clear();
        }
        code
    }

    /// Closes a cursor that may not be open.
    pub fn close(&mut self) -> i16 {
        unsafe { (self.connection.api.SQLFreeStmt)(self.handle, FREE_CLOSE) }
    }

    /// Closes the open cursor, refusing if there is none.
    pub fn close_cursor(&mut self) -> i16 {
        unsafe { (self.connection.api.SQLCloseCursor)(self.handle) }
    }

    pub fn fetch(&mut self) -> i16 {
        // The columns' buffers are alive.
        unsafe { (self.connection.api.SQLFetch)(self.handle) }
    }

    pub fn fetch_scroll(&mut self, orientation: i16, offset: i64) -> i16 {
        unsafe { (self.connection.api.SQLFetchScroll)(self.handle, orientation, offset as isize) }
    }

    /// Reads the next part of a column into `buffer`: the code and the length
    /// or indicator.
    pub fn get_data(&mut self, column: u16, kind: i16, buffer: &mut [u8]) -> (i16, isize) {
        let mut indicator = 0isize;
        // The buffer is as long as said.
        let code = unsafe {
            (self.connection.api.SQLGetData)(
                self.handle,
                column,
                kind,
                buffer.as_mut_ptr().cast(),
                buffer.len() as isize,
                &mut indicator,
            )
        };
        (code, indicator)
    }

    pub fn more_results(&mut self) -> i16 {
        unsafe { (self.connection.api.SQLMoreResults)(self.handle) }
    }

    pub fn set_cursor_name(&mut self, name: &[u8]) -> i16 {
        let name = terminated(name);
        // NUL terminated.
        unsafe { (self.connection.api.SQLSetCursorName)(self.handle, name.as_ptr(), NTS) }
    }

    pub fn cursor_name(&self, room: usize) -> (i16, Vec<u8>) {
        let mut buffer = vec![0u8; room.min(i16::MAX as usize - 1) + 1];
        let mut length = 0i16;
        // The buffer is as long as said.
        let code = unsafe {
            (self.connection.api.SQLGetCursorName)(
                self.handle,
                buffer.as_mut_ptr(),
                (buffer.len() - 1) as i16,
                &mut length,
            )
        };
        (code, c_text(&buffer))
    }

    /// Makes the statement's result a list from the database's catalog. A
    /// name left out is passed as none at all.
    pub fn catalog(&mut self, which: Catalog, names: &[Option<&[u8]>]) -> i16 {
        let owned: Vec<Option<Vec<u8>>> = names.iter().map(|name| name.map(terminated)).collect();
        let part = |index: usize| match owned.get(index).and_then(Option::as_ref) {
            Some(text) => (text.as_ptr(), NTS),
            None => (ptr::null::<u8>(), 0),
        };
        let ((a, al), (b, bl), (c, cl)) = (part(0), part(1), part(2));
        let ((d, dl), (e, el), (f, fl)) = (part(3), part(4), part(5));
        let (api, handle) = (self.connection.api, self.handle);
        // Every name is NUL terminated or null with no length, and `owned`
        // outlives the call.
        unsafe {
            match which {
                Catalog::Tables => (api.SQLTables)(handle, a, al, b, bl, c, cl, d, dl),
                Catalog::Columns => (api.SQLColumns)(handle, a, al, b, bl, c, cl, d, dl),
                Catalog::ColumnPrivileges => (api.SQLColumnPrivileges)(handle, a, al, b, bl, c, cl, d, dl),
                Catalog::ForeignKeys => (api.SQLForeignKeys)(handle, a, al, b, bl, c, cl, d, dl, e, el, f, fl),
                Catalog::PrimaryKeys => (api.SQLPrimaryKeys)(handle, a, al, b, bl, c, cl),
                Catalog::ProcedureColumns => (api.SQLProcedureColumns)(handle, a, al, b, bl, c, cl, d, dl),
                Catalog::Procedures => (api.SQLProcedures)(handle, a, al, b, bl, c, cl),
                Catalog::TablePrivileges => (api.SQLTablePrivileges)(handle, a, al, b, bl, c, cl),
                Catalog::TypeInfo(kind) => (api.SQLGetTypeInfo)(handle, kind),
                Catalog::SpecialColumns { kind, scope, nullable } => {
                    (api.SQLSpecialColumns)(handle, kind, a, al, b, bl, c, cl, scope, nullable)
                }
                Catalog::Statistics { unique, accuracy } => {
                    (api.SQLStatistics)(handle, a, al, b, bl, c, cl, unique, accuracy)
                }
            }
        }
    }
}

impl Drop for Statement {
    fn drop(&mut self) {
        // Freed before the buffers, which are dropped after this.
        unsafe { (self.connection.api.SQLFreeHandle)(HANDLE_STMT, self.handle) };
    }
}
