//! The declarations of FreeTDS's DB-Library (`sybdb.h`) that are used, and
//! the loading of `libsybdb` while the program runs.

use blitz_library::Library;
use std::ffi::{c_char, c_int};
use std::sync::OnceLock;

pub enum LoginRec {}
pub enum DbProcess {}

#[repr(C)]
pub struct TypeInfo {
    pub precision: c_int,
    pub scale: c_int,
}

pub type ErrorHandler =
    unsafe extern "C" fn(*mut DbProcess, c_int, c_int, c_int, *mut c_char, *mut c_char) -> c_int;
pub type MessageHandler = unsafe extern "C" fn(
    *mut DbProcess,
    c_int,
    c_int,
    c_int,
    *mut c_char,
    *mut c_char,
    *mut c_char,
    c_int,
) -> c_int;

macro_rules! api {
    ($($name:ident: fn($($arg:ty),*) $(-> $out:ty)?;)*) => {
        /// The functions of the library, which stays loaded.
        pub struct Api {
            $(pub $name: unsafe extern "C" fn($($arg),*) $(-> $out)?,)*
            _library: Library,
        }

        impl Api {
            fn load() -> Option<Api> {
                // SAFETY: loading FreeTDS runs no code that asks anything of
                // us, and the declarations are those of its header.
                unsafe {
                    let library = Library::open(b"libsybdb.so.5").ok()?;
                    $(let $name = library.get(stringify!($name))?;)*
                    Some(Api { $($name,)* _library: library })
                }
            }
        }
    };
}

api! {
    dbinit: fn() -> c_int;
    dberrhandle: fn(ErrorHandler) -> Option<ErrorHandler>;
    dbmsghandle: fn(MessageHandler) -> Option<MessageHandler>;
    dblogin: fn() -> *mut LoginRec;
    dbloginfree: fn(*mut LoginRec);
    dbsetlname: fn(*mut LoginRec, *const c_char, c_int) -> c_int;
    dbsetlversion: fn(*mut LoginRec, u8) -> c_int;
    dbsetlogintime: fn(c_int) -> c_int;
    dbsettime: fn(c_int) -> c_int;
    tdsdbopen: fn(*mut LoginRec, *const c_char, c_int) -> *mut DbProcess;
    dbclose: fn(*mut DbProcess);
    dbsetopt: fn(*mut DbProcess, c_int, *const c_char, c_int) -> c_int;
    dbcmd: fn(*mut DbProcess, *const c_char) -> c_int;
    dbsqlexec: fn(*mut DbProcess) -> c_int;
    dbresults: fn(*mut DbProcess) -> c_int;
    dbnextrow: fn(*mut DbProcess) -> c_int;
    dbnumcols: fn(*mut DbProcess) -> c_int;
    dbcount: fn(*mut DbProcess) -> c_int;
    dbcanquery: fn(*mut DbProcess) -> c_int;
    dbcancel: fn(*mut DbProcess) -> c_int;
    dbdead: fn(*mut DbProcess) -> u8;
    dbcolname: fn(*mut DbProcess, c_int) -> *const c_char;
    dbcolsource: fn(*mut DbProcess, c_int) -> *const c_char;
    dbcollen: fn(*mut DbProcess, c_int) -> c_int;
    dbcoltype: fn(*mut DbProcess, c_int) -> c_int;
    dbcolutype: fn(*mut DbProcess, c_int) -> c_int;
    dbcoltypeinfo: fn(*mut DbProcess, c_int) -> *const TypeInfo;
    dbdata: fn(*mut DbProcess, c_int) -> *const u8;
    dbdatlen: fn(*mut DbProcess, c_int) -> c_int;
    dbconvert: fn(*mut DbProcess, c_int, *const u8, c_int, c_int, *mut u8, c_int) -> c_int;
    dbwillconvert: fn(c_int, c_int) -> u8;
    dbdatecrack: fn(*mut DbProcess, *mut i32, *const i32) -> c_int;
    dbversion: fn() -> *const c_char;
    dbtds: fn(*mut DbProcess) -> c_int;
}

/// The library, if this machine has it.
pub fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(|| {
        let api = Api::load()?;
        // SAFETY: the library is loaded; the handlers live as long as the
        // program.
        unsafe {
            if (api.dbinit)() == crate::FAIL {
                return None;
            }
            (api.dberrhandle)(crate::on_error);
            (api.dbmsghandle)(crate::on_message);
        }
        Some(api)
    })
    .as_ref()
}
