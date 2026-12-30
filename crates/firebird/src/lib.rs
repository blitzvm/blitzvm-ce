//! A safe face on the parts of the Firebird client library that the
//! pdo_firebird extension uses. The library is loaded when first asked for,
//! so that the program builds and runs without it.

mod ffi;
mod sqlda;

pub use sqlda::Sqlda;

use ffi::{Api, Handle, Quad, Status};
use std::cell::Cell;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::OnceLock;

pub const SQL_VARYING: i16 = 448;
pub const SQL_TEXT: i16 = 452;
pub const SQL_DOUBLE: i16 = 480;
pub const SQL_FLOAT: i16 = 482;
pub const SQL_LONG: i16 = 496;
pub const SQL_SHORT: i16 = 500;
pub const SQL_TIMESTAMP: i16 = 510;
pub const SQL_BLOB: i16 = 520;
pub const SQL_ARRAY: i16 = 540;
pub const SQL_TYPE_TIME: i16 = 560;
pub const SQL_TYPE_DATE: i16 = 570;
pub const SQL_INT64: i16 = 580;
pub const SQL_INT128: i16 = 32752;
pub const SQL_TIMESTAMP_TZ: i16 = 32754;
pub const SQL_TIME_TZ: i16 = 32756;
pub const SQL_DEC16: i16 = 32760;
pub const SQL_DEC34: i16 = 32762;
pub const SQL_BOOLEAN: i16 = 32764;

pub const STMT_INSERT: u8 = 2;
pub const STMT_UPDATE: u8 = 3;
pub const STMT_DELETE: u8 = 4;
pub const STMT_EXEC_PROCEDURE: u8 = 8;

const DSQL_CLOSE: u16 = 1;
const DSQL_DROP: u16 = 2;
const INFO_END: u8 = 1;
const INFO_TRUNCATED: u8 = 2;
const INFO_ERROR: u8 = 3;
const INFO_BLOB_TOTAL_LENGTH: u8 = 6;
const INFO_SQL_STMT_TYPE: u8 = 21;
const INFO_SQL_RECORDS: u8 = 23;
const INFO_REQ_SELECT_COUNT: u8 = 13;
const SEGMENT: isize = 335_544_366;
const SEGMENT_END: isize = 335_544_367;

fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        ["libfbclient.so.2", "libfbclient.so"].iter().find_map(|name| {
            // The client library of Firebird, whose initialisers have no
            // demands on the program.
            let library = blitz_library::Library::open(name.as_bytes()).ok()?;
            // SAFETY: it is that library.
            unsafe { Api::new(library) }
        })
    })
    .as_ref()
}

/// Whether the client library is on this machine.
pub fn available() -> bool {
    api().is_some()
}

/// What the library says went wrong.
#[derive(Debug, Default)]
pub struct Error {
    pub sqlcode: i32,
    /// The first code of the status vector.
    pub code: i64,
    pub sqlstate: String,
    /// All the messages, joined by spaces.
    pub message: Vec<u8>,
    /// The first message alone.
    pub first: Vec<u8>,
}

