//! The functions of unixODBC that are used, looked up in libodbc.so.2 when
//! first asked for. The declarations follow the ODBC headers: SQLSMALLINT is
//! `i16`, SQLINTEGER `i32`, SQLLEN `isize`, SQLULEN `usize`.

#![allow(non_snake_case)]

use blitz_library::Library;
use std::ffi::c_void;
use std::sync::OnceLock;

pub type Handle = *mut c_void;

macro_rules! functions {
    ($($name:ident($($argument:ty),*);)*) => {
        pub struct Api {
            $(pub $name: unsafe extern "system" fn($($argument),*) -> i16,)*
            /// Keeps the functions above loaded.
            _library: Library,
        }

        fn load() -> Option<Api> {
            // Loading runs the library's initialisers; unixODBC's are safe to
            // run at any time.
            let library = Library::open(b"libodbc.so.2").ok()?;
            // Each symbol has the type the ODBC headers declare for it.
            $(let $name = unsafe {
                library.get::<unsafe extern "system" fn($($argument),*) -> i16>(stringify!($name))
            }?;)*
            Some(Api { $($name,)* _library: library })
        }
    };
}

functions! {
    SQLAllocHandle(i16, Handle, *mut Handle);
    SQLFreeHandle(i16, Handle);
    SQLSetEnvAttr(Handle, i32, *mut c_void, i32);
    SQLSetConnectAttr(Handle, i32, *mut c_void, i32);
    SQLGetConnectAttr(Handle, i32, *mut c_void, i32, *mut i32);
    SQLConnect(Handle, *const u8, i16, *const u8, i16, *const u8, i16);
    SQLDriverConnect(Handle, Handle, *const u8, i16, *mut u8, i16, *mut i16, u16);
    SQLDisconnect(Handle);
    SQLEndTran(i16, Handle, i16);
    SQLGetInfo(Handle, u16, *mut c_void, i16, *mut i16);
    SQLGetDiagRec(i16, Handle, i16, *mut u8, *mut i32, *mut u8, i16, *mut i16);
    SQLDataSources(Handle, u16, *mut u8, i16, *mut i16, *mut u8, i16, *mut i16);
    SQLSetStmtAttr(Handle, i32, *mut c_void, i32);
    SQLPrepare(Handle, *const u8, i32);
    SQLExecute(Handle);
    SQLParamData(Handle, *mut *mut c_void);
    SQLPutData(Handle, *mut c_void, isize);
    SQLExecDirect(Handle, *const u8, i32);
    SQLNumParams(Handle, *mut i16);
    SQLNumResultCols(Handle, *mut i16);
    SQLRowCount(Handle, *mut isize);
    SQLDescribeParam(Handle, u16, *mut i16, *mut usize, *mut i16, *mut i16);
    SQLDescribeCol(Handle, u16, *mut u8, i16, *mut i16, *mut i16, *mut usize, *mut i16, *mut i16);
    SQLColAttribute(Handle, u16, u16, *mut c_void, i16, *mut i16, *mut isize);
    SQLBindCol(Handle, u16, i16, *mut c_void, isize, *mut isize);
    SQLBindParameter(Handle, u16, i16, i16, i16, usize, i16, *mut c_void, isize, *mut isize);
    SQLFetch(Handle);
    SQLFetchScroll(Handle, i16, isize);
    SQLGetData(Handle, u16, i16, *mut c_void, isize, *mut isize);
    SQLFreeStmt(Handle, u16);
    SQLCloseCursor(Handle);
    SQLMoreResults(Handle);
    SQLSetCursorName(Handle, *const u8, i16);
    SQLGetCursorName(Handle, *mut u8, i16, *mut i16);
    SQLGetTypeInfo(Handle, i16);
    SQLTables(Handle, *const u8, i16, *const u8, i16, *const u8, i16, *const u8, i16);
    SQLColumns(Handle, *const u8, i16, *const u8, i16, *const u8, i16, *const u8, i16);
    SQLColumnPrivileges(Handle, *const u8, i16, *const u8, i16, *const u8, i16, *const u8, i16);
    SQLForeignKeys(Handle, *const u8, i16, *const u8, i16, *const u8, i16, *const u8, i16, *const u8, i16, *const u8, i16);
    SQLPrimaryKeys(Handle, *const u8, i16, *const u8, i16, *const u8, i16);
    SQLProcedureColumns(Handle, *const u8, i16, *const u8, i16, *const u8, i16, *const u8, i16);
    SQLProcedures(Handle, *const u8, i16, *const u8, i16, *const u8, i16);
    SQLSpecialColumns(Handle, u16, *const u8, i16, *const u8, i16, *const u8, i16, u16, u16);
    SQLStatistics(Handle, *const u8, i16, *const u8, i16, *const u8, i16, u16, u16);
    SQLTablePrivileges(Handle, *const u8, i16, *const u8, i16, *const u8, i16);
}

/// The library, or None where it is not installed.
pub fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(load).as_ref()
}
