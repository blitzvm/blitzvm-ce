//! A safe face on the parts of libpq that the pgsql and pdo_pgsql extensions
//! use. Texts given to the library end at their first NUL byte, as they do in
//! PHP.

mod ffi;
mod late;

use late::LATE;

use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd};
use std::cell::{Cell, RefCell};
use std::ffi::{c_char, c_int, c_void, CStr, CString};

pub const CONNECTION_OK: i32 = 0;
pub const CONNECTION_BAD: i32 = 1;

pub const TRANSACTION_IDLE: i32 = 0;
pub const TRANSACTION_ACTIVE: i32 = 1;
pub const TRANSACTION_INTRANS: i32 = 2;
pub const TRANSACTION_INERROR: i32 = 3;

pub const EMPTY_QUERY: i32 = 0;
pub const COMMAND_OK: i32 = 1;
pub const TUPLES_OK: i32 = 2;
pub const COPY_OUT: i32 = 3;
pub const COPY_IN: i32 = 4;
pub const BAD_RESPONSE: i32 = 5;
pub const NONFATAL_ERROR: i32 = 6;
pub const FATAL_ERROR: i32 = 7;
pub const COPY_BOTH: i32 = 8;
pub const SINGLE_TUPLE: i32 = 9;
pub const TUPLES_CHUNK: i32 = 12;

fn c_text(bytes: &[u8]) -> CString {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    CString::new(&bytes[..end]).unwrap_or_default()
}

/// # Safety
/// `text` is null or a NUL-terminated string.
unsafe fn owned(text: *const c_char) -> Option<Vec<u8>> {
    // SAFETY: what the caller promises.
    (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_bytes().to_vec())
}

/// The version of the library, as a number like 180001.
pub fn library_version() -> i32 {
    // SAFETY: takes nothing.
    unsafe { ffi::PQlibVersion() }
}

/// The name of a result status.
pub fn status_name(status: i32) -> Vec<u8> {
    // SAFETY: any number gives a static text.
    unsafe { owned(ffi::PQresStatus(status)) }.unwrap_or_default()
}

/// The bytes a `bytea` in its text form stands for.
pub fn unescape_bytea(text: &[u8]) -> Option<Vec<u8>> {
    let text = c_text(text);
    let mut length = 0;
    // SAFETY: the text is terminated; the result is freed once, after copying.
    unsafe {
        let bytes = ffi::PQunescapeBytea(text.as_ptr().cast(), &mut length);
        if bytes.is_null() {
            return None;
        }
        let out = std::slice::from_raw_parts(bytes, length).to_vec();
        ffi::PQfreemem(bytes.cast());
        Some(out)
    }
}

/// One parameter of a statement.
pub enum Parameter {
    Null,
    Text(Vec<u8>),
    Binary(Vec<u8>),
}

/// Parameter values in the form the library wants them.
struct Parameters {
    pointers: Vec<*const c_char>,
    lengths: Vec<c_int>,
    formats: Vec<c_int>,
    _owned: Vec<Vec<u8>>,
}

impl Parameters {
    fn new(values: &[Parameter]) -> Parameters {
        let owned: Vec<Vec<u8>> = values
            .iter()
            .map(|value| match value {
                Parameter::Null => Vec::new(),
                Parameter::Text(bytes) => c_text(bytes).into_bytes_with_nul(),
                Parameter::Binary(bytes) => bytes.clone(),
            })
            .collect();
        let pointers = values
            .iter()
            .zip(&owned)
            .map(|(value, bytes)| match value {
                Parameter::Null => std::ptr::null(),
                _ => bytes.as_ptr().cast(),
            })
            .collect();
        let lengths = owned.iter().map(|b| b.len() as c_int).collect();
        let formats = values.iter().map(|v| c_int::from(matches!(v, Parameter::Binary(_)))).collect();
        Parameters { pointers, lengths, formats, _owned: owned }
    }

    fn count(&self) -> c_int {
        self.pointers.len() as c_int
    }
}

