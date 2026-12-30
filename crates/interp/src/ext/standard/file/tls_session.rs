//! What the `ssl` context options say of session resumption, pre-shared keys
//! and early data, and the PHP callbacks among them.
//!
//! Follows php-src 8.6 `ext/openssl/xp_ssl.c` (BSD-3-Clause, The PHP Group and
//! Contributors): `php_openssl_setup_{client,server}_{session,psk,early_data}`
//! and the callbacks they set.

use super::stream::{Backend, Stream};
use crate::control::{Result, Unwind};
use crate::ext::openssl::session::{session_object, session_of};
use crate::interp::Interp;
use blitz_openssl::openssl::ssl::{SslContextBuilder, SslOptions, SslSession, SslSessionCacheMode};
use blitz_openssl::session::{self, Handler, Link, Refused};
use blitz_runtime::{convert, Array, Object, Resource, Value};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// The most early data read at once, and what a server takes when it only
/// gives a callback.
pub const EARLY_DATA_CHUNK: u32 = 16384;

/// The most a TLS 1.3 key may be named with.
const IDENTITY_LIMIT: usize = 128;

/// The IDs of the sessions that left a server's cache.
pub type Removed = Arc<Mutex<Vec<Vec<u8>>>>;

#[derive(Clone, Default)]
pub struct Resumption {
    /// `session_data`: what a client resumes.
    pub data: Option<Rc<SslSession>>,
    new_cb: Option<Value>,
    get_cb: Option<Value>,
    remove_cb: Option<Value>,
    cache: Option<bool>,
    cache_size: Option<i64>,
    timeout: Option<i64>,
    id_context: Option<Vec<u8>>,
    no_ticket: Option<bool>,
    num_tickets: Option<i64>,
    psk_client_cb: Option<Value>,
    psk_server_cb: Option<Value>,
    /// `early_data`: what a client sends with its first message.
    pub early_data: Vec<u8>,
    max_early_data: u32,
    early_data_cb: Option<Value>,
}

/// Why the options could not be taken: an exception, or a warning.
pub enum Refusal {
    Thrown(Unwind),
    Warned(String),
}

impl From<Unwind> for Refusal {
    fn from(unwind: Unwind) -> Refusal {
        Refusal::Thrown(unwind)
    }
}

fn callback(
    interp: &Interp,
    ssl: &Array,
    name: &str,
    persistent: bool,
) -> std::result::Result<Option<Value>, Refusal> {
    let Some(value) = ssl.get_str(name) else { return Ok(None) };
    if persistent {
        return Err(Refusal::Warned(format!("{name} is not supported for persistent streams")));
    }
    match interp.resolve_callable(&value)? {
        Ok(_) => Ok(Some(value)),
        Err(reason) => Err(interp.type_error(format!("{name} must be a valid callback, {reason}")).into()),
    }
}

