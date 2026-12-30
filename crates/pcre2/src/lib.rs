//! The part of the PCRE2 library (8-bit code units) that PHP's pcre extension
//! needs, behind a safe interface. This is a C binding: the one place with
//! `unsafe`.
//!
//! Functions bound, all from `pcre2-sys`:
//!
//! - compiling: `pcre2_compile`, `pcre2_code_free`, `pcre2_jit_compile`,
//!   `pcre2_pattern_info`, `pcre2_compile_context_create` and `_free`,
//!   `pcre2_set_compile_extra_options`, `pcre2_get_error_message`;
//! - matching: `pcre2_match`, `pcre2_match_data_create_from_pattern` and
//!   `_free`, `pcre2_get_ovector_count`, `pcre2_get_ovector_pointer`,
//!   `pcre2_get_mark`;
//! - limits and the JIT stack: `pcre2_match_context_create` and `_free`,
//!   `pcre2_set_match_limit`, `pcre2_set_depth_limit`,
//!   `pcre2_jit_stack_create`, `_assign` and `_free`.
//!
//! Why the lifetimes hold:
//!
//! - [`Code`], [`MatchData`] and [`MatchContext`] each own their pointers,
//!   free them once in `drop`, and are neither `Clone` nor `Copy`. The raw
//!   pointer fields also keep them off other threads.
//! - A compile context is used by one `pcre2_compile` call and freed there;
//!   the compiled pattern does not refer to it.
//! - The pattern text is copied into the compiled code, and the subject is
//!   read only during `pcre2_match`. No pointer into either is handed out:
//!   match offsets are numbers, and names and marks are copied.
//! - The mark points into the compiled pattern, so [`Code::exec`] copies it
//!   while the pattern is borrowed; [`MatchData`] may outlive the `Code`.
//! - The JIT stack belongs to its context, is assigned only while it exists,
//!   and is freed after the context.

use pcre2_sys as ffi;
use std::ffi::CStr;
use std::ptr::{self, NonNull};

pub use ffi::{
    PCRE2_ANCHORED, PCRE2_CASELESS, PCRE2_DOLLAR_ENDONLY, PCRE2_DOTALL, PCRE2_DUPNAMES,
    PCRE2_ERROR_BADOFFSET, PCRE2_ERROR_BADUTFOFFSET, PCRE2_ERROR_DEPTHLIMIT, PCRE2_ERROR_INTERNAL,
    PCRE2_ERROR_JIT_STACKLIMIT, PCRE2_ERROR_MATCHLIMIT, PCRE2_ERROR_UTF8_ERR1, PCRE2_ERROR_UTF8_ERR21,
    PCRE2_EXTENDED, PCRE2_EXTRA_CASELESS_RESTRICT, PCRE2_MULTILINE, PCRE2_NEVER_BACKSLASH_C,
    PCRE2_NO_AUTO_CAPTURE, PCRE2_NO_UTF_CHECK, PCRE2_NOTEMPTY_ATSTART, PCRE2_UCP, PCRE2_UNGREEDY, PCRE2_UTF,
    PCRE2_UNSET, PCRE2_ERROR_NOMATCH,
};

/// `\C` was used where it is not allowed (bindgen leaves the type unsigned).
pub const PCRE2_ERROR_BACKSLASH_C_CALLER_DISABLED: i32 = ffi::PCRE2_ERROR_BACKSLASH_C_CALLER_DISABLED as i32;

/// Why a pattern does not compile: PCRE2's error number and where.
pub struct CompileError {
    pub code: i32,
    pub offset: usize,
}

/// PCRE2's text for an error number.
pub fn error_message(code: i32) -> String {
    let mut buffer = [0u8; 256];
    // SAFETY: the buffer and its length belong together.
    let length = unsafe { ffi::pcre2_get_error_message_8(code, buffer.as_mut_ptr(), buffer.len()) };
    let length = usize::try_from(length).unwrap_or(0).min(buffer.len());
    String::from_utf8_lossy(&buffer[..length]).into_owned()
}