#[derive(Default)]
struct Notices(RefCell<Vec<Vec<u8>>>);

unsafe extern "C" fn keep_notice(context: *mut c_void, message: *const c_char) {
    // SAFETY: the context is the `Notices` of the connection, which outlives
    // it, and the message is terminated.
    unsafe {
        let notices = &*context.cast::<Notices>();
        if let Some(message) = owned(message) {
            notices.0.borrow_mut().push(message);
        }
    }
}

/// A notification from `NOTIFY`.
pub struct Notification {
    pub channel: Vec<u8>,
    pub pid: i32,
    pub payload: Vec<u8>,
}

/// One connection to a server.
pub struct Connection {
    raw: *mut ffi::PGconn,
    notices: Box<Notices>,
    trace: Cell<*mut libc::FILE>,
}

/// `escape_string` without a connection to take the encoding from.
pub fn escape_string_unconnected(text: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; text.len() * 2 + 1];
    // SAFETY: the buffer has room for every byte doubled and the end.
    let length = unsafe { ffi::PQescapeString(out.as_mut_ptr().cast(), text.as_ptr().cast(), text.len()) };
    out.truncate(length);
    out
}

/// `escape_bytea` without a connection.
pub fn escape_bytea_unconnected(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut length = 0;
    // SAFETY: the length is that of the bytes; the result is freed once.
    unsafe {
        let out = ffi::PQescapeBytea(bytes.as_ptr(), bytes.len(), &mut length);
        if out.is_null() {
            return None;
        }
        // The length counts the terminating zero.
        let copied = std::slice::from_raw_parts(out, length.saturating_sub(1)).to_vec();
        ffi::PQfreemem(out.cast());
        Some(copied)
    }
}

/// Whether rows can be asked for in chunks (libpq 17).
pub fn has_chunked_rows() -> bool {
    LATE.set_chunked_rows_mode.is_some()
}

/// Whether a prepared statement can be closed by the protocol (libpq 17).
pub fn has_close_prepared() -> bool {
    LATE.close_prepared.is_some()
}

/// Whether a cursor can be closed by the protocol (libpq 17).
pub fn has_close_portal() -> bool {
    LATE.close_portal.is_some()
}

// What `socket_poll` and `change_password` do without libpq's function is
// ported from `ext/pgsql/pgsql.c` of php-src 8.6, Copyright (c) The PHP Group
// and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).

/// Waits for a socket until the time given, -1 for ever, 0 not at all. libpq
/// 17 counts the time in microseconds since 1970. Without its function this
/// does what PHP built against an older libpq does, which counts in seconds
/// and answers with what `poll` saw.
pub fn socket_poll(socket: BorrowedFd<'_>, read: bool, write: bool, end_time: i64) -> i32 {
    if let Some(poll) = LATE.socket_poll {
        // SAFETY: the descriptor is open while it is borrowed.
        return unsafe { poll(socket.as_raw_fd(), c_int::from(read), c_int::from(write), end_time) };
    }
    if !read && !write {
        return 0;
    }
    // PHP passes the time on as an `int`.
    let end_time = i64::from(end_time as i32);
    let mut milliseconds = -1;
    if end_time != -1 {
        // SAFETY: no place to store the time is given.
        let now = i64::from(unsafe { libc::time(std::ptr::null_mut()) });
        milliseconds = if end_time > now { ((end_time - now) * 1000) as c_int } else { 0 };
    }
    let events = if read { libc::POLLIN } else { 0 } | if write { libc::POLLOUT } else { 0 };
    let mut entry = libc::pollfd { fd: socket.as_raw_fd(), events, revents: 0 };
    // SAFETY: one entry, as said.
    let ready = unsafe { libc::poll(&mut entry, 1, milliseconds) };
    if ready > 0 { entry.revents.into() } else { ready }
}

/// Methods that take nothing and give a number.
macro_rules! numbers {
    ($($name:ident = $function:ident;)*) => {
        impl Connection {
            $(pub fn $name(&self) -> i32 {
                // SAFETY: the connection is live.
                unsafe { ffi::$function(self.raw) }
            })*
        }
    };
}