impl Error {
    fn text(message: &str) -> Error {
        Error { sqlcode: -999, sqlstate: "HY000".into(), message: message.into(), first: message.into(), code: 0 }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

type Vector = [Status; 20];

/// The error a status vector holds.
fn error(api: &Api, status: &Vector) -> Error {
    if status[0] != 1 || status[1] <= 0 {
        return Error::text("");
    }
    let mut message = Vec::new();
    let mut first = Vec::new();
    let mut next = status.as_ptr();
    let mut buffer = [0 as c_char; 512];
    while message.len() + 1 < buffer.len() {
        let room = (buffer.len() - message.len() - 1) as u32;
        // SAFETY: the buffer has `room` bytes and `next` walks the vector.
        let length = unsafe { (api.fb_interpret)(buffer.as_mut_ptr(), room, &mut next) };
        if length <= 0 {
            break;
        }
        // SAFETY: the library terminates what it wrote.
        let text = unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_bytes();
        if message.is_empty() {
            first = text.to_vec();
        }
        message.extend_from_slice(text);
        message.push(b' ');
    }
    message.pop();
    let mut state = [0 as c_char; 8];
    // SAFETY: a state is five characters and a NUL; the vector holds an error.
    let (sqlcode, sqlstate) = unsafe {
        (api.fb_sqlstate)(state.as_mut_ptr(), status.as_ptr());
        ((api.isc_sqlcode)(status.as_ptr()), CStr::from_ptr(state.as_ptr()).to_string_lossy().into_owned())
    };
    Error { sqlcode, code: status[1] as i64, sqlstate, message, first }
}

/// Makes one call that reports through a status vector.
fn call(function: impl FnOnce(&Api, *mut Status) -> Status) -> Result<()> {
    let api = api().ok_or_else(|| Error::text("the Firebird client library is not available"))?;
    let mut status: Vector = [0; 20];
    if function(api, status.as_mut_ptr()) == 0 {
        Ok(())
    } else {
        Err(error(api, &status))
    }
}

/// A connection with the transaction it has open.
pub struct Database {
    handle: Cell<Handle>,
    transaction: Cell<Handle>,
}

impl Database {
    /// Connects; `parameters` is a database parameter block.
    pub fn attach(name: &[u8], parameters: &[u8]) -> Result<Database> {
        let name = CString::new(name.split(|&b| b == 0).next().unwrap_or_default()).unwrap_or_default();
        let mut handle = 0;
        // SAFETY: the name is terminated and the block has the length given.
        call(|api, status| unsafe {
            (api.isc_attach_database)(
                status,
                0,
                name.as_ptr(),
                &mut handle,
                parameters.len() as i16,
                parameters.as_ptr().cast(),
            )
        })?;
        Ok(Database { handle: Cell::new(handle), transaction: Cell::new(0) })
    }

    pub fn detach(&self) -> Result<()> {
        let mut handle = self.handle.replace(0);
        if handle == 0 {
            return Ok(());
        }
        // SAFETY: the handle is this connection's, used no further.
        call(|api, status| unsafe { (api.isc_detach_database)(status, &mut handle) })
    }

    pub fn has_transaction(&self) -> bool {
        self.transaction.get() != 0
    }

    /// Starts a transaction; `parameters` is a transaction parameter block.
    pub fn start(&self, parameters: &[u8]) -> Result<()> {
        let mut handle = self.handle.get();
        let mut transaction = self.transaction.get();
        // SAFETY: one database follows, with the length and text of its block.
        let done = call(|api, status| unsafe {
            (api.isc_start_transaction)(
                status,
                &mut transaction,
                1,
                &mut handle as *mut Handle,
                parameters.len() as c_int,
                parameters.as_ptr(),
            )
        });
        self.transaction.set(transaction);
        done
    }

    fn end(&self, function: impl FnOnce(&Api, *mut Status, *mut Handle) -> Status) -> Result<()> {
        let mut transaction = self.transaction.get();
        let done = call(|api, status| function(api, status, &mut transaction));
        self.transaction.set(transaction);
        done
    }

    pub fn commit(&self) -> Result<()> {
        // SAFETY: the handles are the library's own; it refuses a stale one.
        self.end(|api, status, transaction| unsafe { (api.isc_commit_transaction)(status, transaction) })
    }

    /// Commits and keeps the transaction open.
    pub fn commit_retaining(&self) -> Result<()> {
        // SAFETY: as in `commit`.
        self.end(|api, status, transaction| unsafe { (api.isc_commit_retaining)(status, transaction) })
    }

    pub fn roll_back(&self) -> Result<()> {
        // SAFETY: as in `commit`.
        self.end(|api, status, transaction| unsafe { (api.isc_rollback_transaction)(status, transaction) })
    }

    pub fn ping(&self) -> bool {
        let mut handle = self.handle.get();
        // SAFETY: the handle is this connection's.
        call(|api, status| unsafe { (api.fb_ping)(status, &mut handle) }).is_ok()
    }

    /// The lines the server describes itself with.
    pub fn server_version(&self) -> Option<Vec<Vec<u8>>> {
        unsafe extern "C" fn line(lines: *mut c_void, text: *const c_char) {
            // SAFETY: `lines` is the vector passed below, and the text is
            // terminated.
            unsafe { (*lines.cast::<Vec<Vec<u8>>>()).push(CStr::from_ptr(text).to_bytes().to_vec()) }
        }
        let api = api()?;
        let mut lines: Vec<Vec<u8>> = Vec::new();
        let mut handle = self.handle.get();
        // SAFETY: the callback gets the vector, which outlives the call.
        let failed = unsafe { (api.isc_version)(&mut handle, line, (&raw mut lines).cast()) };
        (failed == 0).then_some(lines)
    }

    /// A new statement, not yet prepared.
    pub fn statement(&self) -> Result<Statement> {
        let mut database = self.handle.get();
        let mut handle = 0;
        // SAFETY: the handle is this connection's.
        call(|api, status| unsafe { (api.isc_dsql_allocate_statement)(status, &mut database, &mut handle) })?;
        Ok(Statement { handle })
    }

    /// The whole of a blob.
    pub fn read_blob(&self, id: [u8; 8]) -> Result<Vec<u8>> {
        let mut blob = self.blob(&mut quad(id), false)?;
        let data = blob.read();
        blob.close()?;
        data
    }

    /// Stores a new blob; what names it in the database.
    pub fn write_blob(&self, data: &[u8]) -> Result<[u8; 8]> {
        let mut id = Quad { high: 0, low: 0 };
        let mut blob = self.blob(&mut id, true)?;
        let written = blob.write(data);
        blob.close()?;
        written?;
        let mut bytes = [0; 8];
        bytes[..4].copy_from_slice(&id.high.to_ne_bytes());
        bytes[4..].copy_from_slice(&id.low.to_ne_bytes());
        Ok(bytes)
    }

    fn blob(&self, id: &mut Quad, create: bool) -> Result<Blob> {
        let mut database = self.handle.get();
        let mut transaction = self.transaction.get();
        let mut handle = 0;
        // SAFETY: the handles are this connection's and the id is writable.
        call(|api, status| unsafe {
            let open = if create { api.isc_create_blob } else { api.isc_open_blob };
            open(status, &mut database, &mut transaction, &mut handle, id)
        })?;
        Ok(Blob { handle })
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        let _ = self.detach();
    }
}

fn quad(id: [u8; 8]) -> Quad {
    Quad {
        high: i32::from_ne_bytes([id[0], id[1], id[2], id[3]]),
        low: u32::from_ne_bytes([id[4], id[5], id[6], id[7]]),
    }
}

/// An open blob.
struct Blob {
    handle: Handle,
}

/// The number in the bytes of an information block.
fn number(bytes: &[u8]) -> i64 {
    bytes.iter().rev().fold(0, |n, &b| (n << 8) | i64::from(b))
}

impl Blob {
    fn read(&mut self) -> Result<Vec<u8>> {
        let item = INFO_BLOB_TOTAL_LENGTH;
        let mut info = [0u8; 20];
        // SAFETY: one item is asked for and the buffer's length is given.
        call(|api, status| unsafe {
            (api.isc_blob_info)(status, &mut self.handle, 1, (&raw const item).cast(), 20, info.as_mut_ptr().cast())
        })?;
        let mut at = 0;
        let mut length = 0;
        while at < info.len() {
            let found = info[at];
            at += 1;
            if matches!(found, INFO_END | INFO_TRUNCATED | INFO_ERROR) || at + 2 > info.len() {
                return Err(Error::text("Couldn't determine BLOB size"));
            }
            let size = number(&info[at..at + 2]) as usize;
            if found == INFO_BLOB_TOTAL_LENGTH {
                let end = (at + 2 + size).min(info.len());
                length = number(&info[at + 2..end]) as usize;
                break;
            }
            at += size + 2;
        }
        let mut data = Vec::new();
        data.try_reserve_exact(length).map_err(|_| Error::text("Error reading from BLOB"))?;
        data.resize(length, 0);
        let mut done = 0;
        while done < length {
            let chunk = (length - done).min(usize::from(u16::MAX)) as u16;
            let mut got = 0;
            let mut status: Vector = [0; 20];
            let Some(api) = api() else { break };
            // SAFETY: `chunk` bytes are left in the buffer from `done`.
            let result = unsafe {
                (api.isc_get_segment)(
                    status.as_mut_ptr(),
                    &mut self.handle,
                    &mut got,
                    chunk,
                    data[done..].as_mut_ptr().cast(),
                )
            };
            done += usize::from(got.min(chunk));
            match result {
                0 | SEGMENT => {}
                SEGMENT_END => break,
                _ => return Err(Error::text("Error reading from BLOB")),
            }
        }
        // The server may send fewer bytes than the length it announced.
        data.truncate(done);
        Ok(data)
    }

    fn write(&mut self, data: &[u8]) -> Result<()> {
        for chunk in data.chunks(usize::from(u16::MAX)) {
            // SAFETY: the chunk has the length given.
            call(|api, status| unsafe {
                (api.isc_put_segment)(status, &mut self.handle, chunk.len() as u16, chunk.as_ptr().cast())
            })?;
        }
        Ok(())
    }

    fn close(mut self) -> Result<()> {
        // SAFETY: the handle is this blob's, used no further.
        call(|api, status| unsafe { (api.isc_close_blob)(status, &mut self.handle) })
    }
}

/// A statement handle. It must not be used after its database is detached,
/// which the library answers with an error.
pub struct Statement {
    handle: Handle,
}

impl Statement {
    /// Prepares the text in the database's transaction, and describes the
    /// columns it gives.
    pub fn prepare(&mut self, database: &Database, sql: &[u8], dialect: u16) -> Result<Sqlda> {
        let mut transaction = database.transaction.get();
        let mut text = sql.to_vec();
        text.push(0);
        // Without a length the text ends at its NUL.
        let length = u16::try_from(sql.len()).unwrap_or(0);
        let mut output = Sqlda::new(1);
        let pointer = output.pointer();
        // SAFETY: the text is terminated and the descriptor says its room.
        call(|api, status| unsafe {
            (api.isc_dsql_prepare)(
                status,
                &mut transaction,
                &mut self.handle,
                length,
                text.as_ptr().cast(),
                dialect,
                pointer,
            )
        })?;
        Ok(output)
    }

    /// The columns, all of them.
    pub fn describe(&mut self, count: usize) -> Result<Sqlda> {
        let mut output = Sqlda::new(count);
        let pointer = output.pointer();
        // SAFETY: the descriptor says its room.
        call(|api, status| unsafe { (api.isc_dsql_describe)(status, &mut self.handle, 1, pointer) })?;
        Ok(output)
    }

    /// The parameters.
    pub fn describe_parameters(&mut self) -> Result<Sqlda> {
        let mut input = Sqlda::new(1);
        let mut pointer = input.pointer();
        // SAFETY: the descriptor says its room.
        call(|api, status| unsafe { (api.isc_dsql_describe_bind)(status, &mut self.handle, 1, pointer) })?;
        if input.described() > 1 {
            input = Sqlda::new(input.described());
            pointer = input.pointer();
            // SAFETY: as above.
            call(|api, status| unsafe { (api.isc_dsql_describe_bind)(status, &mut self.handle, 1, pointer) })?;
        }
        Ok(input)
    }

    fn info(&mut self, item: u8, result: &mut [u8]) -> Result<()> {
        // SAFETY: one item is asked for and the buffer's length is given.
        call(|api, status| unsafe {
            (api.isc_dsql_sql_info)(
                status,
                &mut self.handle,
                1,
                (&raw const item).cast(),
                result.len() as i16,
                result.as_mut_ptr().cast(),
            )
        })
    }

    /// One of the `STMT_` numbers and others.
    pub fn statement_type(&mut self) -> Result<u8> {
        let mut result = [0; 8];
        self.info(INFO_SQL_STMT_TYPE, &mut result)?;
        Ok(result[3])
    }

    /// The rows the last execution inserted, updated and deleted; None if the
    /// library's answer cannot be read.
    pub fn affected_rows(&mut self) -> Result<Option<i64>> {
        let mut result = [0; 64];
        self.info(INFO_SQL_RECORDS, &mut result)?;
        let mut rows = 0;
        if result[0] != INFO_SQL_RECORDS {
            return Ok(Some(rows));
        }
        let size = number(&result[1..3]) as usize;
        if size > result.len() {
            return Ok(None);
        }
        let mut at = 3;
        while at + 3 <= size && result[at] != INFO_END {
            let length = number(&result[at + 1..at + 3]) as usize;
            if !matches!(length, 1 | 2 | 4) || at + 3 + length > result.len() {
                return Ok(None);
            }
            if result[at] != INFO_REQ_SELECT_COUNT {
                rows += number(&result[at + 3..at + 3 + length]);
            }
            at += length + 3;
        }
        Ok(Some(rows))
    }

    pub fn execute(&mut self, database: &Database, input: Option<&mut Sqlda>) -> Result<()> {
        let mut transaction = database.transaction.get();
        let input = input.map_or(std::ptr::null_mut(), Sqlda::pointer);
        // SAFETY: the descriptor's pointers lead into its own buffers, or are
        // null for values never given.
        let done = call(|api, status| unsafe {
            (api.isc_dsql_execute)(status, &mut transaction, &mut self.handle, 1, input)
        });
        database.transaction.set(transaction);
        done
    }

    /// Executes a statement that gives at most one row, at once.
    pub fn execute_returning(
        &mut self,
        database: &Database,
        input: Option<&mut Sqlda>,
        output: &mut Sqlda,
    ) -> Result<()> {
        let mut transaction = database.transaction.get();
        let input = input.map_or(std::ptr::null_mut(), Sqlda::pointer);
        let output = output.pointer();
        // SAFETY: as in `execute`; the output's buffers were allocated.
        let done = call(|api, status| unsafe {
            (api.isc_dsql_execute2)(status, &mut transaction, &mut self.handle, 1, input, output)
        });
        database.transaction.set(transaction);
        done
    }

    /// Reads the next row into the buffers; false after the last.
    pub fn fetch(&mut self, output: &mut Sqlda) -> Result<bool> {
        let api = api().ok_or_else(|| Error::text("the Firebird client library is not available"))?;
        let mut status: Vector = [0; 20];
        let pointer = output.pointer();
        // SAFETY: the descriptor's buffers were allocated to its lengths.
        let result = unsafe { (api.isc_dsql_fetch)(status.as_mut_ptr(), &mut self.handle, 1, pointer) };
        if result == 0 {
            Ok(true)
        } else if status[0] != 0 && status[1] != 0 {
            Err(error(api, &status))
        } else {
            Ok(false)
        }
    }

    fn free(&mut self, option: u16) -> Result<()> {
        // SAFETY: the handle is this statement's.
        call(|api, status| unsafe { (api.isc_dsql_free_statement)(status, &mut self.handle, option) })
    }

    pub fn close_cursor(&mut self) -> Result<()> {
        self.free(DSQL_CLOSE)
    }

    pub fn set_cursor_name(&mut self, name: &[u8]) -> Result<()> {
        let name = CString::new(name.split(|&b| b == 0).next().unwrap_or_default()).unwrap_or_default();
        // SAFETY: the name is terminated.
        call(|api, status| unsafe { (api.isc_dsql_set_cursor_name)(status, &mut self.handle, name.as_ptr(), 0) })
    }
}

impl Drop for Statement {
    fn drop(&mut self) {
        let _ = self.free(DSQL_DROP);
    }
}

/// The library's version, as it words it.
pub fn client_version() -> Vec<u8> {
    let mut buffer = [0 as c_char; 512];
    let Some(api) = api() else { return Vec::new() };
    // SAFETY: the library writes a short terminated text.
    unsafe {
        (api.isc_get_client_version)(buffer.as_mut_ptr());
        CStr::from_ptr(buffer.as_ptr()).to_bytes().to_vec()
    }
}

/// A date, a time or both, as a column holds it.
pub enum Moment {
    Date,
    Time,
    Timestamp,
}

/// The value of such a column written by `strftime`; empty if it does not fit.
pub fn format_moment(kind: Moment, data: &[u8], format: &[u8]) -> Vec<u8> {
    let Some(api) = api() else { return Vec::new() };
    let word = |at: usize| {
        data.get(at..at + 4).map_or(0, |b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
    };
    // SAFETY: a `tm` of zeros is valid, and the values are copied out aligned.
    let time = unsafe {
        let mut time: libc::tm = std::mem::zeroed();
        match kind {
            Moment::Date => (api.isc_decode_sql_date)(&(word(0) as i32), &mut time),
            Moment::Time => (api.isc_decode_sql_time)(&word(0), &mut time),
            Moment::Timestamp => (api.isc_decode_timestamp)(&[word(0), word(4)], &mut time),
        }
        time
    };
    let format = CString::new(format.split(|&b| b == 0).next().unwrap_or_default()).unwrap_or_default();
    let mut buffer = [0u8; 80];
    // SAFETY: the format is terminated and the buffer's length is given.
    let length = unsafe { libc::strftime(buffer.as_mut_ptr().cast(), buffer.len(), format.as_ptr(), &time) };
    buffer[..length].to_vec()
}
