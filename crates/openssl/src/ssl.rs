//! What `openssl` only offers as `unsafe` for TLS connections.

use openssl::error::ErrorStack;
use openssl::ssl::{Ssl, SslRef};

/// Makes `next` resume the session of `earlier`. Nothing happens unless both
/// were made from one context, which is what OpenSSL requires.
pub fn resume_session(next: &mut Ssl, earlier: &SslRef) -> Result<(), ErrorStack> {
    if !std::ptr::eq(next.ssl_context(), earlier.ssl_context()) {
        return Ok(());
    }
    match earlier.session() {
        // SAFETY: the session belongs to a connection of the same context.
        Some(session) => unsafe { next.set_session(session) },
        None => Ok(()),
    }
}
