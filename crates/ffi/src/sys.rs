//! The declarations of libffi (ffi.h), linked against the system's
//! libffi.so.8.

use std::ffi::{c_int, c_uint, c_ushort, c_void};

#[repr(C)]
pub struct FfiType {
    pub size: usize,
    pub alignment: c_ushort,
    pub kind: c_ushort,
    pub elements: *mut *mut FfiType,
}

/// `ffi_cif`, with room for the fields some architectures add.
#[repr(C)]
pub struct FfiCif {
    abi: c_uint,
    nargs: c_uint,
    arg_types: *mut *mut FfiType,
    rtype: *mut FfiType,
    bytes: c_uint,
    flags: c_uint,
    extra: [u64; 4],
}

pub const FFI_OK: c_int = 0;
pub const FFI_TYPE_STRUCT: c_ushort = 13;

#[cfg(target_arch = "x86_64")]
pub const FFI_DEFAULT_ABI: c_uint = 2;
#[cfg(not(target_arch = "x86_64"))]
pub const FFI_DEFAULT_ABI: c_uint = 1;

/// More than `sizeof(ffi_closure)` anywhere.
pub const CLOSURE_SIZE: usize = 512;

pub type Trampoline = unsafe extern "C" fn(*mut FfiCif, *mut c_void, *mut *mut c_void, *mut c_void);

#[link(name = "libffi.so.8", modifiers = "+verbatim")]
unsafe extern "C" {
    pub static mut ffi_type_void: FfiType;
    pub static mut ffi_type_uint8: FfiType;
    pub static mut ffi_type_sint8: FfiType;
    pub static mut ffi_type_uint16: FfiType;
    pub static mut ffi_type_sint16: FfiType;
    pub static mut ffi_type_uint32: FfiType;
    pub static mut ffi_type_sint32: FfiType;
    pub static mut ffi_type_uint64: FfiType;
    pub static mut ffi_type_sint64: FfiType;
    pub static mut ffi_type_float: FfiType;
    pub static mut ffi_type_double: FfiType;
    pub static mut ffi_type_longdouble: FfiType;
    pub static mut ffi_type_pointer: FfiType;

    pub fn ffi_prep_cif(cif: *mut FfiCif, abi: c_uint, nargs: c_uint, rtype: *mut FfiType, atypes: *mut *mut FfiType) -> c_int;
    pub fn ffi_prep_cif_var(
        cif: *mut FfiCif,
        abi: c_uint,
        nfixed: c_uint,
        ntotal: c_uint,
        rtype: *mut FfiType,
        atypes: *mut *mut FfiType,
    ) -> c_int;
    pub fn ffi_call(cif: *mut FfiCif, function: *const c_void, rvalue: *mut c_void, avalue: *mut *mut c_void);
    pub fn ffi_closure_alloc(size: usize, code: *mut *mut c_void) -> *mut c_void;
    pub fn ffi_closure_free(closure: *mut c_void);
    pub fn ffi_prep_closure_loc(
        closure: *mut c_void,
        cif: *mut FfiCif,
        function: Trampoline,
        user_data: *mut c_void,
        code: *mut c_void,
    ) -> c_int;
}