/// A compiled pattern.
pub struct Code(NonNull<ffi::pcre2_code_8>);

impl Code {
    pub fn compile(pattern: &[u8], options: u32, extra_options: u32) -> Result<Code, CompileError> {
        let mut code = 0;
        let mut offset = 0;
        // SAFETY: the pattern is given with its length; the context lives
        // until compiling is done.
        let compiled = unsafe {
            let context = ffi::pcre2_compile_context_create_8(ptr::null_mut());
            if !context.is_null() {
                ffi::pcre2_set_compile_extra_options_8(context, extra_options);
            }
            let compiled =
                ffi::pcre2_compile_8(pattern.as_ptr(), pattern.len(), options, &mut code, &mut offset, context);
            ffi::pcre2_compile_context_free_8(context);
            compiled
        };
        NonNull::new(compiled).map(Code).ok_or(CompileError { code, offset })
    }

    /// Compiles to machine code, which matching then uses.
    pub fn jit_compile(&self) {
        // SAFETY: the pointer is a compiled pattern. A failure leaves it
        // usable without machine code.
        unsafe { ffi::pcre2_jit_compile_8(self.0.as_ptr(), ffi::PCRE2_JIT_COMPLETE) };
    }

    fn info(&self, what: u32) -> u32 {
        let mut value: u32 = 0;
        // SAFETY: the items asked for here are all 32-bit numbers.
        unsafe { ffi::pcre2_pattern_info_8(self.0.as_ptr(), what, (&raw mut value).cast()) };
        value
    }

    /// The options it was compiled with, those written in the pattern included.
    pub fn options(&self) -> u32 {
        self.info(ffi::PCRE2_INFO_ALLOPTIONS)
    }

    /// Whether the pattern uses `\C`, which matches a single byte.
    pub fn has_backslash_c(&self) -> bool {
        self.info(ffi::PCRE2_INFO_HASBACKSLASHC) != 0
    }

    /// The number of capturing groups, not counting the whole match.
    pub fn capture_count(&self) -> usize {
        self.info(ffi::PCRE2_INFO_CAPTURECOUNT) as usize
    }

    /// The named groups: group number and name.
    pub fn names(&self) -> Vec<(usize, Vec<u8>)> {
        let count = self.info(ffi::PCRE2_INFO_NAMECOUNT) as usize;
        if count == 0 {
            return Vec::new();
        }
        let size = self.info(ffi::PCRE2_INFO_NAMEENTRYSIZE) as usize;
        let mut table: *const u8 = ptr::null();
        // SAFETY: the table has `count` entries of `size` bytes, each a
        // two-byte group number and a NUL-terminated name.
        unsafe {
            ffi::pcre2_pattern_info_8(self.0.as_ptr(), ffi::PCRE2_INFO_NAMETABLE, (&raw mut table).cast());
            (0..count)
                .map(|i| {
                    let entry = table.add(i * size);
                    let number = usize::from(*entry) << 8 | usize::from(*entry.add(1));
                    (number, CStr::from_ptr(entry.add(2).cast()).to_bytes().to_vec())
                })
                .collect()
        }
    }

    /// Room for the results of matching this pattern.
    pub fn match_data(&self) -> MatchData {
        // SAFETY: the pointer is a compiled pattern.
        let data = unsafe { ffi::pcre2_match_data_create_from_pattern_8(self.0.as_ptr(), ptr::null_mut()) };
        MatchData { data: NonNull::new(data).expect("memory for match data"), mark: None }
    }

