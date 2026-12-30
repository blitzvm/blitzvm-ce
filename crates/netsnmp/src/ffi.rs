//! The parts of net-snmp's headers that are used, and the library's entry
//! points, found in the shared library as the program runs.
//!
//! The structures follow net-snmp 5.x (include/net-snmp/library/snmp_api.h
//! and types.h); only the members at their fronts are declared.

use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::sync::OnceLock;

/// The front of `netsnmp_session`; the library's structure is longer.
#[repr(C)]
pub struct SessionHead {
    pub version: c_long,
    pub retries: c_int,
    pub timeout: c_long,
    pub flags: c_ulong,
    pub subsession: *mut c_void,
    pub next: *mut c_void,
    pub peername: *mut c_char,
    pub remote_port: u16,
    pub localname: *mut c_char,
    pub local_port: u16,
    pub authenticator: *mut c_void,
    pub callback: *mut c_void,
    pub callback_magic: *mut c_void,
    pub s_errno: c_int,
    pub s_snmp_errno: c_int,
    pub sessid: c_long,
    pub community: *mut u8,
    pub community_len: usize,
}

/// The front of `netsnmp_pdu`.
#[repr(C)]
pub struct PduHead {
    pub version: c_long,
    pub command: c_int,
    pub reqid: c_long,
    pub msgid: c_long,
    pub transid: c_long,
    pub sessid: c_long,
    pub errstat: c_long,
    pub errindex: c_long,
}

/// The front of `netsnmp_variable_list`.
#[repr(C)]
pub struct VariableHead {
    pub next: *mut VariableHead,
    pub name: *const c_ulong,
    pub name_length: usize,
    pub kind: u8,
    pub value: *const c_void,
    pub value_length: usize,
}

/// `struct counter64`.
#[repr(C)]
pub struct Counter64 {
    pub high: c_ulong,
    pub low: c_ulong,
}

macro_rules! api {
    ($($name:ident: fn($($argument:ty),*) $(-> $result:ty)?;)*) => {
        // The names are the library's own, `generate_Ku` among them.
        #[allow(non_snake_case)]
        pub struct Api {
            $(pub $name: unsafe extern "C" fn($($argument),*) $(-> $result)?,)*
            /// Keeps the functions above mapped.
            _library: blitz_library::Library,
        }

        #[allow(non_snake_case)]
        fn load() -> Option<Api> {
            let names = ["libnetsnmp.so.40", "libnetsnmp.so.35", "libnetsnmp.so.30", "libnetsnmp.so"];
            // SAFETY: the library's initialisers are those of net-snmp, and
            // each symbol is given the type its header declares.
            unsafe {
                let library = names.iter().find_map(|name| blitz_library::Library::open(name.as_bytes()).ok())?;
                $(let $name = library.get(stringify!($name))?;)*
                Some(Api { $($name,)* _library: library })
            }
        }
    };
}

api! {
    init_snmp: fn(*const c_char);
    snmp_sess_init: fn(*mut SessionHead);
    snmp_parse_args: fn(c_int, *mut *mut c_char, *mut SessionHead, *const c_char, *const c_void) -> c_int;
    snmp_open: fn(*mut SessionHead) -> *mut SessionHead;
    snmp_close: fn(*mut SessionHead) -> c_int;
    snmp_synch_response: fn(*mut SessionHead, *mut PduHead, *mut *mut PduHead) -> c_int;
    snmp_pdu_create: fn(c_int) -> *mut PduHead;
    snmp_add_null_var: fn(*mut PduHead, *const c_ulong, usize) -> *mut VariableHead;
    snmp_add_var: fn(*mut PduHead, *const c_ulong, usize, c_char, *const c_char) -> c_int;
    snmp_fix_pdu: fn(*mut PduHead, c_int) -> *mut PduHead;
    snmp_free_pdu: fn(*mut PduHead);
    snmp_error: fn(*mut SessionHead, *mut c_int, *mut c_int, *mut *mut c_char);
    snmp_api_errstring: fn(c_int) -> *const c_char;
    snmp_errstring: fn(c_int) -> *const c_char;
    snprint_value: fn(*mut c_char, usize, *const c_ulong, usize, *const VariableHead) -> c_int;
    snprint_objid: fn(*mut c_char, usize, *const c_ulong, usize) -> c_int;
    snmp_parse_oid: fn(*const c_char, *mut c_ulong, *mut usize) -> *mut c_ulong;
    snmp_hex_to_binary: fn(*mut *mut u8, *mut usize, *mut usize, c_int, *const c_char) -> c_int;
    generate_Ku: fn(*const c_ulong, c_uint, *const u8, usize, *mut u8, *mut usize) -> c_int;
    netsnmp_ds_get_boolean: fn(c_int, c_int) -> c_int;
    netsnmp_ds_set_boolean: fn(c_int, c_int, c_int) -> c_int;
    netsnmp_ds_get_int: fn(c_int, c_int) -> c_int;
    netsnmp_ds_set_int: fn(c_int, c_int, c_int) -> c_int;
    netsnmp_ds_set_string: fn(c_int, c_int, *const c_char) -> c_int;
    netsnmp_register_loghandler: fn(c_int, c_int) -> *mut c_void;
    snmp_disable_log: fn();
    netsnmp_get_version: fn() -> *const c_char;
    read_mib: fn(*const c_char) -> *mut c_void;
    shutdown_mib: fn();
    netsnmp_init_mib: fn();
}

pub fn library() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(load).as_ref()
}