impl Resumption {
    pub fn read(
        interp: &Interp,
        ssl: &Array,
        server: bool,
        verifies: bool,
        persistent: bool,
    ) -> std::result::Result<Resumption, Refusal> {
        let flag = |name: &str| ssl.get_str(name).map(|v| convert::to_bool(&v));
        let number = |name: &str| ssl.get_str(name).map(|v| convert::to_int(&v));
        let mut out = Resumption {
            no_ticket: flag("no_ticket"),
            num_tickets: number("num_tickets"),
            ..Resumption::default()
        };
        if !server {
            match ssl.get_str("session_data") {
                None | Some(Value::Null) => {}
                Some(value) => match session_of(&value) {
                    Some(session) => out.data = Some(session),
                    None => {
                        return Err(interp.type_error("session_data must be an Openssl\\Session instance").into());
                    }
                },
            }
            out.new_cb = callback(interp, ssl, "session_new_cb", persistent)?;
            out.psk_client_cb = callback(interp, ssl, "psk_client_cb", persistent)?;
            match ssl.get_str("early_data") {
                None => {}
                Some(Value::String(data)) => out.early_data = data.to_vec(),
                Some(_) => return Err(interp.type_error("early_data must be a string").into()),
            }
            return Ok(out);
        }
        out.get_cb = callback(interp, ssl, "session_get_cb", persistent)?;
        match ssl.get_str("session_id_context") {
            None => {}
            Some(Value::String(context)) if !context.is_empty() => out.id_context = Some(context.to_vec()),
            Some(_) => return Err(interp.type_error("session_id_context must be a non empty string").into()),
        }
        let unnamed = out.id_context.is_none() && verifies;
        out.new_cb = callback(interp, ssl, "session_new_cb", persistent)?;
        if out.new_cb.is_some() && unnamed {
            return Err(interp.value_error("session_id_context must be set if session_new_cb is set").into());
        }
        if out.get_cb.is_some() && out.new_cb.is_none() {
            return Err(interp.value_error("session_new_cb is required when session_get_cb is provided").into());
        }
        out.remove_cb = callback(interp, ssl, "session_remove_cb", persistent)?;
        out.cache = flag("session_cache");
        if out.get_cb.is_some() {
            if out.no_ticket == Some(false) {
                return Err(interp.value_error("Session tickets cannot be enabled when session_get_cb is set").into());
            }
        } else if out.cache == Some(true) {
            if unnamed {
                return Err(interp.value_error("session_id_context must be set for internal session cache").into());
            }
            out.cache_size = number("session_cache_size");
            if out.cache_size.is_some_and(|size| size <= 0) {
                return Err(interp.value_error("session_cache_size must be positive").into());
            }
            out.timeout = number("session_timeout");
            if out.timeout.is_some_and(|timeout| timeout <= 0) {
                return Err(interp.value_error("session_timeout must be positive").into());
            }
        }
        out.psk_server_cb = callback(interp, ssl, "psk_server_cb", persistent)?;
        let max = number("max_early_data").unwrap_or(0);
        let Ok(max) = u32::try_from(max) else {
            return Err(interp.value_error(format!("max_early_data must be between 0 and {}", u32::MAX)).into());
        };
        out.early_data_cb = callback(interp, ssl, "early_data_cb", persistent)?;
        out.max_early_data = match max {
            0 if out.early_data_cb.is_some() => EARLY_DATA_CHUNK,
            max => max,
        };
        Ok(out)
    }

    /// Whether a listening socket needs one context for all it accepts.
    pub fn shares_context(&self) -> bool {
        self.cache.unwrap_or(self.get_cb.is_some()) || self.max_early_data > 0
    }

    fn tickets(&self, builder: &mut SslContextBuilder) {
        if self.no_ticket == Some(true) {
            builder.set_options(SslOptions::NO_TICKET);
        }
        if let Some(count) = self.num_tickets.and_then(|n| usize::try_from(n).ok()) {
            // A count the library refuses leaves its own.
            let _ = builder.set_num_tickets(count);
        }
    }

    pub fn configure_client(&self, builder: &mut SslContextBuilder) {
        self.tickets(builder);
        if self.new_cb.is_some() {
            session::keep_new_sessions(builder);
        }
        if self.new_cb.is_some() || self.data.is_some() {
            builder.set_session_cache_mode(SslSessionCacheMode::CLIENT | SslSessionCacheMode::NO_INTERNAL);
        }
        if self.psk_client_cb.is_some() {
            session::client_psk(builder);
        }
    }

    pub fn configure_server(
        &self,
        builder: &mut SslContextBuilder,
        removed: &Removed,
    ) -> std::result::Result<(), blitz_openssl::openssl::error::ErrorStack> {
        self.tickets(builder);
        if let Some(context) = &self.id_context {
            builder.set_session_id_context(context)?;
        }
        if self.get_cb.is_some() {
            builder.set_session_cache_mode(SslSessionCacheMode::SERVER | SslSessionCacheMode::NO_INTERNAL);
            session::keep_new_sessions(builder);
            session::ask_for_sessions(builder);
            if self.remove_cb.is_some() {
                session::note_removed_sessions(builder, removed.clone());
            }
            builder.set_options(SslOptions::NO_TICKET);
        } else if self.cache == Some(true) {
            builder.set_session_cache_mode(SslSessionCacheMode::SERVER);
            let size = self.cache_size.unwrap_or(20480);
            builder.set_session_cache_size(i32::try_from(size).unwrap_or(i32::MAX));
            session::set_timeout(builder, self.timeout.unwrap_or(300));
            if self.new_cb.is_some() {
                session::keep_new_sessions(builder);
            }
        } else {
            builder.set_session_cache_mode(SslSessionCacheMode::OFF);
        }
        if self.psk_server_cb.is_some() {
            session::server_psk(builder);
            if self.id_context.is_none() {
                builder.set_session_id_context(b"PHP_PSK")?;
            }
        }
        if self.max_early_data > 0 {
            session::accept_early_data(builder, self.max_early_data)?;
            // Early data resumes a session, so there has to be a cache.
            if session::cache_is_off(builder) {
                builder.set_session_cache_mode(SslSessionCacheMode::SERVER);
            }
        }
        Ok(())
    }