    /// Runs one match from `start`. `Ok` is the number of pairs set; `Err` is
    /// PCRE2's code, `PCRE2_ERROR_NOMATCH` among them.
    pub fn exec(
        &self,
        subject: &[u8],
        start: usize,
        options: u32,
        data: &mut MatchData,
        context: &mut MatchContext,
    ) -> Result<usize, i32> {
        // SAFETY: the subject is given with its length, and the other
        // pointers are owned by the values borrowed here.
        let count = unsafe {
            ffi::pcre2_match_8(
                self.0.as_ptr(),
                subject.as_ptr(),
                subject.len(),
                start,
                options,
                data.data.as_ptr(),
                context.context.as_ptr(),
            )
        };
        // SAFETY: a mark is NUL-terminated and points into the pattern, which
        // is borrowed here, so it is copied now.
        data.mark = unsafe {
            let mark = ffi::pcre2_get_mark_8(data.data.as_ptr());
            (count >= 0 && !mark.is_null()).then(|| CStr::from_ptr(mark.cast()).to_bytes().to_vec())
        };
        usize::try_from(count).map_err(|_| count)
    }
}

impl Drop for Code {
    fn drop(&mut self) {
        // SAFETY: owned by this value.
        unsafe { ffi::pcre2_code_free_8(self.0.as_ptr()) };
    }
}

/// Where the last match and its groups are.
pub struct MatchData {
    data: NonNull<ffi::pcre2_match_data_8>,
    mark: Option<Vec<u8>>,
}

impl MatchData {
    /// Start and end of group `index`; both `PCRE2_UNSET` if it took no part.
    pub fn pair(&self, index: usize) -> (usize, usize) {
        // SAFETY: the vector has that many pairs, checked first.
        unsafe {
            if index >= ffi::pcre2_get_ovector_count_8(self.data.as_ptr()) as usize {
                return (PCRE2_UNSET, PCRE2_UNSET);
            }
            let vector = ffi::pcre2_get_ovector_pointer_8(self.data.as_ptr());
            (*vector.add(2 * index), *vector.add(2 * index + 1))
        }
    }

    /// The name of the last (*MARK) the match passed.
    pub fn mark(&self) -> Option<&[u8]> {
        self.mark.as_deref()
    }
}

impl Drop for MatchData {
    fn drop(&mut self) {
        // SAFETY: owned by this value.
        unsafe { ffi::pcre2_match_data_free_8(self.data.as_ptr()) };
    }
}

/// The limits of matching and the stack for machine code.
pub struct MatchContext {
    context: NonNull<ffi::pcre2_match_context_8>,
    stack: *mut ffi::pcre2_jit_stack_8,
}

impl Default for MatchContext {
    fn default() -> MatchContext {
        // SAFETY: a new context with the library's own memory functions.
        let context = unsafe { ffi::pcre2_match_context_create_8(ptr::null_mut()) };
        MatchContext { context: NonNull::new(context).expect("memory for a match context"), stack: ptr::null_mut() }
    }
}

impl MatchContext {
    pub fn set_limits(&mut self, match_limit: u32, depth_limit: u32) {
        // SAFETY: the context is owned by this value.
        unsafe {
            ffi::pcre2_set_match_limit_8(self.context.as_ptr(), match_limit);
            ffi::pcre2_set_depth_limit_8(self.context.as_ptr(), depth_limit);
        }
    }

    /// Gives machine code a stack of its own, of the sizes PHP uses, or takes
    /// it away again.
    pub fn use_jit_stack(&mut self, wanted: bool) {
        // SAFETY: the stack is created here, freed in `drop`, and assigned
        // only while it exists.
        unsafe {
            if wanted && self.stack.is_null() {
                self.stack = ffi::pcre2_jit_stack_create_8(32 * 1024, 192 * 1024, ptr::null_mut());
            }
            let stack = if wanted { self.stack } else { ptr::null_mut() };
            ffi::pcre2_jit_stack_assign_8(self.context.as_ptr(), None, stack.cast());
        }
    }
}

impl Drop for MatchContext {
    fn drop(&mut self) {
        // SAFETY: both are owned by this value; freeing null does nothing.
        unsafe {
            ffi::pcre2_match_context_free_8(self.context.as_ptr());
            if !self.stack.is_null() {
                ffi::pcre2_jit_stack_free_8(self.stack);
            }
        }
    }
}
