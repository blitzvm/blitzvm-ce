//! What stops the encoding or the reading of a message.

use crate::control::Unwind;

pub enum Fail {
    /// A `SOAP-ERROR:` message, which becomes a fault or a fatal error.
    Soap(Vec<u8>),
    Unwind(Unwind),
}

pub type Result<T> = std::result::Result<T, Fail>;

impl From<Unwind> for Fail {
    fn from(unwind: Unwind) -> Fail {
        Fail::Unwind(unwind)
    }
}

pub fn fail(message: impl AsRef<[u8]>) -> Fail {
    Fail::Soap([b"SOAP-ERROR: ".as_slice(), message.as_ref()].concat())
}
