//! What the extension keeps between calls within a script.
use std::cell::Cell;

#[derive(Default)]
pub struct SoapState {
    /// The version of the client or server at work, 1 or 2; 0 before any.
    pub version: Cell<i64>,
    /// Set by `use_soap_error_handler`.
    pub handle_errors: Cell<bool>,
}