numbers! {
    status = PQstatus;
    transaction_status = PQtransactionStatus;
    socket = PQsocket;
    backend_pid = PQbackendPID;
    protocol_version = PQprotocolVersion;
    server_version_number = PQserverVersion;
    client_encoding = PQclientEncoding;
    connect_poll = PQconnectPoll;
    reset_start = PQresetStart;
    reset_poll = PQresetPoll;
    is_busy = PQisBusy;
    consume_input = PQconsumeInput;
    is_nonblocking = PQisnonblocking;
    flush = PQflush;
    single_row_mode = PQsetSingleRowMode;
    end_copy = PQendcopy;
}

/// Methods that take nothing and give a text.
macro_rules! texts {
    ($($name:ident = $function:ident;)*) => {
        impl Connection {
            $(pub fn $name(&self) -> Option<Vec<u8>> {
                // SAFETY: the connection is live and the text is copied at once.
                unsafe { owned(ffi::$function(self.raw)) }
            })*
        }
    };
}

texts! {
    database = PQdb;
    host = PQhost;
    port = PQport;
    options = PQoptions;
    tty = PQtty;
    service = PQservice;
}

impl Connection {
    fn wrap(raw: *mut ffi::PGconn) -> Option<Connection> {
        if raw.is_null() {
            return None;
        }
        let notices = Box::<Notices>::default();
        let context = std::ptr::from_ref::<Notices>(&notices).cast_mut().cast();
        // SAFETY: the connection is live and the context is kept as long.
        unsafe { ffi::PQsetNoticeProcessor(raw, Some(keep_notice), context) };
        Some(Connection { raw, notices, trace: Cell::new(std::ptr::null_mut()) })
    }

    /// Connects, giving a connection even if that failed, to read why.
    pub fn open(conninfo: &[u8]) -> Option<Connection> {
        let conninfo = c_text(conninfo);
        // SAFETY: the text is terminated.
        Connection::wrap(unsafe { ffi::PQconnectdb(conninfo.as_ptr()) })
    }

    /// Starts connecting without waiting.
    pub fn start(conninfo: &[u8]) -> Option<Connection> {
        let conninfo = c_text(conninfo);
        // SAFETY: the text is terminated.
        Connection::wrap(unsafe { ffi::PQconnectStart(conninfo.as_ptr()) })
    }