    /// Whether something is to be said of sessions after a stream is used.
    fn listens(&self) -> bool {
        self.new_cb.is_some() || self.remove_cb.is_some()
    }

    /// Whether any part of this calls back into the script.
    pub fn has_callbacks(&self) -> bool {
        [&self.new_cb, &self.get_cb, &self.remove_cb, &self.psk_client_cb, &self.psk_server_cb, &self.early_data_cb]
            .iter()
            .any(|callback| callback.is_some())
    }
}

/// What a TLS connection keeps of its options.
#[derive(Clone)]
pub struct Bound {
    pub resumption: Rc<Resumption>,
    pub link: Arc<Link>,
    pub removed: Removed,
    /// Early data was sent or read.
    pub early: bool,
}

/// The callbacks of one handshake, and the first exception among them.
pub struct Asked<'a> {
    interp: &'a Interp,
    /// The stream, as the callbacks are given it.
    stream: Value,
    resumption: Rc<Resumption>,
    pub thrown: Option<Unwind>,
}

impl<'a> Asked<'a> {
    pub fn new(interp: &'a Interp, stream: Value, resumption: Rc<Resumption>) -> Asked<'a> {
        Asked { interp, stream, resumption, thrown: None }
    }

    fn keep<T>(&mut self, result: Result<T>) -> Option<T> {
        result.map_err(|unwind| self.thrown.get_or_insert(unwind)).ok()
    }

    fn call(&mut self, callback: &Value, more: Option<&[u8]>) -> Option<Value> {
        let mut args = vec![self.stream.clone()];
        args.extend(more.map(|bytes| Value::str(bytes.to_vec())));
        let result = self.interp.call_value(callback, args);
        self.keep(result)
    }

    pub fn early_data_to_send(&self) -> Vec<u8> {
        self.resumption.early_data.clone()
    }

    /// Hands early data to `early_data_cb`.
    pub fn early_data(&mut self, data: &[u8]) {
        if let Some(callback) = self.resumption.early_data_cb.clone() {
            self.call(&callback, Some(data));
        }
    }

    fn value_refused(&mut self, message: &str) -> Refused {
        let error = self.interp.value_error(message);
        self.thrown.get_or_insert(error);
        Refused
    }

    /// The key and the identity of the `Openssl\Psk` a callback gives.
    #[allow(clippy::type_complexity)]
    fn psk(
        &mut self,
        callback: Option<Value>,
        identity: Option<&[u8]>,
    ) -> std::result::Result<Option<(Vec<u8>, Option<Vec<u8>>)>, Refused> {
        let Some(callback) = callback else { return Ok(None) };
        let Some(result) = self.call(&callback, identity) else { return Err(Refused) };
        let object = match &result {
            Value::Null => return Ok(None),
            Value::Object(object) if object.class_name()[..] == *b"Openssl\\Psk" => object,
            _ => {
                let error = self.interp.type_error("PSK callback must return Openssl\\Psk or null");
                self.thrown.get_or_insert(error);
                return Err(Refused);
            }
        };
        let text = |object: &Object, name: &str| match object.props.borrow().get_str(name) {
            Some(Value::String(text)) => Some(text.to_vec()),
            _ => None,
        };
        let key = text(object, "psk").ok_or(Refused)?;
        Ok(Some((key, text(object, "identity"))))
    }
}

impl Handler for Asked<'_> {
    fn find_session(&mut self, id: &[u8]) -> Option<SslSession> {
        let callback = self.resumption.get_cb.clone()?;
        let result = self.call(&callback, Some(id))?;
        if let Some(session) = session_of(&result) {
            return Some(SslSession::clone(&session));
        }
        if !matches!(result, Value::Null) {
            let error = self.interp.type_error("session_get_cb return type must be null or Openssl\\Session");
            self.thrown.get_or_insert(error);
        }
        None
    }

