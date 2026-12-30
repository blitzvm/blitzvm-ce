//! The error codes of `preg_last_error` and their texts.
//!
//! Follows `ext/pcre/php_pcre.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use blitz_pcre2 as pcre2;

/// The values are those of the PREG_*_ERROR constants.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum PregError {
    #[default]
    None = 0,
    Internal = 1,
    BacktrackLimit = 2,
    RecursionLimit = 3,
    BadUtf8 = 4,
    BadUtf8Offset = 5,
    JitStackLimit = 6,
}

impl PregError {
    pub fn message(self) -> &'static str {
        match self {
            PregError::None => "No error",
            PregError::Internal => "Internal error",
            PregError::BacktrackLimit => "Backtrack limit exhausted",
            PregError::RecursionLimit => "Recursion limit exhausted",
            PregError::BadUtf8 => "Malformed UTF-8 characters, possibly incorrectly encoded",
            PregError::BadUtf8Offset => "The offset did not correspond to the beginning of a valid UTF-8 code point",
            PregError::JitStackLimit => "JIT stack limit exhausted",
        }
    }

    /// From a PCRE2 error number.
    pub fn from_code(code: i32) -> PregError {
        match code {
            pcre2::PCRE2_ERROR_MATCHLIMIT => PregError::BacktrackLimit,
            pcre2::PCRE2_ERROR_DEPTHLIMIT => PregError::RecursionLimit,
            pcre2::PCRE2_ERROR_BADUTFOFFSET => PregError::BadUtf8Offset,
            pcre2::PCRE2_ERROR_JIT_STACKLIMIT => PregError::JitStackLimit,
            pcre2::PCRE2_ERROR_UTF8_ERR21..=pcre2::PCRE2_ERROR_UTF8_ERR1 => PregError::BadUtf8,
            _ => PregError::Internal,
        }
    }
}
