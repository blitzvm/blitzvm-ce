//! The declarations of `icu.decl`, with the version in their link names.

#![allow(non_snake_case)]

use std::ffi::{c_char, c_int, c_void};

/// `UConverterToUnicodeArgs`.
#[repr(C)]
pub struct ToUnicodeArgs {
    pub size: u16,
    pub flush: i8,
    pub converter: *mut c_void,
    pub source: *const u8,
    pub source_limit: *const u8,
    pub target: *mut u16,
    pub target_limit: *const u16,
    pub offsets: *mut i32,
}

/// `UConverterFromUnicodeArgs`.
#[repr(C)]
pub struct FromUnicodeArgs {
    pub size: u16,
    pub flush: i8,
    pub converter: *mut c_void,
    pub source: *const u16,
    pub source_limit: *const u16,
    pub target: *mut u8,
    pub target_limit: *const u8,
    pub offsets: *mut i32,
}

/// `UConverterToUCallback`, null for none.
pub type ToUnicodeAction = Option<
    unsafe extern "C" fn(*const c_void, *mut ToUnicodeArgs, *const u8, i32, c_int, *mut c_int),
>;

/// `UConverterFromUCallback`, null for none.
pub type FromUnicodeAction = Option<
    unsafe extern "C" fn(*const c_void, *mut FromUnicodeArgs, *const u16, i32, i32, c_int, *mut c_int),
>;

/// `UIDNAInfo`.
#[repr(C)]
pub struct IdnaInfo {
    pub size: i16,
    pub transitional_different: i8,
    pub reserved_b3: i8,
    pub errors: u32,
    pub reserved_i2: i32,
    pub reserved_i3: i32,
}

/// `UParseError`.
#[repr(C)]
pub struct ParseError {
    pub line: i32,
    pub offset: i32,
    pub pre_context: [u16; 16],
    pub post_context: [u16; 16],
}

include!(concat!(env!("OUT_DIR"), "/icu.rs"));
