//! A safe face on the parts of FreeTDS's DB-Library that pdo_dblib uses. The
//! library is loaded when first asked for; without it `available` is false and
//! no login can be made. Texts given to it end at their first NUL byte, as
//! they do in PHP.
//!
//! The library tells of errors through handlers that get no context of ours,
//! so what they hear is queued for the thread, and the caller takes it with
//! `take_events` after each call.

mod ffi;

use std::cell::RefCell;
use std::ffi::{c_char, c_int, CStr, CString};
use std::marker::PhantomData;

pub const FAIL: i32 = 0;
pub const SUCCEED: i32 = 1;
pub const NO_MORE_RESULTS: i32 = 2;
pub const NO_MORE_ROWS: i32 = -2;

/// What `Login::set_name` sets.
pub const USER: i32 = 2;
pub const PASSWORD: i32 = 3;
pub const APPLICATION: i32 = 5;
pub const CHARSET: i32 = 10;
pub const DATABASE: i32 = 14;

pub const TEXT_SIZE: i32 = 17;
pub const QUOTED_IDENTIFIER: i32 = 35;

/// The types of the server.
pub mod types {
    pub const IMAGE: i32 = 34;
    pub const TEXT: i32 = 35;
    pub const UNIQUE: i32 = 36;
    pub const VARBINARY: i32 = 37;
    pub const VARCHAR: i32 = 39;
    pub const DATETIME2: i32 = 42;
    pub const BINARY: i32 = 45;
    pub const CHAR: i32 = 47;
    pub const INT1: i32 = 48;
    pub const BIT: i32 = 50;
    pub const INT2: i32 = 52;
    pub const INT4: i32 = 56;
    pub const DATETIME4: i32 = 58;
    pub const REAL: i32 = 59;
    pub const MONEY: i32 = 60;
    pub const DATETIME: i32 = 61;
    pub const FLOAT8: i32 = 62;
    pub const DECIMAL: i32 = 106;
    pub const NUMERIC: i32 = 108;
    pub const MONEYN: i32 = 110;
    pub const MONEY4: i32 = 122;
    pub const INT8: i32 = 127;
}

/// What the handlers heard.
pub enum Event {
    Error { severity: i32, code: i32, os_code: i32, text: Option<Vec<u8>>, os_text: Option<Vec<u8>> },
    /// A message of the server that has a severity.
    Message(Vec<u8>),
}

thread_local! {
    static EVENTS: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
}

pub fn take_events() -> Vec<Event> {
    EVENTS.with(|events| std::mem::take(&mut *events.borrow_mut()))
}

/// # Safety
/// `text` is null or a NUL-terminated string.
unsafe fn owned(text: *const c_char) -> Option<Vec<u8>> {
    // SAFETY: what the caller promises.
    (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_bytes().to_vec())
}

fn c_text(bytes: &[u8]) -> CString {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    CString::new(&bytes[..end]).unwrap_or_default()
}

unsafe extern "C" fn on_error(
    _: *mut ffi::DbProcess,
    severity: c_int,
    code: c_int,
    os_code: c_int,
    text: *mut c_char,
    os_text: *mut c_char,
) -> c_int {
    // SAFETY: the library gives terminated strings or null.
    let event = unsafe { Event::Error { severity, code, os_code, text: owned(text), os_text: owned(os_text) } };
    EVENTS.with(|events| events.borrow_mut().push(event));
    // INT_CANCEL: the call that met the error fails.
    2
}

unsafe extern "C" fn on_message(
    _: *mut ffi::DbProcess,
    _number: c_int,
    _state: c_int,
    severity: c_int,
    text: *mut c_char,
    _server: *mut c_char,
    _procedure: *mut c_char,
    _line: c_int,
) -> c_int {
    if severity != 0 {
        // SAFETY: the library gives a terminated string or null.
        let text = unsafe { owned(text) }.unwrap_or_default();
        EVENTS.with(|events| events.borrow_mut().push(Event::Message(text)));
    }
    0
}

/// Whether this machine has the library.
pub fn available() -> bool {
    ffi::api().is_some()
}

/// The library's own name and version.
pub fn version() -> Vec<u8> {
    // SAFETY: gives a static text.
    ffi::api().and_then(|api| unsafe { owned((api.dbversion)()) }).unwrap_or_default()
}

/// Seconds a login may take, for every connection.
pub fn set_login_timeout(seconds: i32) {
    if let Some(api) = ffi::api() {
        // SAFETY: takes a number.
        unsafe { (api.dbsetlogintime)(seconds) };
    }
}

