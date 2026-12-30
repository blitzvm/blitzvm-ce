//! The functions of `ibase.h` that are used, looked up in the client library
//! at run time, and the layout of its descriptors.

use blitz_library::Library;
use std::ffi::{c_char, c_int, c_uint, c_ushort, c_void};

pub type Status = isize;
/// Database, transaction, statement and blob handles.
pub type Handle = c_uint;

#[repr(C)]
pub struct Quad {
    pub high: i32,
    pub low: u32,
}

#[repr(C)]
pub struct XsqlVar {
    pub sqltype: i16,
    pub sqlscale: i16,
    pub sqlsubtype: i16,
    pub sqllen: i16,
    pub sqldata: *mut u8,
    pub sqlind: *mut i16,
    pub sqlname_length: i16,
    pub sqlname: [u8; 32],
    pub relname_length: i16,
    pub relname: [u8; 32],
    pub ownname_length: i16,
    pub ownname: [u8; 32],
    pub aliasname_length: i16,
    pub aliasname: [u8; 32],
}

#[repr(C)]
pub struct Xsqlda {
    pub version: i16,
    pub sqldaid: [u8; 8],
    pub sqldabc: i32,
    pub sqln: i16,
    pub sqld: i16,
    pub sqlvar: [XsqlVar; 1],
}

pub type VersionCallback = unsafe extern "C" fn(*mut c_void, *const c_char);

macro_rules! functions {
    ($($name:ident: $signature:ty,)*) => {
        /// The loaded library and its functions.
        pub struct Api {
            $(pub $name: $signature,)*
            /// Keeps the functions above mapped.
            _library: Library,
        }

        impl Api {
            /// # Safety
            /// The library must be a Firebird client, whose functions have the
            /// signatures of `ibase.h`.
            pub unsafe fn new(library: Library) -> Option<Api> {
                // SAFETY: each name is looked up with its type in `ibase.h`.
                unsafe {
                    $(let $name = library.get::<$signature>(stringify!($name))?;)*
                    Some(Api { $($name,)* _library: library })
                }
            }
        }
    };
}

functions! {
    isc_attach_database: unsafe extern "C" fn(*mut Status, i16, *const c_char, *mut Handle, i16, *const c_char) -> Status,
    isc_detach_database: unsafe extern "C" fn(*mut Status, *mut Handle) -> Status,
    // After the count: for each database its handle, and the length and text
    // of the transaction's parameters.
    isc_start_transaction: unsafe extern "C" fn(*mut Status, *mut Handle, i16, ...) -> Status,
    isc_commit_transaction: unsafe extern "C" fn(*mut Status, *mut Handle) -> Status,
    isc_commit_retaining: unsafe extern "C" fn(*mut Status, *mut Handle) -> Status,
    isc_rollback_transaction: unsafe extern "C" fn(*mut Status, *mut Handle) -> Status,
    isc_dsql_allocate_statement: unsafe extern "C" fn(*mut Status, *mut Handle, *mut Handle) -> Status,
    isc_dsql_prepare: unsafe extern "C" fn(*mut Status, *mut Handle, *mut Handle, c_ushort, *const c_char, c_ushort, *mut Xsqlda) -> Status,
    isc_dsql_describe: unsafe extern "C" fn(*mut Status, *mut Handle, c_ushort, *mut Xsqlda) -> Status,
    isc_dsql_describe_bind: unsafe extern "C" fn(*mut Status, *mut Handle, c_ushort, *mut Xsqlda) -> Status,
    isc_dsql_sql_info: unsafe extern "C" fn(*mut Status, *mut Handle, i16, *const c_char, i16, *mut c_char) -> Status,
    isc_dsql_execute: unsafe extern "C" fn(*mut Status, *mut Handle, *mut Handle, c_ushort, *const Xsqlda) -> Status,
    isc_dsql_execute2: unsafe extern "C" fn(*mut Status, *mut Handle, *mut Handle, c_ushort, *const Xsqlda, *const Xsqlda) -> Status,
    isc_dsql_fetch: unsafe extern "C" fn(*mut Status, *mut Handle, c_ushort, *const Xsqlda) -> Status,
    isc_dsql_free_statement: unsafe extern "C" fn(*mut Status, *mut Handle, c_ushort) -> Status,
    isc_dsql_set_cursor_name: unsafe extern "C" fn(*mut Status, *mut Handle, *const c_char, c_ushort) -> Status,
    isc_open_blob: unsafe extern "C" fn(*mut Status, *mut Handle, *mut Handle, *mut Handle, *mut Quad) -> Status,
    isc_create_blob: unsafe extern "C" fn(*mut Status, *mut Handle, *mut Handle, *mut Handle, *mut Quad) -> Status,
    isc_get_segment: unsafe extern "C" fn(*mut Status, *mut Handle, *mut c_ushort, c_ushort, *mut c_char) -> Status,
    isc_put_segment: unsafe extern "C" fn(*mut Status, *mut Handle, c_ushort, *const c_char) -> Status,
    isc_blob_info: unsafe extern "C" fn(*mut Status, *mut Handle, i16, *const c_char, i16, *mut c_char) -> Status,
    isc_close_blob: unsafe extern "C" fn(*mut Status, *mut Handle) -> Status,
    isc_sqlcode: unsafe extern "C" fn(*const Status) -> i32,
    fb_interpret: unsafe extern "C" fn(*mut c_char, c_uint, *mut *const Status) -> i32,
    fb_sqlstate: unsafe extern "C" fn(*mut c_char, *const Status),
    fb_ping: unsafe extern "C" fn(*mut Status, *mut Handle) -> Status,
    isc_version: unsafe extern "C" fn(*mut Handle, VersionCallback, *mut c_void) -> c_int,
    isc_get_client_version: unsafe extern "C" fn(*mut c_char),
    isc_decode_sql_date: unsafe extern "C" fn(*const i32, *mut libc::tm),
    isc_decode_sql_time: unsafe extern "C" fn(*const u32, *mut libc::tm),
    isc_decode_timestamp: unsafe extern "C" fn(*const [u32; 2], *mut libc::tm),
}
