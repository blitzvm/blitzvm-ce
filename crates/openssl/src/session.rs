//! TLS sessions and pre-shared keys: what `openssl` has no interface for,
//! and the way a connection's callbacks reach their caller.
//!
//! Follows `ext/openssl/xp_ssl.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::mem::{check, copy, positive, Bio};
use foreign_types::{ForeignType, ForeignTypeRef};
use openssl::error::ErrorStack;
use openssl::ex_data::Index;
use openssl::ssl::{Ssl, SslContextBuilder, SslRef, SslSession, SslSessionRef};
use std::ffi::{c_char, c_int, c_long, c_ulong, c_void, CStr};
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::ThreadId;

type UseSession =
    unsafe extern "C" fn(*mut c_void, *const c_void, *mut *const u8, *mut usize, *mut *mut c_void) -> c_int;
type FindSession = unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut *mut c_void) -> c_int;

unsafe extern "C" {
    fn PEM_read_bio_SSL_SESSION(bio: *mut c_void, out: *mut c_void, cb: *mut c_void, u: *mut c_void) -> *mut c_void;
    fn PEM_write_bio_SSL_SESSION(bio: *mut c_void, session: *mut c_void) -> c_int;
    fn SSL_SESSION_is_resumable(session: *const c_void) -> c_int;
    fn SSL_SESSION_has_ticket(session: *const c_void) -> c_int;
    fn SSL_SESSION_get_ticket_lifetime_hint(session: *const c_void) -> c_ulong;
    fn SSL_SESSION_get0_cipher(session: *const c_void) -> *const c_void;
    fn SSL_CIPHER_get_name(cipher: *const c_void) -> *const c_char;
    fn SSL_CIPHER_get_handshake_digest(cipher: *const c_void) -> *const c_void;
    fn SSL_CIPHER_find(ssl: *mut c_void, id: *const u8) -> *const c_void;
    fn SSL_SESSION_new() -> *mut c_void;
    fn SSL_SESSION_free(session: *mut c_void);
    fn SSL_SESSION_set1_master_key(session: *mut c_void, key: *const u8, length: usize) -> c_int;
    fn SSL_SESSION_set_cipher(session: *mut c_void, cipher: *const c_void) -> c_int;
    fn SSL_SESSION_set_protocol_version(session: *mut c_void, version: c_int) -> c_int;
    fn SSL_SESSION_set_max_early_data(session: *mut c_void, bytes: u32) -> c_int;
    fn SSL_get_max_early_data(ssl: *const c_void) -> u32;
    fn SSL_get_early_data_status(ssl: *const c_void) -> c_int;
    fn SSL_set_session(ssl: *mut c_void, session: *mut c_void) -> c_int;
    fn SSL_CTX_set_recv_max_early_data(context: *mut c_void, bytes: u32) -> c_int;
    fn SSL_CTX_set_timeout(context: *mut c_void, seconds: c_long) -> c_long;
    fn SSL_CTX_ctrl(context: *mut c_void, command: c_int, larg: c_long, parg: *mut c_void) -> c_long;
    fn SSL_CTX_set_psk_use_session_callback(context: *mut c_void, cb: UseSession);
    fn SSL_CTX_set_psk_find_session_callback(context: *mut c_void, cb: FindSession);
}

const TLS1_3_VERSION: c_int = 0x0304;
const SSL_CTRL_GET_SESS_CACHE_MODE: c_int = 45;

/// A callback that could not answer: the handshake fails.
pub struct Refused;

/// Who a handshake asks. `room` is what TLS 1.2 has for the answer.
pub trait Handler {
    /// The session with this ID, for a server with its own cache.
    fn find_session(&mut self, id: &[u8]) -> Option<SslSession>;
    /// The key and identity a client offers.
    fn client_psk(&mut self, room: Option<(usize, usize)>) -> Result<Option<(Vec<u8>, Vec<u8>)>, Refused>;
    /// The key of a client's identity.
    fn server_psk(&mut self, identity: &[u8], room: Option<usize>) -> Result<Option<Vec<u8>>, Refused>;
}