/// Seconds a command may take, for every connection.
pub fn set_timeout(seconds: i32) -> bool {
    // SAFETY: takes a number.
    ffi::api().is_some_and(|api| unsafe { (api.dbsettime)(seconds) } == SUCCEED)
}

pub fn will_convert(from: i32, to: i32) -> bool {
    // SAFETY: takes two numbers.
    ffi::api().is_some_and(|api| unsafe { (api.dbwillconvert)(from, to) } != 0)
}

/// What a connection is asked for with.
pub struct Login {
    api: &'static ffi::Api,
    record: *mut ffi::LoginRec,
}

impl Login {
    pub fn new() -> Option<Login> {
        let api = ffi::api()?;
        // SAFETY: takes nothing; null is checked.
        let record = unsafe { (api.dblogin)() };
        (!record.is_null()).then(|| Login { api, record })
    }

    pub fn set_version(&mut self, version: u8) -> bool {
        // SAFETY: the record is ours.
        unsafe { (self.api.dbsetlversion)(self.record, version) != FAIL }
    }

    /// Sets the user, the password and the like.
    pub fn set_name(&mut self, which: i32, value: &[u8]) -> bool {
        let value = c_text(value);
        // SAFETY: the record is ours; the library copies the text.
        unsafe { (self.api.dbsetlname)(self.record, value.as_ptr(), which) != FAIL }
    }

    pub fn open(&self, server: &[u8]) -> Option<Process> {
        let server = c_text(server);
        // SAFETY: the record is ours and the name terminated.
        let link = unsafe { (self.api.tdsdbopen)(self.record, server.as_ptr(), 0) };
        // Made only for a link there is: dropping one closes it, and the
        // library reports the closing of none as an error of its own.
        (!link.is_null()).then(|| Process { api: self.api, link })
    }
}

impl Drop for Login {
    fn drop(&mut self) {
        // SAFETY: freed once.
        unsafe { (self.api.dbloginfree)(self.record) };
    }
}

/// An open connection. Columns are numbered from 0 here.
pub struct Process {
    api: &'static ffi::Api,
    link: *mut ffi::DbProcess,
}

// SAFETY, for all the calls below: `link` is open until the drop, and the
// library answers a column number out of range with null or -1.
impl Process {
    pub fn set_option(&mut self, option: i32, value: &str) {
        let value = c_text(value.as_bytes());
        unsafe { (self.api.dbsetopt)(self.link, option, value.as_ptr(), -1) };
    }

    /// Adds to the batch that `execute` sends.
    pub fn command(&mut self, sql: &[u8]) -> bool {
        let sql = c_text(sql);
        unsafe { (self.api.dbcmd)(self.link, sql.as_ptr()) != FAIL }
    }

    pub fn execute(&mut self) -> bool {
        unsafe { (self.api.dbsqlexec)(self.link) != FAIL }
    }

    pub fn results(&mut self) -> i32 {
        unsafe { (self.api.dbresults)(self.link) }
    }

    pub fn next_row(&mut self) -> i32 {
        unsafe { (self.api.dbnextrow)(self.link) }
    }

    /// Drops the rows of the current result.
    pub fn cancel_query(&mut self) {
        unsafe { (self.api.dbcanquery)(self.link) };
    }

    /// Drops everything still to come.
    pub fn cancel(&mut self) {
        unsafe { (self.api.dbcancel)(self.link) };
    }

    pub fn is_dead(&self) -> bool {
        unsafe { (self.api.dbdead)(self.link) != 0 }
    }

    pub fn columns(&self) -> i32 {
        unsafe { (self.api.dbnumcols)(self.link) }
    }

    /// The rows the last command changed.
    pub fn count(&self) -> i32 {
        unsafe { (self.api.dbcount)(self.link) }
    }

    pub fn tds_version(&self) -> i32 {
        unsafe { (self.api.dbtds)(self.link) }
    }

    pub fn column_name(&self, column: usize) -> Vec<u8> {
        unsafe { owned((self.api.dbcolname)(self.link, number(column))) }.unwrap_or_default()
    }

    /// The table column a result column comes from.
    pub fn column_source(&self, column: usize) -> Vec<u8> {
        unsafe { owned((self.api.dbcolsource)(self.link, number(column))) }.unwrap_or_default()
    }

    pub fn column_length(&self, column: usize) -> i32 {
        unsafe { (self.api.dbcollen)(self.link, number(column)) }
    }

    pub fn column_type(&self, column: usize) -> i32 {
        unsafe { (self.api.dbcoltype)(self.link, number(column)) }
    }

