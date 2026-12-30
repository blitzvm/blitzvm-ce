//! The declarations taken from libpq-fe.h, linked against the system's
//! libpq.so.5. Those of libpq 17 are not here but in `late`.

use std::ffi::{c_char, c_int, c_uint, c_void};

pub enum PGconn {}
pub enum PGresult {}
pub enum PGcancel {}

#[repr(C)]
pub struct PGnotify {
    pub relname: *mut c_char,
    pub be_pid: c_int,
    pub extra: *mut c_char,
}

pub type NoticeProcessor = unsafe extern "C" fn(*mut c_void, *const c_char);

#[link(name = "libpq.so.5", modifiers = "+verbatim")]
unsafe extern "C" {
    pub fn PQconnectdb(conninfo: *const c_char) -> *mut PGconn;
    pub fn PQconnectStart(conninfo: *const c_char) -> *mut PGconn;
    pub fn PQconnectPoll(conn: *mut PGconn) -> c_int;
    pub fn PQresetStart(conn: *mut PGconn) -> c_int;
    pub fn PQresetPoll(conn: *mut PGconn) -> c_int;
    pub fn PQisBusy(conn: *mut PGconn) -> c_int;
    pub fn PQconsumeInput(conn: *mut PGconn) -> c_int;
    pub fn PQflush(conn: *mut PGconn) -> c_int;
    pub fn PQsetSingleRowMode(conn: *mut PGconn) -> c_int;
    pub fn PQendcopy(conn: *mut PGconn) -> c_int;
    pub fn PQfinish(conn: *mut PGconn);
    pub fn PQreset(conn: *mut PGconn);
    pub fn PQuntrace(conn: *mut PGconn);
    pub fn PQfreeCancel(cancel: *mut PGcancel);
    pub fn PQstatus(conn: *const PGconn) -> c_int;
    pub fn PQtransactionStatus(conn: *const PGconn) -> c_int;
    pub fn PQsocket(conn: *const PGconn) -> c_int;
    pub fn PQescapeString(to: *mut c_char, from: *const c_char, length: usize) -> usize;
    pub fn PQescapeBytea(from: *const u8, length: usize, escaped: *mut usize) -> *mut u8;
    pub fn PQbackendPID(conn: *const PGconn) -> c_int;
    pub fn PQprotocolVersion(conn: *const PGconn) -> c_int;
    pub fn PQserverVersion(conn: *const PGconn) -> c_int;
    pub fn PQclientEncoding(conn: *const PGconn) -> c_int;
    pub fn PQisnonblocking(conn: *const PGconn) -> c_int;
    pub fn PQerrorMessage(conn: *const PGconn) -> *const c_char;
    pub fn PQdb(conn: *const PGconn) -> *const c_char;
    pub fn PQhost(conn: *const PGconn) -> *const c_char;
    pub fn PQport(conn: *const PGconn) -> *const c_char;
    pub fn PQoptions(conn: *const PGconn) -> *const c_char;
    pub fn PQtty(conn: *const PGconn) -> *const c_char;
    pub fn PQservice(conn: *const PGconn) -> *const c_char;
    pub fn PQparameterStatus(conn: *const PGconn, name: *const c_char) -> *const c_char;
    pub fn PQlibVersion() -> c_int;
    pub fn PQsetClientEncoding(conn: *mut PGconn, encoding: *const c_char) -> c_int;
    pub fn pg_encoding_to_char(encoding: c_int) -> *const c_char;
    pub fn PQsetErrorVerbosity(conn: *mut PGconn, value: c_int) -> c_int;
    pub fn PQsetErrorContextVisibility(conn: *mut PGconn, value: c_int) -> c_int;
    pub fn PQsetnonblocking(conn: *mut PGconn, value: c_int) -> c_int;
    pub fn PQsetTraceFlags(conn: *mut PGconn, value: c_int);
    pub fn PQsetNoticeProcessor(conn: *mut PGconn, processor: Option<NoticeProcessor>, context: *mut c_void) -> Option<NoticeProcessor>;
    pub fn PQexec(conn: *mut PGconn, query: *const c_char) -> *mut PGresult;
    pub fn PQexecParams(conn: *mut PGconn, query: *const c_char, count: c_int, types: *const c_uint, values: *const *const c_char, lengths: *const c_int, formats: *const c_int, result_format: c_int) -> *mut PGresult;
    pub fn PQprepare(conn: *mut PGconn, name: *const c_char, query: *const c_char, count: c_int, types: *const c_uint) -> *mut PGresult;
    pub fn PQexecPrepared(conn: *mut PGconn, name: *const c_char, count: c_int, values: *const *const c_char, lengths: *const c_int, formats: *const c_int, result_format: c_int) -> *mut PGresult;
    pub fn PQsendQuery(conn: *mut PGconn, query: *const c_char) -> c_int;
    pub fn PQsendQueryParams(conn: *mut PGconn, query: *const c_char, count: c_int, types: *const c_uint, values: *const *const c_char, lengths: *const c_int, formats: *const c_int, result_format: c_int) -> c_int;
    pub fn PQsendPrepare(conn: *mut PGconn, name: *const c_char, query: *const c_char, count: c_int, types: *const c_uint) -> c_int;
    pub fn PQsendQueryPrepared(conn: *mut PGconn, name: *const c_char, count: c_int, values: *const *const c_char, lengths: *const c_int, formats: *const c_int, result_format: c_int) -> c_int;
    pub fn PQgetResult(conn: *mut PGconn) -> *mut PGresult;
    pub fn PQgetCancel(conn: *mut PGconn) -> *mut PGcancel;
    pub fn PQcancel(cancel: *mut PGcancel, error: *mut c_char, size: c_int) -> c_int;
    pub fn PQnotifies(conn: *mut PGconn) -> *mut PGnotify;
    pub fn PQputCopyData(conn: *mut PGconn, buffer: *const c_char, length: c_int) -> c_int;
    pub fn PQputCopyEnd(conn: *mut PGconn, error: *const c_char) -> c_int;
    pub fn PQgetCopyData(conn: *mut PGconn, buffer: *mut *mut c_char, nonblocking: c_int) -> c_int;
    pub fn PQgetline(conn: *mut PGconn, buffer: *mut c_char, length: c_int) -> c_int;
    pub fn PQputline(conn: *mut PGconn, line: *const c_char) -> c_int;
    pub fn PQresultStatus(result: *const PGresult) -> c_int;
    pub fn PQntuples(result: *const PGresult) -> c_int;
    pub fn PQnfields(result: *const PGresult) -> c_int;
    pub fn PQresStatus(status: c_int) -> *const c_char;
    pub fn PQresultErrorMessage(result: *const PGresult) -> *const c_char;
    pub fn PQresultErrorField(result: *const PGresult, field: c_int) -> *const c_char;
    pub fn PQresultMemorySize(result: *const PGresult) -> usize;
    pub fn PQfname(result: *const PGresult, column: c_int) -> *const c_char;
    pub fn PQfnumber(result: *const PGresult, name: *const c_char) -> c_int;
    pub fn PQftable(result: *const PGresult, column: c_int) -> c_uint;
    pub fn PQftype(result: *const PGresult, column: c_int) -> c_uint;
    pub fn PQfsize(result: *const PGresult, column: c_int) -> c_int;
    pub fn PQfmod(result: *const PGresult, column: c_int) -> c_int;
    pub fn PQgetvalue(result: *const PGresult, row: c_int, column: c_int) -> *const c_char;
    pub fn PQgetlength(result: *const PGresult, row: c_int, column: c_int) -> c_int;
    pub fn PQgetisnull(result: *const PGresult, row: c_int, column: c_int) -> c_int;
    pub fn PQcmdStatus(result: *mut PGresult) -> *const c_char;
    pub fn PQcmdTuples(result: *mut PGresult) -> *const c_char;
    pub fn PQoidValue(result: *const PGresult) -> c_uint;
    pub fn PQclear(result: *mut PGresult);
    pub fn PQfreemem(memory: *mut c_void);
    pub fn PQescapeStringConn(conn: *mut PGconn, to: *mut c_char, from: *const c_char, length: usize, error: *mut c_int) -> usize;
    pub fn PQescapeByteaConn(conn: *mut PGconn, from: *const u8, length: usize, to_length: *mut usize) -> *mut u8;
    pub fn PQunescapeBytea(from: *const u8, to_length: *mut usize) -> *mut u8;
    pub fn PQescapeLiteral(conn: *mut PGconn, text: *const c_char, length: usize) -> *mut c_char;
    pub fn PQescapeIdentifier(conn: *mut PGconn, text: *const c_char, length: usize) -> *mut c_char;
    pub fn PQencryptPasswordConn(conn: *mut PGconn, password: *const c_char, user: *const c_char, algorithm: *const c_char) -> *mut c_char;
    pub fn PQtrace(conn: *mut PGconn, stream: *mut libc::FILE);
    pub fn lo_creat(conn: *mut PGconn, mode: c_int) -> c_uint;
    pub fn lo_create(conn: *mut PGconn, oid: c_uint) -> c_uint;
    pub fn lo_open(conn: *mut PGconn, oid: c_uint, mode: c_int) -> c_int;
    pub fn lo_close(conn: *mut PGconn, descriptor: c_int) -> c_int;
    pub fn lo_read(conn: *mut PGconn, descriptor: c_int, buffer: *mut c_char, length: usize) -> c_int;
    pub fn lo_write(conn: *mut PGconn, descriptor: c_int, buffer: *const c_char, length: usize) -> c_int;
    pub fn lo_lseek64(conn: *mut PGconn, descriptor: c_int, offset: i64, whence: c_int) -> i64;
    pub fn lo_tell64(conn: *mut PGconn, descriptor: c_int) -> i64;
    pub fn lo_truncate64(conn: *mut PGconn, descriptor: c_int, length: i64) -> c_int;
    pub fn lo_unlink(conn: *mut PGconn, oid: c_uint) -> c_int;
    pub fn lo_import(conn: *mut PGconn, path: *const c_char) -> c_uint;
    pub fn lo_import_with_oid(conn: *mut PGconn, path: *const c_char, oid: c_uint) -> c_uint;
    pub fn lo_export(conn: *mut PGconn, oid: c_uint, path: *const c_char) -> c_int;
}