/// What one connection's callbacks share with its owner.
#[derive(Default)]
pub struct Link {
    /// Points at a `&mut dyn Handler` while [`Link::during`] runs.
    handler: AtomicPtr<c_void>,
    thread: Mutex<Option<ThreadId>>,
    sessions: Mutex<Vec<SslSession>>,
    /// The identity of a TLS 1.3 key, which has to outlive its callback.
    identity: Mutex<Vec<u8>>,
}

struct Reset<'a>(&'a AtomicPtr<c_void>);

impl Drop for Reset<'_> {
    fn drop(&mut self) {
        self.0.store(ptr::null_mut(), Ordering::SeqCst);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Link {
    /// Runs `run`, with `handler` answering the callbacks it causes.
    pub fn during<R>(&self, handler: &mut dyn Handler, run: impl FnOnce() -> R) -> R {
        let mut handler: &mut dyn Handler = handler;
        *lock(&self.thread) = Some(std::thread::current().id());
        self.handler.store((&raw mut handler).cast(), Ordering::SeqCst);
        let _reset = Reset(&self.handler);
        run()
    }

    fn ask<R>(&self, question: impl FnOnce(&mut dyn Handler) -> R) -> Option<R> {
        if *lock(&self.thread) != Some(std::thread::current().id()) {
            return None;
        }
        // Taken while in use, so that there is never a second borrow of it.
        let pointer = self.handler.swap(ptr::null_mut(), Ordering::SeqCst);
        if pointer.is_null() {
            return None;
        }
        // SAFETY: it was made from the local of `during`, which is still
        // running on this thread, and no one else holds it.
        let handler = unsafe { &mut *pointer.cast::<&mut dyn Handler>() };
        let answer = question(&mut **handler);
        self.handler.store(pointer, Ordering::SeqCst);
        Some(answer)
    }

    /// The sessions established since the last call.
    pub fn take_sessions(&self) -> Vec<SslSession> {
        std::mem::take(&mut *lock(&self.sessions))
    }
}

fn index() -> Option<Index<Ssl, Arc<Link>>> {
    static INDEX: OnceLock<Option<Index<Ssl, Arc<Link>>>> = OnceLock::new();
    *INDEX.get_or_init(|| Ssl::new_ex_index().ok())
}

/// Gives a connection that has not started its link.
pub fn attach(ssl: &mut Ssl) -> Arc<Link> {
    let link = Arc::new(Link::default());
    if let Some(index) = index() {
        ssl.set_ex_data(index, link.clone());
    }
    link
}

fn link(ssl: &SslRef) -> Option<Arc<Link>> {
    ssl.ex_data(index()?).cloned()
}

/// New sessions are kept for [`Link::take_sessions`].
pub fn keep_new_sessions(builder: &mut SslContextBuilder) {
    builder.set_new_session_callback(|ssl, session| {
        if let Some(link) = link(ssl) {
            lock(&link.sessions).push(session);
        }
    });
}

/// The IDs of sessions that leave the cache are listed in `removed`.
pub fn note_removed_sessions(builder: &mut SslContextBuilder, removed: Arc<Mutex<Vec<Vec<u8>>>>) {
    builder.set_remove_session_callback(move |_, session| lock(&removed).push(session.id().to_vec()));
}

/// Sessions come from [`Handler::find_session`].
pub fn ask_for_sessions(builder: &mut SslContextBuilder) {
    // SAFETY: OpenSSL checks that a session it is given suits the context,
    // and refuses to resume one that does not.
    unsafe {
        builder.set_get_session_callback(|ssl, id| link(ssl)?.ask(|handler| handler.find_session(id)).flatten());
    }
}

/// Keys of a client come from [`Handler::client_psk`].
pub fn client_psk(builder: &mut SslContextBuilder) {
    builder.set_psk_client_callback(|ssl, _, identity, key| {
        let room = Some((identity.len(), key.len()));
        let answer = link(ssl).and_then(|link| link.ask(|handler| handler.client_psk(room)));
        match answer {
            Some(Ok(Some((found, name)))) if name.len() < identity.len() && found.len() <= key.len() => {
                identity[..name.len()].copy_from_slice(&name);
                identity[name.len()] = 0;
                key[..found.len()].copy_from_slice(&found);
                Ok(found.len())
            }
            _ => Ok(0),
        }
    });
    // SAFETY: the context is being built, and the function is of this type.
    unsafe { SSL_CTX_set_psk_use_session_callback(builder.as_ptr().cast(), use_session) };
}

/// Keys of a server come from [`Handler::server_psk`].
pub fn server_psk(builder: &mut SslContextBuilder) {
    builder.set_psk_server_callback(|ssl, identity, key| {
        // TLS 1.3 asks for a whole session instead.
        if ssl.version2() == Some(openssl::ssl::SslVersion::TLS1_3) {
            return Ok(0);
        }
        let Some(identity) = identity else { return Ok(0) };
        let room = Some(key.len());
        let answer = link(ssl).and_then(|link| link.ask(|handler| handler.server_psk(identity, room)));
        match answer {
            Some(Ok(Some(found))) if found.len() <= key.len() => {
                key[..found.len()].copy_from_slice(&found);
                Ok(found.len())
            }
            _ => Ok(0),
        }
    });
    // SAFETY: the context is being built, and the function is of this type.
    unsafe { SSL_CTX_set_psk_find_session_callback(builder.as_ptr().cast(), find_session) };
}

/// A session that stands for an external TLS 1.3 key, as
/// `php_openssl_psk_build_session` makes it.
///
/// # Safety
///
/// `ssl` is a live connection, `digest` null or the hash asked for.
unsafe fn key_session(ssl: *mut c_void, key: &[u8], digest: *const c_void) -> Option<*mut c_void> {
    // TLS_AES_128_GCM_SHA256 and TLS_AES_256_GCM_SHA384.
    let (small, large) = ([0x13u8, 0x01], [0x13u8, 0x02]);
    // SAFETY: the caller's connection, and two-byte cipher IDs.
    unsafe {
        let mut cipher = SSL_CIPHER_find(ssl, small.as_ptr());
        if !cipher.is_null() && !digest.is_null() && SSL_CIPHER_get_handshake_digest(cipher) != digest {
            cipher = SSL_CIPHER_find(ssl, large.as_ptr());
            if !cipher.is_null() && SSL_CIPHER_get_handshake_digest(cipher) != digest {
                return None;
            }
        }
        if cipher.is_null() {
            return None;
        }
        let session = SSL_SESSION_new();
        if session.is_null() {
            return None;
        }
        if SSL_SESSION_set1_master_key(session, key.as_ptr(), key.len()) == 0
            || SSL_SESSION_set_cipher(session, cipher) == 0
            || SSL_SESSION_set_protocol_version(session, TLS1_3_VERSION) == 0
        {
            SSL_SESSION_free(session);
            return None;
        }
        let early = SSL_get_max_early_data(ssl);
        if early > 0 {
            SSL_SESSION_set_max_early_data(session, early);
        }
        Some(session)
    }
}

unsafe extern "C" fn use_session(
    ssl: *mut c_void,
    digest: *const c_void,
    id: *mut *const u8,
    id_length: *mut usize,
    session: *mut *mut c_void,
) -> c_int {
    // SAFETY: OpenSSL passes a live connection and places for the answer.
    unsafe {
        *id = ptr::null();
        *id_length = 0;
        *session = ptr::null_mut();
        let Some(link) = link(SslRef::from_ptr(ssl.cast())) else { return 1 };
        let answer = std::panic::catch_unwind(|| link.ask(|handler| handler.client_psk(None)));
        let (key, identity) = match answer {
            Ok(Some(Ok(Some(found)))) => found,
            Ok(Some(Ok(None)) | None) => return 1,
            _ => return 0,
        };
        let Some(made) = key_session(ssl, &key, digest) else {
            // A hash the server has chosen may not be one the key can have.
            return c_int::from(!digest.is_null());
        };
        let mut kept = lock(&link.identity);
        *kept = identity;
        *id = kept.as_ptr();
        *id_length = kept.len();
        *session = made;
        1
    }
}

unsafe extern "C" fn find_session(
    ssl: *mut c_void,
    identity: *const u8,
    length: usize,
    session: *mut *mut c_void,
) -> c_int {
    // SAFETY: OpenSSL passes a live connection, the identity with its length
    // and a place for the answer.
    unsafe {
        *session = ptr::null_mut();
        let Some(link) = link(SslRef::from_ptr(ssl.cast())) else { return 1 };
        let identity = copy(identity, length);
        let answer = std::panic::catch_unwind(|| link.ask(|handler| handler.server_psk(&identity, None)));
        let key = match answer {
            Ok(Some(Ok(Some(key)))) => key,
            Ok(Some(Ok(None)) | None) => return 1,
            _ => return 0,
        };
        match key_session(ssl, &key, ptr::null()) {
            Some(made) => {
                *session = made;
                1
            }
            None => 0,
        }
    }
}

/// Lets `next` resume `session`, wherever it was made.
pub fn resume(next: &mut Ssl, session: &SslSessionRef) -> Result<(), ErrorStack> {
    // SAFETY: both are live, and OpenSSL takes its own reference.
    positive(unsafe { SSL_set_session(next.as_ptr().cast(), session.as_ptr().cast()) })
}

pub fn from_pem(pem: &[u8]) -> Result<SslSession, ErrorStack> {
    let bio = Bio::reading(pem)?;
    // SAFETY: a live BIO; the new session is owned by what is returned.
    unsafe {
        let session = PEM_read_bio_SSL_SESSION(bio.ptr(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
        Ok(SslSession::from_ptr(check(session)?.cast()))
    }
}

pub fn to_pem(session: &SslSessionRef) -> Result<Vec<u8>, ErrorStack> {
    let bio = Bio::sink()?;
    // SAFETY: both are live.
    positive(unsafe { PEM_write_bio_SSL_SESSION(bio.ptr(), session.as_ptr().cast()) })?;
    Ok(bio.contents())
}

pub fn is_resumable(session: &SslSessionRef) -> bool {
    // SAFETY: a live session.
    unsafe { SSL_SESSION_is_resumable(session.as_ptr().cast()) == 1 }
}

/// The lifetime hint of the ticket of a session that has one.
pub fn ticket_lifetime(session: &SslSessionRef) -> Option<u64> {
    let session: *const c_void = session.as_ptr().cast();
    // SAFETY: a live session.
    unsafe { (SSL_SESSION_has_ticket(session) == 1).then(|| SSL_SESSION_get_ticket_lifetime_hint(session) as u64) }
}

pub fn cipher_name(session: &SslSessionRef) -> Option<String> {
    // SAFETY: a live session; the cipher and its name are static.
    unsafe {
        let cipher = SSL_SESSION_get0_cipher(session.as_ptr().cast());
        (!cipher.is_null()).then(|| CStr::from_ptr(SSL_CIPHER_get_name(cipher)).to_string_lossy().into_owned())
    }
}

/// How much early data a server takes, when more than the handshake reads.
pub fn accept_early_data(builder: &mut SslContextBuilder, bytes: u32) -> Result<(), ErrorStack> {
    builder.set_max_early_data(bytes)?;
    // SAFETY: the context is being built.
    positive(unsafe { SSL_CTX_set_recv_max_early_data(builder.as_ptr().cast(), bytes) })
}

/// How long the sessions of a context can be resumed.
pub fn set_timeout(builder: &mut SslContextBuilder, seconds: i64) {
    // SAFETY: the context is being built.
    unsafe { SSL_CTX_set_timeout(builder.as_ptr().cast(), seconds) };
}

/// Whether a server context keeps no sessions.
pub fn cache_is_off(builder: &mut SslContextBuilder) -> bool {
    // SAFETY: `SSL_CTX_get_session_cache_mode` is this control.
    unsafe { SSL_CTX_ctrl(builder.as_ptr().cast(), SSL_CTRL_GET_SESS_CACHE_MODE, 0, ptr::null_mut()) == 0 }
}

/// Whether the session a connection resumes may carry early data.
pub fn takes_early_data(ssl: &SslRef) -> bool {
    ssl.session().is_some_and(|session| session.max_early_data() > 0)
}

/// Whether a server connection is set to read early data.
pub fn reads_early_data(ssl: &SslRef) -> bool {
    // SAFETY: a live connection.
    unsafe { SSL_get_max_early_data(ssl.as_ptr().cast()) > 0 }
}

/// What became of the early data: `accepted`, `rejected` or `not_sent`.
pub fn early_data_status(ssl: &SslRef) -> &'static str {
    // SAFETY: a live connection.
    match unsafe { SSL_get_early_data_status(ssl.as_ptr().cast()) } {
        2 => "accepted",
        1 => "rejected",
        _ => "not_sent",
    }
}
