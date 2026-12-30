//! The functions that libpq has from version 17 on. They are looked up as the
//! program runs, so that it builds and starts with libpq 16, which lacks them.

use std::ffi::{c_char, c_int};
use std::sync::LazyLock;

use blitz_library::Library;

use crate::ffi::{PGconn, PGresult};

type SocketPoll = unsafe extern "C" fn(c_int, c_int, c_int, i64) -> c_int;
type ChangePassword = unsafe extern "C" fn(*mut PGconn, *const c_char, *const c_char) -> *mut PGresult;
type SetChunkedRowsMode = unsafe extern "C" fn(*mut PGconn, c_int) -> c_int;
type Close = unsafe extern "C" fn(*mut PGconn, *const c_char) -> *mut PGresult;

/// Each is None where the library loaded has no function of the name.
pub struct Late {
    pub socket_poll: Option<SocketPoll>,
    pub change_password: Option<ChangePassword>,
    pub set_chunked_rows_mode: Option<SetChunkedRowsMode>,
    pub close_prepared: Option<Close>,
    pub close_portal: Option<Close>,
}

pub static LATE: LazyLock<Late> = LazyLock::new(|| {
    // The library the program is linked with: opening it again gives the same.
    let library = Library::open(b"libpq.so.5").ok();
    // SAFETY: each type is the declaration of libpq-fe.h for the name it is
    // looked up by.
    unsafe {
        Late {
            socket_poll: library.and_then(|l| l.get("PQsocketPoll")),
            change_password: library.and_then(|l| l.get("PQchangePassword")),
            set_chunked_rows_mode: library.and_then(|l| l.get("PQsetChunkedRowsMode")),
            close_prepared: library.and_then(|l| l.get("PQclosePrepared")),
            close_portal: library.and_then(|l| l.get("PQclosePortal")),
        }
    }
});
