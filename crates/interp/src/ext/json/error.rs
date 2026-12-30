//! The error codes, their texts and the "last error" of a request.

use crate::control::Unwind;
use crate::interp::Interp;
use blitz_runtime::Value;
use std::cell::Cell;

/// The values are those of the JSON_ERROR_* constants.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum JsonError {
    #[default]
    None = 0,
    Depth = 1,
    StateMismatch = 2,
    ControlCharacter = 3,
    Syntax = 4,
    Utf8 = 5,
    Recursion = 6,
    InfOrNan = 7,
    UnsupportedType = 8,
    InvalidPropertyName = 9,
    Utf16 = 10,
    NonBackedEnum = 11,
}

/// Line and column (both from 1) where decoding failed.
pub type Location = (u64, u64);

#[derive(Default)]
pub struct LastError(Cell<(JsonError, Option<Location>)>);

impl LastError {
    pub fn set(&self, error: JsonError, location: Option<Location>) {
        self.0.set((error, location));
    }

    pub fn get(&self) -> (JsonError, Option<Location>) {
        self.0.get()
    }
}

pub fn message(error: JsonError, location: Option<Location>) -> String {
    let text = match error {
        JsonError::None => "No error",
        JsonError::Depth => "Maximum stack depth exceeded",
        JsonError::StateMismatch => "State mismatch (invalid or malformed JSON)",
        JsonError::ControlCharacter => "Control character error, possibly incorrectly encoded",
        JsonError::Syntax => "Syntax error",
        JsonError::Utf8 => "Malformed UTF-8 characters, possibly incorrectly encoded",
        JsonError::Recursion => "Recursion detected",
        JsonError::InfOrNan => "Inf and NaN cannot be JSON encoded",
        JsonError::UnsupportedType => "Type is not supported",
        JsonError::InvalidPropertyName => "The decoded property name is invalid",
        JsonError::Utf16 => "Single unpaired UTF-16 surrogate in unicode escape",
        JsonError::NonBackedEnum => "Non-backed enums have no default serialization",
    };
    match location {
        Some((line, column)) => format!("{text} near location {line}:{column}"),
        None => text.to_string(),
    }
}

/// The JsonException of JSON_THROW_ON_ERROR; its code is the error.
pub fn exception(interp: &Interp, error: JsonError, location: Option<Location>) -> Unwind {
    let unwind = interp.throw_new("JsonException", message(error, location));
    if let Unwind::Throw(object) = &unwind {
        interp.set_throwable_property(object, "code", Value::Int(error as i64));
    }
    unwind
}
