//! `Openssl\Session` and `Openssl\Psk`, as `ext/openssl/openssl.c` of
//! php-src 8.6 has them (BSD-3-Clause, The PHP Group and Contributors).

use super::{new_object, noted, string};
use crate::builtin::{method, Args, Builtin, Handler};
use crate::control::Result;
use crate::interp::Interp;
use blitz_openssl::openssl::ssl::{SslSession, SslVersion};
use blitz_openssl::session;
use blitz_runtime::{Array, Object, Value};
use indexmap::IndexMap;
use std::rc::Rc;

const SESSION: &str = "Openssl\\Session";

/// `OPENSSL_ENCODING_DER` and `OPENSSL_ENCODING_PEM`.
const DER: i64 = 0;
const PEM: i64 = 2;

pub fn methods(methods: &mut IndexMap<String, Rc<Builtin>>) {
    let all: [(&str, &str, usize, Handler); 11] = [
        ("export", "format:int", 0, export),
        ("import", "data:string;format:int", 1, import),
        ("isResumable", "", 0, is_resumable),
        ("getTimeout", "", 0, get_timeout),
        ("getCreatedAt", "", 0, get_created_at),
        ("getProtocol", "", 0, get_protocol),
        ("getCipher", "", 0, get_cipher),
        ("hasTicket", "", 0, has_ticket),
        ("getTicketLifetimeHint", "", 0, get_ticket_lifetime_hint),
        ("__serialize", "", 0, serialize),
        ("__unserialize", "data:array", 1, unserialize),
    ];
    for (name, params, required, handler) in all {
        let full = format!("{SESSION}::{name}");
        methods.insert(full.clone(), Rc::new(method(&full, params, required, handler)));
    }
}

fn hold(object: &Object, session: SslSession) {
    let id = session.id().to_vec();
    object.set_internal(Rc::new(session));
    object.props.borrow_mut().set_str("id", string(id));
}

/// The `Openssl\Session` of a session.
pub(crate) fn session_object(interp: &Interp, session: SslSession) -> Result<Value> {
    let id = session.id().to_vec();
    let value = new_object(interp, SESSION, session)?;
    if let Value::Object(object) = &value {
        object.props.borrow_mut().set_str("id", string(id));
    }
    Ok(value)
}

/// The session inside an `Openssl\Session`; `None` for another value.
pub(crate) fn session_of(value: &Value) -> Option<Rc<SslSession>> {
    super::inside(value)
}

fn failure(interp: &Interp, message: &str) -> crate::control::Unwind {
    interp.throw_new("Openssl\\OpensslException", message)
}

fn this_session(interp: &Interp, args: &Args) -> Result<Rc<SslSession>> {
    let session = args.this.as_ref().and_then(Object::internal::<SslSession>);
    session.ok_or_else(|| failure(interp, "Session is not valid"))
}

fn export(interp: &Interp, args: &mut Args) -> Result<Value> {
    let format = args.int_or(0, PEM);
    let session = this_session(interp, args)?;
    let out = match format {
        DER => noted(interp, session.to_der()),
        PEM => noted(interp, session::to_pem(&session)),
        _ => {
            return Err(interp.value_error(
                "Openssl\\Session::export(): Argument #1 ($format) must be OPENSSL_ENCODING_DER or OPENSSL_ENCODING_PEM",
            ));
        }
    };
    out.map(string).ok_or_else(|| failure(interp, "Failed to export session"))
}

fn import(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(0);
    let session = match args.int_or(1, PEM) {
        DER => noted(interp, SslSession::from_der(&data)),
        PEM => noted(interp, session::from_pem(&data)),
        _ => {
            return Err(interp.value_error(
                "Openssl\\Session::import(): Argument #2 ($format) must be OPENSSL_ENCODING_DER or OPENSSL_ENCODING_PEM",
            ));
        }
    };
    match session {
        Some(session) => session_object(interp, session),
        None => Err(failure(interp, "Failed to import session data")),
    }
}

fn is_resumable(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(session::is_resumable(this_session(interp, args)?.as_ref())))
}

fn get_timeout(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(this_session(interp, args)?.timeout()))
}

fn get_created_at(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(this_session(interp, args)?.time() as i64))
}

fn get_protocol(interp: &Interp, args: &mut Args) -> Result<Value> {
    let version = this_session(interp, args)?.protocol_version();
    let names = [
        (SslVersion::TLS1_3, "TLSv1.3"),
        (SslVersion::TLS1_2, "TLSv1.2"),
        (SslVersion::TLS1_1, "TLSv1.1"),
        (SslVersion::TLS1, "TLSv1.0"),
    ];
    Ok(names.into_iter().find(|(v, _)| *v == version).map_or(Value::Null, |(_, name)| Value::from(name)))
}

fn get_cipher(interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = session::cipher_name(this_session(interp, args)?.as_ref());
    Ok(name.map_or(Value::Null, string))
}

fn has_ticket(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(session::ticket_lifetime(this_session(interp, args)?.as_ref()).is_some()))
}

fn get_ticket_lifetime_hint(interp: &Interp, args: &mut Args) -> Result<Value> {
    let hint = session::ticket_lifetime(this_session(interp, args)?.as_ref());
    Ok(hint.map_or(Value::Null, |hint| Value::Int(hint as i64)))
}

fn serialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let session = this_session(interp, args)?;
    let pem = noted(interp, session::to_pem(&session)).ok_or_else(|| failure(interp, "Failed to serialize session"))?;
    let mut out = Array::new();
    out.set_str("pem", string(pem));
    Ok(Value::array(out))
}

fn unserialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.get(0);
    let Some(object) = args.this.clone() else { return Err(failure(interp, "Session is not valid")) };
    if object.internal::<SslSession>().is_some() {
        return Err(interp.error("Cannot call Openssl\\Session::__unserialize() on an already-initialized session"));
    }
    let Some(Value::String(pem)) = (match &data {
        Value::Array(data) => data.get_str("pem"),
        _ => None,
    }) else {
        return Err(failure(interp, "Invalid serialization data"));
    };
    let session = noted(interp, session::from_pem(&pem));
    hold(&object, session.ok_or_else(|| failure(interp, "Failed to unserialize session"))?);
    Ok(Value::Null)
}