    /// The messages the server has sent since the last call.
    pub fn take_notices(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.notices.0.borrow_mut())
    }

    pub fn error_message(&self) -> Vec<u8> {
        // SAFETY: the connection is live and the text is copied at once.
        unsafe { owned(ffi::PQerrorMessage(self.raw)) }.unwrap_or_default()
    }

    pub fn parameter_status(&self, name: &str) -> Option<Vec<u8>> {
        let name = c_text(name.as_bytes());
        // SAFETY: the connection is live, the name terminated.
        unsafe { owned(ffi::PQparameterStatus(self.raw, name.as_ptr())) }
    }

    pub fn reset(&self) {
        // SAFETY: the connection is live.
        unsafe { ffi::PQreset(self.raw) }
    }

    pub fn client_encoding_name(&self) -> Vec<u8> {
        // SAFETY: any number gives a static text.
        unsafe { owned(ffi::pg_encoding_to_char(self.client_encoding())) }.unwrap_or_default()
    }

    pub fn set_client_encoding(&self, name: &[u8]) -> i32 {
        let name = c_text(name);
        // SAFETY: the connection is live, the name terminated.
        unsafe { ffi::PQsetClientEncoding(self.raw, name.as_ptr()) }
    }

    /// The setting before.
    pub fn set_error_verbosity(&self, verbosity: i32) -> i32 {
        // SAFETY: the connection is live.
        unsafe { ffi::PQsetErrorVerbosity(self.raw, verbosity) }
    }

    pub fn set_error_context_visibility(&self, visibility: i32) -> i32 {
        // SAFETY: the connection is live.
        unsafe { ffi::PQsetErrorContextVisibility(self.raw, visibility) }
    }

    pub fn set_nonblocking(&self, nonblocking: bool) -> i32 {
        // SAFETY: the connection is live.
        unsafe { ffi::PQsetnonblocking(self.raw, c_int::from(nonblocking)) }
    }

    /// 0 also without chunked rows.
    pub fn chunked_rows_mode(&self, size: i32) -> i32 {
        // SAFETY: the connection is live.
        LATE.set_chunked_rows_mode.map_or(0, |set| unsafe { set(self.raw, size) })
    }

    pub fn exec(&self, query: &[u8]) -> Option<QueryResult> {
        let query = c_text(query);
        // SAFETY: the connection is live, the text terminated.
        QueryResult::wrap(unsafe { ffi::PQexec(self.raw, query.as_ptr()) })
    }

    pub fn exec_params(&self, query: &[u8], values: &[Parameter]) -> Option<QueryResult> {
        let (query, p) = (c_text(query), Parameters::new(values));
        // SAFETY: the arrays have `count` entries and live through the call.
        QueryResult::wrap(unsafe {
            ffi::PQexecParams(
                self.raw,
                query.as_ptr(),
                p.count(),
                std::ptr::null(),
                p.pointers.as_ptr(),
                p.lengths.as_ptr(),
                p.formats.as_ptr(),
                0,
            )
        })
    }

    /// `types` may be empty, leaving the server to decide.
    pub fn prepare(&self, name: &[u8], query: &[u8], types: &[u32]) -> Option<QueryResult> {
        let (name, query) = (c_text(name), c_text(query));
        let list = if types.is_empty() { std::ptr::null() } else { types.as_ptr() };
        // SAFETY: the list has as many entries as said.
        QueryResult::wrap(unsafe {
            ffi::PQprepare(self.raw, name.as_ptr(), query.as_ptr(), types.len() as c_int, list)
        })
    }

    pub fn exec_prepared(&self, name: &[u8], values: &[Parameter]) -> Option<QueryResult> {
        let (name, p) = (c_text(name), Parameters::new(values));
        // SAFETY: the arrays have `count` entries and live through the call.
        QueryResult::wrap(unsafe {
            ffi::PQexecPrepared(
                self.raw,
                name.as_ptr(),
                p.count(),
                p.pointers.as_ptr(),
                p.lengths.as_ptr(),
                p.formats.as_ptr(),
                0,
            )
        })
    }

    pub fn send_query(&self, query: &[u8]) -> i32 {
        let query = c_text(query);
        // SAFETY: the connection is live, the text terminated.
        unsafe { ffi::PQsendQuery(self.raw, query.as_ptr()) }
    }

    pub fn send_query_params(&self, query: &[u8], values: &[Parameter]) -> i32 {
        let (query, p) = (c_text(query), Parameters::new(values));
        // SAFETY: the arrays have `count` entries and live through the call.
        unsafe {
            ffi::PQsendQueryParams(
                self.raw,
                query.as_ptr(),
                p.count(),
                std::ptr::null(),
                p.pointers.as_ptr(),
                p.lengths.as_ptr(),
                p.formats.as_ptr(),
                0,
            )
        }
    }

    pub fn send_prepare(&self, name: &[u8], query: &[u8]) -> i32 {
        let (name, query) = (c_text(name), c_text(query));
        // SAFETY: the connection is live, the texts terminated.
        unsafe { ffi::PQsendPrepare(self.raw, name.as_ptr(), query.as_ptr(), 0, std::ptr::null()) }
    }

    pub fn send_query_prepared(&self, name: &[u8], values: &[Parameter]) -> i32 {
        let (name, p) = (c_text(name), Parameters::new(values));
        // SAFETY: the arrays have `count` entries and live through the call.
        unsafe {
            ffi::PQsendQueryPrepared(
                self.raw,
                name.as_ptr(),
                p.count(),
                p.pointers.as_ptr(),
                p.lengths.as_ptr(),
                p.formats.as_ptr(),
                0,
            )
        }
    }

    /// None also where the library has no function for it.
    pub fn close_prepared(&self, name: &[u8]) -> Option<QueryResult> {
        let (close, name) = (LATE.close_prepared?, c_text(name));
        // SAFETY: the connection is live, the name terminated.
        QueryResult::wrap(unsafe { close(self.raw, name.as_ptr()) })
    }

    /// None also where the library has no function for it.
    pub fn close_portal(&self, name: &[u8]) -> Option<QueryResult> {
        let (close, name) = (LATE.close_portal?, c_text(name));
        // SAFETY: the connection is live, the name terminated.
        QueryResult::wrap(unsafe { close(self.raw, name.as_ptr()) })
    }

    /// Waits until the server has sent something, or for so many
    /// milliseconds (without end if negative). False if nothing came.
    pub fn wait(&self, writable: bool, milliseconds: i32) -> bool {
        let events = if writable { libc::POLLOUT } else { libc::POLLIN };
        let mut poll = libc::pollfd { fd: self.socket(), events, revents: 0 };
        // SAFETY: one entry, as said.
        unsafe { libc::poll(&mut poll, 1, milliseconds) > 0 }
    }

    /// A descriptor of the connection's socket, of its own.
    pub fn socket_owned(&self) -> Option<OwnedFd> {
        let fd = self.socket();
        if fd < 0 {
            return None;
        }
        // SAFETY: the socket is open as long as the connection, borrowed here.
        unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned().ok()
    }

    pub fn change_password(&self, user: &[u8], password: &[u8]) -> Option<QueryResult> {
        let (user, password) = (c_text(user), c_text(password));
        if let Some(change) = LATE.change_password {
            // SAFETY: the connection is live, the texts terminated.
            return QueryResult::wrap(unsafe { change(self.raw, user.as_ptr(), password.as_ptr()) });
        }
        // As PHP built without the function: the password is encrypted as the
        // server is set to and sent in an `ALTER USER`.
        // SAFETY: the connection is live, the texts terminated; the result is
        // copied and freed once.
        let encrypted = unsafe {
            let out = ffi::PQencryptPasswordConn(self.raw, password.as_ptr(), user.as_ptr(), std::ptr::null());
            let copied = owned(out)?;
            ffi::PQfreemem(out.cast());
            copied
        };
        let password = self.escape_literal(&encrypted)?;
        let user = self.escape_identifier(user.as_bytes())?;
        self.exec(&[&b"ALTER USER "[..], &user, b" PASSWORD ", &password].concat())
    }

    /// The next result of what was sent, None after the last.
    pub fn get_result(&self) -> Option<QueryResult> {
        // SAFETY: the connection is live.
        QueryResult::wrap(unsafe { ffi::PQgetResult(self.raw) })
    }

    /// Asks the server to drop the running query; the reason if it cannot be
    /// asked.
    pub fn cancel(&self) -> Result<(), Vec<u8>> {
        // SAFETY: the buffer is as long as said; the handle is freed once.
        unsafe {
            let cancel = ffi::PQgetCancel(self.raw);
            if cancel.is_null() {
                return Err(Vec::new());
            }
            let mut error: [c_char; 256] = [0; 256];
            let done = ffi::PQcancel(cancel, error.as_mut_ptr(), error.len() as c_int);
            ffi::PQfreeCancel(cancel);
            if done == 0 { Err(owned(error.as_ptr()).unwrap_or_default()) } else { Ok(()) }
        }
    }

    pub fn notification(&self) -> Option<Notification> {
        // SAFETY: the structure is read while it lives and freed once.
        unsafe {
            let raw = ffi::PQnotifies(self.raw);
            if raw.is_null() {
                return None;
            }
            let found = Notification {
                channel: owned((*raw).relname).unwrap_or_default(),
                pid: (*raw).be_pid,
                payload: owned((*raw).extra).unwrap_or_default(),
            };
            ffi::PQfreemem(raw.cast());
            Some(found)
        }
    }

    pub fn put_copy_data(&self, data: &[u8]) -> i32 {
        // SAFETY: the length is that of the data.
        unsafe { ffi::PQputCopyData(self.raw, data.as_ptr().cast(), data.len() as c_int) }
    }

    pub fn put_copy_end(&self, error: Option<&[u8]>) -> i32 {
        let error = error.map(c_text);
        // SAFETY: null or a terminated text.
        unsafe { ffi::PQputCopyEnd(self.raw, error.as_ref().map_or(std::ptr::null(), |e| e.as_ptr())) }
    }

    /// The next row of a `COPY` to the client. The error is -1 at the end and
    /// -2 after a failure, 0 when it would have to wait.
    pub fn get_copy_data(&self, nonblocking: bool) -> Result<Vec<u8>, i32> {
        // SAFETY: the buffer the library gives is copied and freed once.
        unsafe {
            let mut buffer = std::ptr::null_mut();
            let length = ffi::PQgetCopyData(self.raw, &mut buffer, c_int::from(nonblocking));
            if length <= 0 {
                return Err(length);
            }
            let data = std::slice::from_raw_parts(buffer.cast::<u8>(), length as usize).to_vec();
            ffi::PQfreemem(buffer.cast());
            Ok(data)
        }
    }

    /// Reads a line of a `COPY`: the text so far and what the library said.
    pub fn get_line(&self) -> (i32, Vec<u8>) {
        let mut buffer = vec![0u8; 8192];
        // SAFETY: the length is that of the buffer, which is left terminated.
        let status = unsafe { ffi::PQgetline(self.raw, buffer.as_mut_ptr().cast(), buffer.len() as c_int) };
        let end = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
        buffer.truncate(end);
        (status, buffer)
    }

    pub fn put_line(&self, line: &[u8]) -> i32 {
        let line = c_text(line);
        // SAFETY: the connection is live, the text terminated.
        unsafe { ffi::PQputline(self.raw, line.as_ptr()) }
    }

    /// The text made safe to stand between quotes, None if it is not valid in
    /// the connection's encoding.
    pub fn escape_string(&self, text: &[u8]) -> Option<Vec<u8>> {
        let mut out = vec![0u8; text.len() * 2 + 1];
        let mut error = 0;
        // SAFETY: the output has twice the input's length and one more.
        let length = unsafe {
            ffi::PQescapeStringConn(self.raw, out.as_mut_ptr().cast(), text.as_ptr().cast(), text.len(), &mut error)
        };
        out.truncate(length);
        (error == 0).then_some(out)
    }

    pub fn escape_bytea(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        let mut length = 0;
        // SAFETY: the result is copied without its NUL and freed once.
        unsafe {
            let out = ffi::PQescapeByteaConn(self.raw, bytes.as_ptr(), bytes.len(), &mut length);
            if out.is_null() {
                return None;
            }
            let copied = std::slice::from_raw_parts(out, length.saturating_sub(1)).to_vec();
            ffi::PQfreemem(out.cast());
            Some(copied)
        }
    }

    /// The text quoted as a literal.
    pub fn escape_literal(&self, text: &[u8]) -> Option<Vec<u8>> {
        // SAFETY: the length is that of the text; the result is freed once.
        unsafe {
            let out = ffi::PQescapeLiteral(self.raw, text.as_ptr().cast(), text.len());
            let copied = owned(out);
            ffi::PQfreemem(out.cast());
            copied
        }
    }

    /// The text quoted as a name.
    pub fn escape_identifier(&self, text: &[u8]) -> Option<Vec<u8>> {
        // SAFETY: the length is that of the text; the result is freed once.
        unsafe {
            let out = ffi::PQescapeIdentifier(self.raw, text.as_ptr().cast(), text.len());
            let copied = owned(out);
            ffi::PQfreemem(out.cast());
            copied
        }
    }

    /// Writes what passes between client and server to a file. False if the
    /// file cannot be opened.
    pub fn trace(&self, path: &[u8], mode: &[u8]) -> bool {
        let (path, mode) = (c_text(path), c_text(mode));
        self.untrace();
        // SAFETY: the texts are terminated; the file is kept until untrace.
        unsafe {
            let file = libc::fopen(path.as_ptr(), mode.as_ptr());
            if file.is_null() {
                return false;
            }
            self.trace.set(file);
            ffi::PQtrace(self.raw, file);
        }
        true
    }

    pub fn set_trace_flags(&self, flags: i32) {
        // SAFETY: the connection is live.
        unsafe { ffi::PQsetTraceFlags(self.raw, flags) }
    }

    pub fn untrace(&self) {
        let file = self.trace.replace(std::ptr::null_mut());
        if !file.is_null() {
            // SAFETY: the library stops writing before the file is closed.
            unsafe {
                ffi::PQuntrace(self.raw);
                libc::fclose(file);
            }
        }
    }

    /// Makes a large object; 0 if that did not work.
    pub fn large_create(&self, oid: Option<u32>) -> u32 {
        const READ_WRITE: c_int = 0x60000;
        // SAFETY: the connection is live.
        unsafe {
            match oid {
                Some(oid) => ffi::lo_create(self.raw, oid),
                None => ffi::lo_creat(self.raw, READ_WRITE),
            }
        }
    }

    pub fn large_open(&self, oid: u32, mode: i32) -> i32 {
        // SAFETY: the connection is live.
        unsafe { ffi::lo_open(self.raw, oid, mode) }
    }

    pub fn large_close(&self, descriptor: i32) -> i32 {
        // SAFETY: the connection is live.
        unsafe { ffi::lo_close(self.raw, descriptor) }
    }

    pub fn large_read(&self, descriptor: i32, length: usize) -> Option<Vec<u8>> {
        let mut buffer = vec![0u8; length];
        // SAFETY: the length is that of the buffer.
        let read = unsafe { ffi::lo_read(self.raw, descriptor, buffer.as_mut_ptr().cast(), length) };
        buffer.truncate(usize::try_from(read).ok()?);
        Some(buffer)
    }

    pub fn large_write(&self, descriptor: i32, data: &[u8]) -> i32 {
        // SAFETY: the length is that of the data.
        unsafe { ffi::lo_write(self.raw, descriptor, data.as_ptr().cast(), data.len()) }
    }

    pub fn large_seek(&self, descriptor: i32, offset: i64, whence: i32) -> i64 {
        // SAFETY: the connection is live.
        unsafe { ffi::lo_lseek64(self.raw, descriptor, offset, whence) }
    }

    pub fn large_tell(&self, descriptor: i32) -> i64 {
        // SAFETY: the connection is live.
        unsafe { ffi::lo_tell64(self.raw, descriptor) }
    }

    pub fn large_truncate(&self, descriptor: i32, length: i64) -> i32 {
        // SAFETY: the connection is live.
        unsafe { ffi::lo_truncate64(self.raw, descriptor, length) }
    }

    pub fn large_unlink(&self, oid: u32) -> i32 {
        // SAFETY: the connection is live.
        unsafe { ffi::lo_unlink(self.raw, oid) }
    }

    pub fn large_import(&self, path: &[u8], oid: Option<u32>) -> u32 {
        let path = c_text(path);
        // SAFETY: the connection is live, the path terminated.
        unsafe {
            match oid {
                Some(oid) => ffi::lo_import_with_oid(self.raw, path.as_ptr(), oid),
                None => ffi::lo_import(self.raw, path.as_ptr()),
            }
        }
    }

    pub fn large_export(&self, oid: u32, path: &[u8]) -> i32 {
        let path = c_text(path);
        // SAFETY: the connection is live, the path terminated.
        unsafe { ffi::lo_export(self.raw, oid, path.as_ptr()) }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.untrace();
        // SAFETY: the connection is closed once.
        unsafe { ffi::PQfinish(self.raw) }
    }
}