    pub fn column_user_type(&self, column: usize) -> i32 {
        unsafe { (self.api.dbcolutype)(self.link, number(column)) }
    }

    /// The precision and scale of a column.
    pub fn column_precision(&self, column: usize) -> Option<(i32, i32)> {
        unsafe {
            let info = (self.api.dbcoltypeinfo)(self.link, number(column));
            info.as_ref().map(|info| (info.precision, info.scale))
        }
    }

    /// The value of a column of the current row; None for NULL.
    pub fn data(&self, column: usize) -> Option<Data<'_>> {
        let (start, length) = unsafe {
            ((self.api.dbdata)(self.link, number(column)), (self.api.dbdatlen)(self.link, number(column)))
        };
        (!start.is_null()).then_some(Data { api: self.api, link: self.link, start, length, row: PhantomData })
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: closed once.
        unsafe { (self.api.dbclose)(self.link) };
    }
}

fn number(column: usize) -> c_int {
    c_int::try_from(column + 1).unwrap_or(c_int::MAX)
}

/// Words of zeros after a copied value: more than the largest type of a fixed
/// size (`DBNUMERIC`).
const SOURCE_SPARE: usize = 8;

/// A value in the library's own buffer, there until the next row.
pub struct Data<'a> {
    api: &'static ffi::Api,
    link: *mut ffi::DbProcess,
    start: *const u8,
    length: c_int,
    row: PhantomData<&'a Process>,
}

/// The parts of a date and time: year, month from 1, day, hour, minute, second.
pub type DateParts = [i32; 6];

impl Data<'_> {
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the library says the value is this long, and the borrow of
        // the connection keeps the row in place.
        unsafe { std::slice::from_raw_parts(self.start, usize::try_from(self.length).unwrap_or(0)) }
    }

    /// A copy of the value for `dbconvert`, which reads as much as the type it
    /// is told says, not the length it is given: zeros follow the value, past
    /// the size of every type of a fixed size.
    fn source(&self) -> Vec<u64> {
        let bytes = self.bytes();
        let mut copy = vec![0u64; bytes.len() / 8 + SOURCE_SPARE];
        for (word, chunk) in copy.iter_mut().zip(bytes.chunks(8)) {
            let mut eight = [0; 8];
            eight[..chunk.len()].copy_from_slice(chunk);
            *word = u64::from_ne_bytes(eight);
        }
        copy
    }

    fn source_length(&self) -> c_int {
        self.length.max(0)
    }

    /// The value as text in a buffer of `capacity` bytes; None on failure.
    pub fn to_text(&self, from: i32, capacity: usize) -> Option<Vec<u8>> {
        let mut out = vec![0; capacity];
        let room = c_int::try_from(capacity).unwrap_or(c_int::MAX);
        let source = self.source();
        let (start, length) = (source.as_ptr().cast(), self.source_length());
        // SAFETY: the source is bounded (`source`); the library writes at most
        // `room` bytes.
        let written = unsafe {
            (self.api.dbconvert)(std::ptr::null_mut(), from, start, length, types::CHAR, out.as_mut_ptr(), room)
        };
        out.truncate(usize::try_from(written).ok()?);
        Some(out)
    }

    /// A decimal or money value as a double.
    pub fn to_double(&self, from: i32) -> f64 {
        let mut out = [0; 8];
        let source = self.source();
        let (start, length) = (source.as_ptr().cast(), self.source_length());
        // SAFETY: the source is bounded (`source`); a double takes eight bytes.
        unsafe {
            (self.api.dbconvert)(std::ptr::null_mut(), from, start, length, types::FLOAT8, out.as_mut_ptr(), -1);
        }
        f64::from_ne_bytes(out)
    }

    pub fn date_parts(&self, from: i32) -> DateParts {
        // Room for a DBDATETIME and a DBDATEREC, and more.
        let mut time = [0i32; 16];
        let mut parts = [0i32; 16];
        let source = self.source();
        let (start, length) = (source.as_ptr().cast(), self.source_length());
        // SAFETY: the source is bounded (`source`), and both buffers are larger
        // than what the library writes.
        unsafe {
            (self.api.dbconvert)(self.link, from, start, length, types::DATETIME, time.as_mut_ptr().cast(), -1);
            (self.api.dbdatecrack)(self.link, parts.as_mut_ptr(), time.as_ptr());
        }
        // dateyear, quarter, datemonth, datedmonth, datedyear, week,
        // datedweek, datehour, dateminute, datesecond.
        [parts[0], parts[2] + 1, parts[3], parts[7], parts[8], parts[9]]
    }
}