    fn client_psk(
        &mut self,
        room: Option<(usize, usize)>,
    ) -> std::result::Result<Option<(Vec<u8>, Vec<u8>)>, Refused> {
        let Some((key, identity)) = self.psk(self.resumption.psk_client_cb.clone(), None)? else {
            return Ok(None);
        };
        let Some(identity) = identity else {
            return Err(self.value_refused("Client PSK callback must return Openssl\\Psk with a non-null identity"));
        };
        match room {
            Some((room, _)) if identity.len() >= room => {
                Err(self.value_refused(&format!("PSK identity must be shorter than {room} bytes")))
            }
            Some((_, room)) if key.len() > room => {
                Err(self.value_refused(&format!("PSK key must not exceed {room} bytes")))
            }
            None if identity.len() > IDENTITY_LIMIT => {
                Err(self.value_refused(&format!("PSK identity must not exceed {IDENTITY_LIMIT} bytes")))
            }
            _ => Ok(Some((key, identity))),
        }
    }

    fn server_psk(
        &mut self,
        identity: &[u8],
        room: Option<usize>,
    ) -> std::result::Result<Option<Vec<u8>>, Refused> {
        let Some((key, _)) = self.psk(self.resumption.psk_server_cb.clone(), Some(identity))? else {
            return Ok(None);
        };
        match room {
            Some(room) if key.len() > room => Err(self.value_refused(&format!("PSK key must not exceed {room} bytes"))),
            _ => Ok(Some(key)),
        }
    }
}

/// [`deliver`] for the connection of a stream resource that was just used.
pub fn deliver_pending(interp: &Interp, resource: &Rc<Resource>) -> Result<()> {
    let bound = resource.data.try_borrow().ok().and_then(|data| {
        let stream = data.as_ref()?.downcast_ref::<Stream>()?;
        match &stream.backend {
            Backend::Socket(socket) => socket.bound.as_deref().filter(|b| b.resumption.listens()).cloned(),
            _ => None,
        }
    });
    match bound {
        Some(bound) => deliver(interp, &Value::Resource(resource.clone()), &bound),
        None => Ok(()),
    }
}

/// Calls `session_new_cb` and `session_remove_cb` for what has happened to
/// the sessions of a connection. The callbacks run once the stream is free.
pub fn deliver(interp: &Interp, stream: &Value, bound: &Bound) -> Result<()> {
    // The callbacks may not close the stream (`PHP_STREAM_FLAG_NO_FCLOSE`).
    let before = forbid_close(stream, true);
    let called = call_session_callbacks(interp, stream, bound);
    if let Some(before) = before {
        forbid_close(stream, before);
    }
    called
}

/// Sets whether `fclose` is refused, and says what was set before.
fn forbid_close(stream: &Value, forbid: bool) -> Option<bool> {
    let Value::Resource(resource) = stream else { return None };
    let mut data = resource.data.try_borrow_mut().ok()?;
    let stream = data.as_mut()?.downcast_mut::<Stream>()?;
    Some(std::mem::replace(&mut stream.no_fclose, forbid))
}

fn call_session_callbacks(interp: &Interp, stream: &Value, bound: &Bound) -> Result<()> {
    let resumption = &bound.resumption;
    let sessions = bound.link.take_sessions();
    if let Some(callback) = &resumption.new_cb {
        for session in sessions {
            let session = session_object(interp, session)?;
            interp.call_value(callback, vec![stream.clone(), session])?;
        }
    }
    let removed = std::mem::take(&mut *bound.removed.lock().unwrap_or_else(|e| e.into_inner()));
    if let Some(callback) = &resumption.remove_cb {
        for id in removed {
            interp.call_value(callback, vec![stream.clone(), Value::str(id)])?;
        }
    }
    Ok(())
}