/// What the server answered to one command.
pub struct QueryResult {
    raw: *mut ffi::PGresult,
}

/// Methods that take nothing and give a number.
macro_rules! facts {
    ($($(#[$doc:meta])* $name:ident: $type:ty = $function:ident;)*) => {
        impl QueryResult {
            $($(#[$doc])* pub fn $name(&self) -> $type {
                // SAFETY: the result is live.
                unsafe { ffi::$function(self.raw) }
            })*
        }
    };
}

facts! {
    status: i32 = PQresultStatus;
    memory_size: usize = PQresultMemorySize;
    rows: i32 = PQntuples;
    columns: i32 = PQnfields;
    /// The OID of the row an `INSERT` made, or 0.
    oid: u32 = PQoidValue;
}

/// Methods that take a column and give a number.
macro_rules! column_facts {
    ($($name:ident: $type:ty = $function:ident;)*) => {
        impl QueryResult {
            $(pub fn $name(&self, column: i32) -> $type {
                // SAFETY: the library checks the column.
                unsafe { ffi::$function(self.raw, column) }
            })*
        }
    };
}

column_facts! {
    column_table: u32 = PQftable;
    column_type: u32 = PQftype;
    column_size: i32 = PQfsize;
    column_modifier: i32 = PQfmod;
}

impl QueryResult {
    fn wrap(raw: *mut ffi::PGresult) -> Option<QueryResult> {
        (!raw.is_null()).then_some(QueryResult { raw })
    }

    pub fn error_message(&self) -> Vec<u8> {
        // SAFETY: the text is copied at once.
        unsafe { owned(ffi::PQresultErrorMessage(self.raw)) }.unwrap_or_default()
    }

    /// A part of an error report, by its `PG_DIAG_*` letter.
    pub fn error_field(&self, field: u8) -> Option<Vec<u8>> {
        // SAFETY: the text is copied at once.
        unsafe { owned(ffi::PQresultErrorField(self.raw, c_int::from(field))) }
    }

    fn has_value(&self, row: i32, column: i32) -> bool {
        (0..self.rows()).contains(&row) && (0..self.columns()).contains(&column)
    }

    pub fn column_name(&self, column: i32) -> Vec<u8> {
        // SAFETY: the library gives null for a column there is not.
        unsafe { owned(ffi::PQfname(self.raw, column)) }.unwrap_or_default()
    }

    /// The column of that name, read as SQL reads names; -1 if there is none.
    pub fn column_number(&self, name: &[u8]) -> i32 {
        let name = c_text(name);
        // SAFETY: the name is terminated.
        unsafe { ffi::PQfnumber(self.raw, name.as_ptr()) }
    }

    pub fn is_null(&self, row: i32, column: i32) -> bool {
        // SAFETY: the place is in the result.
        !self.has_value(row, column) || unsafe { ffi::PQgetisnull(self.raw, row, column) } != 0
    }

    /// The bytes of a value; empty for NULL.
    pub fn value(&self, row: i32, column: i32) -> &[u8] {
        if !self.has_value(row, column) {
            return &[];
        }
        // SAFETY: the value lives as long as the result and has that length.
        unsafe {
            let length = ffi::PQgetlength(self.raw, row, column) as usize;
            std::slice::from_raw_parts(ffi::PQgetvalue(self.raw, row, column).cast(), length)
        }
    }

    pub fn command_status(&self) -> Vec<u8> {
        // SAFETY: the text is copied at once.
        unsafe { owned(ffi::PQcmdStatus(self.raw)) }.unwrap_or_default()
    }

    /// The rows the command changed.
    pub fn command_tuples(&self) -> i64 {
        // SAFETY: the text is copied at once.
        let text = unsafe { owned(ffi::PQcmdTuples(self.raw)) }.unwrap_or_default();
        String::from_utf8_lossy(&text).parse().unwrap_or(0)
    }
}

impl Drop for QueryResult {
    fn drop(&mut self) {
        // SAFETY: the result is freed once.
        unsafe { ffi::PQclear(self.raw) }
    }
}
