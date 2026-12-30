//! The System V calls that ext/shmop and ext/sysv* reach, with safe faces. An
//! error is the call's `errno`.

pub mod queue;
pub mod semaphore;
pub mod shared;

use std::ffi::CStr;
use std::os::raw::c_int;

pub use libc::{EAGAIN, EINTR, ENOMSG, IPC_CREAT, IPC_EXCL, IPC_NOWAIT, IPC_PRIVATE};

pub type Result<T> = std::result::Result<T, i32>;

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

/// What a call returned, or the error behind its `-1`.
fn check(result: c_int) -> Result<c_int> {
    if result < 0 { Err(errno()) } else { Ok(result) }
}

/// The C library's text for an error number.
pub fn strerror(error: i32) -> String {
    // SAFETY: strerror returns a string that lives at least until the next
    // call, and it is copied at once.
    unsafe { CStr::from_ptr(libc::strerror(error)) }.to_string_lossy().into_owned()
}
