//! TLS on a connected socket, set up by the `ssl` options of a stream context.
//!
//! Follows php-src 8.6 `ext/openssl/xp_ssl.c` (BSD-3-Clause, The PHP Group and
//! Contributors): what is verified, the name check and the messages.

use super::tls_session::{Refusal, Removed, Resumption};
use crate::control::Result;
use crate::interp::Interp;
use blitz_openssl::openssl::error::ErrorStack;
use blitz_openssl::openssl::hash::MessageDigest;
use blitz_openssl::openssl::nid::Nid;
use blitz_openssl::openssl::pkey::PKey;
use blitz_openssl::openssl::ssl::{
    select_next_proto, AlpnError, HandshakeError, NameType, SniError, Ssl, SslConnector, SslContext,
    SslContextBuilder, SslFiletype, SslMethod, SslOptions, SslStream, SslVerifyMode, SslVersion,
};
use std::rc::Rc;
use blitz_openssl::openssl::x509::store::X509StoreBuilder;
use blitz_openssl::openssl::x509::{X509Ref, X509};
use blitz_runtime::{Array, Value};
use std::net::IpAddr;

/// The certificate a server may present for itself.
const DEPTH_ZERO_SELF_SIGNED_CERT: i32 = 18;

#[derive(Clone)]
pub struct Settings {
    pub verify_peer: bool,
    verify_peer_name: bool,
    allow_self_signed: bool,
    verify_depth: u32,
    cafile: Option<String>,
    /// What a `cafile` of a stream wrapper holds.
    cafile_pem: Option<Vec<u8>>,
    capath: Option<String>,
    peer_name: Option<String>,
    send_name: bool,
    ciphers: Option<String>,
    security_level: Option<u32>,
    /// The `STREAM_CRYPTO_METHOD_*` bits.
    pub method: Option<i64>,
    local_cert: Option<String>,
    local_pk: Option<String>,
    passphrase: Vec<u8>,
    fingerprint: Option<Value>,
    pub capture_peer_cert: bool,
    pub capture_peer_cert_chain: bool,
    /// `alpn_protocols`: names with commas between.
    alpn: Option<String>,
    /// `min_proto_version` and `max_proto_version`.
    min_version: Option<i64>,
    max_version: Option<i64>,
    honor_cipher_order: bool,
    /// `SNI_server_certs`: a name and its certificate and key files.
    named: Vec<(String, String, String)>,
    pub resumption: Rc<Resumption>,
}

/// The `ssl` options of a context; a server does not ask for a certificate
/// unless told to.
pub fn settings(interp: &Interp, ssl: &Array, server: bool, persistent: bool) -> std::result::Result<Settings, Refusal> {
    let text = |name: &str| -> Result<Option<String>> {
        Ok(match ssl.get_str(name) {
            Some(value) => Some(String::from_utf8_lossy(&interp.to_string(&value)?).into_owned()),
            None => None,
        })
    };
    let flag = |name: &str, default: bool| ssl.get_str(name).map_or(default, |v| blitz_runtime::convert::to_bool(&v));
    let number = |name: &str| ssl.get_str(name).map(|v| blitz_runtime::convert::to_int(&v));
    let ini = |name: &str| {
        let value = interp.ini.get(name).filter(|v| !v.is_empty())?;
        Some(String::from_utf8_lossy(&value).into_owned())
    };
    let verifies = flag("verify_peer", !server);
    let resumption = Rc::new(Resumption::read(interp, ssl, server, verifies, persistent)?);
    let cafile = text("cafile")?.map(local).or_else(|| ini("openssl.cafile"));
    // php_openssl_load_stream_cafile reads it as a stream.
    let cafile_pem = match &cafile {
        Some(path) if verifies && path.contains("://") => {
            let name = Value::str(path.clone().into_bytes());
            match interp.call_value(&Value::from("file_get_contents"), vec![name])? {
                Value::String(pem) => Some(pem.to_vec()),
                _ => None,
            }
        }
        _ => None,
    };
    Ok(Settings {
        cafile_pem,
        resumption,
        verify_peer: verifies,
        verify_peer_name: flag("verify_peer_name", !server),
        allow_self_signed: flag("allow_self_signed", false),
        verify_depth: number("verify_depth").map_or(9, |n| u32::try_from(n).unwrap_or(u32::MAX)),
        cafile,
        capath: text("capath")?.or_else(|| ini("openssl.capath")),
        peer_name: text("peer_name")?,
        send_name: flag("SNI_enabled", true),
        ciphers: text("ciphers")?,
        security_level: number("security_level").and_then(|n| u32::try_from(n).ok()),
        method: number("crypto_method"),
        local_cert: text("local_cert")?.map(local),
        local_pk: text("local_pk")?.map(local),
        passphrase: text("passphrase")?.unwrap_or_default().into_bytes(),
        fingerprint: ssl.get_str("peer_fingerprint"),
        capture_peer_cert: flag("capture_peer_cert", false),
        capture_peer_cert_chain: flag("capture_peer_cert_chain", false),
        alpn: text("alpn_protocols")?,
        min_version: number("min_proto_version"),
        max_version: number("max_proto_version"),
        honor_cipher_order: flag("honor_cipher_order", true),
        named: match ssl.get_str("SNI_server_certs") {
            Some(Value::Array(certificates)) if server => named_certificates(interp, &certificates)?,
            _ => Vec::new(),
        },
    })
}

/// A file name without the `file://` in front.
fn local(path: String) -> String {
    match path.strip_prefix("file://") {
        Some(rest) => rest.to_string(),
        None => path,
    }
}

fn named_certificates(interp: &Interp, certificates: &Array) -> Result<Vec<(String, String, String)>> {
    let text = |value: &Value| -> Result<String> {
        Ok(String::from_utf8_lossy(&interp.to_string(value)?).into_owned())
    };
    let mut named = Vec::new();
    for (name, files) in certificates.pairs() {
        let name = text(&name.to_value())?;
        let (certificate, key) = match &files {
            Value::Array(files) => {
                let part = |key: &str| files.get_str(key).map_or_else(|| Ok(String::new()), |v| text(&v));
                (part("local_cert")?, part("local_pk")?)
            }
            Value::String(_) => (text(&files)?, text(&files)?),
            // Anything else names no file, which fails when it is set.
            _ => (String::new(), String::new()),
        };
        named.push((name, certificate, key));
    }
    Ok(named)
}

/// The warnings PHP gives for a connection that fails.
pub type Failure = Vec<String>;

fn library_failure(errors: &ErrorStack) -> String {
    let lines: Vec<String> =
        errors.errors().iter().map(|e| blitz_openssl::names::error_text(u64::from(e.code()))).collect();
    format!("SSL operation failed with code 1. OpenSSL Error messages:\n{}", lines.join("\n"))
}

fn failed(errors: ErrorStack) -> Failure {
    vec![library_failure(&errors)]
}

/// The versions the `STREAM_CRYPTO_METHOD_*` bits allow.
fn set_versions(builder: &mut SslContextBuilder, method: i64) -> std::result::Result<(), Failure> {
    let versions = [
        (8, SslVersion::TLS1),
        (16, SslVersion::TLS1_1),
        (32, SslVersion::TLS1_2),
        (64, SslVersion::TLS1_3),
    ];
    let chosen: Vec<SslVersion> = versions.iter().filter(|(bit, _)| method & bit != 0).map(|(_, v)| *v).collect();
    if let (Some(&low), Some(&high)) = (chosen.first(), chosen.last()) {
        builder.set_min_proto_version(Some(low)).map_err(failed)?;
        builder.set_max_proto_version(Some(high)).map_err(failed)?;
        // Old versions are only spoken at the lowest security level.
        if high == SslVersion::TLS1 || high == SslVersion::TLS1_1 {
            builder.set_security_level(0);
        }
    }
    Ok(())
}

fn set_certificate(
    builder: &mut SslContextBuilder,
    file: &str,
    key_file: &str,
    passphrase: &[u8],
) -> std::result::Result<(), Failure> {
    builder.set_certificate_chain_file(file).map_err(|_| {
        vec![format!("Unable to set local cert chain file `{file}'; Check that your cafile/capath settings include details of your certificate and its issuer")]
    })?;
    let key = std::fs::read(key_file).ok().and_then(|pem| PKey::private_key_from_pem_passphrase(&pem, passphrase).ok());
    match key {
        Some(key) => builder.set_private_key(&key).map_err(failed),
        None => builder
            .set_private_key_file(key_file, SslFiletype::PEM)
            .map_err(|_| vec![format!("Unable to set private key file `{key_file}'")]),
    }
}

/// What a client and a server set up alike.
fn configure(builder: &mut SslContextBuilder, settings: &Settings, method: i64) -> std::result::Result<(), Failure> {
    if settings.verify_peer {
        let (allow_self_signed, depth) = (settings.allow_self_signed, settings.verify_depth);
        builder.set_verify_callback(SslVerifyMode::PEER, move |valid, context| {
            if context.error_depth() > depth {
                context.set_error(blitz_openssl::openssl::x509::X509VerifyResult::APPLICATION_VERIFICATION);
                return false;
            }
            valid || (allow_self_signed && context.error().as_raw() == DEPTH_ZERO_SELF_SIGNED_CERT)
        });
        // What is named is all that is trusted: PHP's context has only that,
        // while the builder starts with the system's certificates.
        if settings.cafile.is_some() || settings.capath.is_some() {
            builder.set_cert_store(X509StoreBuilder::new().map_err(failed)?.build());
        }
        if let Some(pem) = &settings.cafile_pem {
            let found = X509::stack_from_pem(pem).unwrap_or_default();
            if found.is_empty() {
                let file = settings.cafile.as_deref().unwrap_or_default();
                return Err(vec![format!("no valid certs found cafile stream: '{file}'")]);
            }
            for certificate in found {
                // One that is there already is no failure.
                let _ = builder.cert_store_mut().add_cert(certificate);
            }
        }
        let cafile = settings.cafile.as_ref().filter(|_| settings.cafile_pem.is_none());
        if cafile.is_some() || settings.capath.is_some() {
            let locations = builder.load_verify_locations(
                cafile.map(std::path::Path::new),
                settings.capath.as_deref().map(std::path::Path::new),
            );
            if locations.is_err() {
                let file = settings.cafile.as_deref().unwrap_or_default();
                return Err(vec![match std::fs::metadata(file) {
                    Ok(_) => format!("no valid certs found cafile stream: '{file}'"),
                    Err(_) => format!("Unable to load cafile stream: `{file}'"),
                }]);
            }
        }
    } else {
        builder.set_verify(SslVerifyMode::NONE);
    }
    set_versions(builder, method)?;
    for (bit, set_low) in [(settings.min_version, true), (settings.max_version, false)] {
        let version = match bit {
            Some(4) => SslVersion::SSL3,
            Some(8) => SslVersion::TLS1,
            Some(16) => SslVersion::TLS1_1,
            Some(32) => SslVersion::TLS1_2,
            Some(64) => SslVersion::TLS1_3,
            _ => continue,
        };
        match set_low {
            true => builder.set_min_proto_version(Some(version)).map_err(failed)?,
            false => builder.set_max_proto_version(Some(version)).map_err(failed)?,
        }
    }
    if let Some(ciphers) = &settings.ciphers {
        builder.set_cipher_list(ciphers).map_err(|_| vec!["Failed setting cipher list".to_string()])?;
    }
    if let Some(level) = settings.security_level {
        builder.set_security_level(level);
    }
    if let Some(file) = &settings.local_cert {
        let key_file = settings.local_pk.as_ref().unwrap_or(file);
        set_certificate(builder, file, key_file, &settings.passphrase)?;
    }
    Ok(())
}

/// The protocol names of `alpn_protocols` as the handshake carries them.
fn protocols(list: &str) -> std::result::Result<Vec<u8>, Failure> {
    let failed = |why: &str| vec![format!("Failed setting TLS ALPN protocols, {why}")];
    let mut wire = Vec::new();
    for name in list.split(',') {
        if name.is_empty() {
            return Err(failed("protocol names must not be empty"));
        }
        let Ok(length) = u8::try_from(name.len()) else {
            return Err(failed("protocol names must not be longer than 255 bytes"));
        };
        wire.push(length);
        wire.extend_from_slice(name.as_bytes());
    }
    Ok(wire)
}

fn connector(settings: &Settings, method: i64) -> std::result::Result<SslConnector, Failure> {
    let mut builder = SslConnector::builder(SslMethod::tls_client()).map_err(failed)?;
    configure(&mut builder, settings, method)?;
    settings.resumption.configure_client(&mut builder);
    if let Some(list) = &settings.alpn {
        builder.set_alpn_protos(&protocols(list)?).map_err(failed)?;
    }
    Ok(builder.build())
}

fn server_builder(settings: &Settings, method: i64) -> std::result::Result<SslContextBuilder, Failure> {
    let mut context = SslContext::builder(SslMethod::tls_server()).map_err(failed)?;
    configure(&mut context, settings, method)?;
    if settings.honor_cipher_order {
        context.set_options(SslOptions::CIPHER_SERVER_PREFERENCE);
    }
    Ok(context)
}

/// The context of a server, and one for each name it has a certificate for.
pub fn server_context(settings: &Settings, method: i64) -> std::result::Result<Server, Failure> {
    let mut builder = server_builder(settings, method)?;
    let removed = Removed::default();
    settings.resumption.configure_server(&mut builder, &removed).map_err(failed)?;
    if let Some(list) = &settings.alpn {
        let alpn = protocols(list)?;
        builder.set_alpn_select_callback(move |_, offered| {
            // The answer has to point into what the client offered.
            let chosen = select_next_proto(&alpn, offered).ok_or(AlpnError::NOACK)?;
            let mut at = 0;
            while at < offered.len() {
                let end = at + 1 + usize::from(offered[at]);
                if offered.get(at + 1..end) == Some(chosen) {
                    return Ok(&offered[at + 1..end]);
                }
                at = end;
            }
            Err(AlpnError::NOACK)
        });
    }
    let mut named = Vec::new();
    for (name, certificate, key) in &settings.named {
        let mut context = server_builder(settings, method)?;
        set_certificate(&mut context, certificate, key, &settings.passphrase)?;
        named.push((name.clone(), context.build()));
    }
    if !named.is_empty() {
        builder.set_servername_callback(move |ssl, _| {
            let wanted = ssl.servername(NameType::HOST_NAME).map(str::to_string);
            let found = wanted.and_then(|host| named.iter().find(|(name, _)| name_matches(name, &host)));
            if let Some((_, context)) = found {
                ssl.set_ssl_context(context).map_err(|_| SniError::ALERT_FATAL)?;
            }
            Ok(())
        });
    }
    Ok(Server { context: builder.build(), removed })
}

/// The context of a server's connections.
pub struct Server {
    context: SslContext,
    pub removed: Removed,
}

impl Server {
    /// A connection with a client that is yet to shake hands.
    pub fn connection(&self) -> std::result::Result<Ssl, Failure> {
        Ssl::new(&self.context).map_err(failed)
    }
}

/// A connection with the server named `host`, yet to shake hands.
pub fn client(settings: &Settings, host: &str, method: i64) -> std::result::Result<Ssl, Failure> {
    let expected = settings.expected_name(host);
    let configuration = connector(settings, method)?
        .configure()
        .map_err(failed)?
        .use_server_name_indication(settings.send_name && expected.parse::<IpAddr>().is_err())
        .verify_hostname(false);
    let mut ssl = configuration.into_ssl(expected).map_err(failed)?;
    if let Some(session) = &settings.resumption.data {
        blitz_openssl::session::resume(&mut ssl, session).map_err(|_| {
            vec!["Failed to set session for resumption, falling back to full handshake".to_string()]
        })?;
    }
    Ok(ssl)
}

/// The warnings for a handshake that failed.
pub fn handshake_failure<S>(error: &HandshakeError<S>) -> Failure {
    let message = match error {
        HandshakeError::Failure(mid) | HandshakeError::WouldBlock(mid) => match mid.error().ssl_error() {
            Some(errors) => library_failure(errors),
            None => format!("SSL: {}", mid.error().io_error().map_or("Connection reset by peer".to_string(), |e| {
                super::stream::reason(e)
            })),
        },
        HandshakeError::SetupFailure(errors) => library_failure(errors),
    };
    vec![message]
}

impl Settings {
    /// The files of this end's certificate, by the option that names each.
    pub fn certificate_files(&mut self) -> impl Iterator<Item = (&'static str, &mut String)> {
        let certificate = self.local_cert.as_mut().map(|path| ("local_cert", path));
        let key = self.local_pk.as_mut().map(|path| ("local_pk", path));
        certificate.into_iter().chain(key)
    }

    /// The certificate and key files of each name of `SNI_server_certs`.
    pub fn named_files(&mut self) -> impl Iterator<Item = (&mut String, &mut String)> {
        self.named.iter_mut().map(|(_, certificate, key)| (certificate, key))
    }

    /// For what a server asks of a client's certificate.
    pub fn without_name_check(&self) -> Settings {
        Settings { verify_peer_name: false, ..self.clone() }
    }

    fn expected_name<'a>(&'a self, host: &'a str) -> &'a str {
        self.peer_name.as_deref().unwrap_or(host).trim_end_matches('.')
    }
}

/// Whether a name of a certificate, which may start with `*.`, stands for
/// `host`.
fn name_matches(pattern: &str, host: &str) -> bool {
    let pattern = pattern.trim_end_matches('.');
    if pattern.eq_ignore_ascii_case(host) {
        return true;
    }
    let Some((prefix, suffix)) = pattern.split_once('*') else { return false };
    let host = host.to_ascii_lowercase();
    let (prefix, suffix) = (prefix.to_ascii_lowercase(), suffix.to_ascii_lowercase());
    // One label only, and never a whole top level.
    if prefix.contains('.') || !suffix.starts_with('.') || !suffix[1..].contains('.') {
        return false;
    }
    host.len() >= prefix.len() + suffix.len()
        && host.starts_with(&prefix)
        && host.ends_with(&suffix)
        && !host[prefix.len()..host.len() - suffix.len()].contains('.')
}

/// `peer_fingerprint`: one hash told by its length, or `[algorithm => hash]`.
fn check_fingerprint(certificate: &X509Ref, expected: &Value) -> std::result::Result<(), Failure> {
    let matches = |method: &str, hash: &Value| {
        let Value::String(hash) = hash else { return false };
        let Some(digest) = MessageDigest::from_name(method) else { return false };
        let Ok(sum) = certificate.digest(digest) else { return false };
        let sum: String = sum.iter().map(|byte| format!("{byte:02x}")).collect();
        sum.as_bytes().eq_ignore_ascii_case(hash)
    };
    let failed = |message: &str| Err(vec![message.to_string()]);
    match expected {
        Value::String(hash) => match hash.len() {
            32 if matches("md5", expected) => Ok(()),
            40 if matches("sha1", expected) => Ok(()),
            32 | 40 => failed("peer_fingerprint match failure"),
            _ => failed("peer_fingerprint length doesn't match a md5 or sha1 hash"),
        },
        Value::Array(many) => {
            if many.is_empty() {
                return failed("Invalid peer_fingerprint array; [algo => fingerprint] form required");
            }
            for (method, hash) in many.pairs() {
                let blitz_runtime::Key::Str(method) = method else {
                    return failed("Invalid peer_fingerprint array; [algo => fingerprint] form required");
                };
                if !matches(&String::from_utf8_lossy(&method), &hash) {
                    return failed("peer_fingerprint match failure");
                }
            }
            Ok(())
        }
        _ => failed("Expected peer fingerprint must be a string or an array"),
    }
}

/// Whether the certificate is one for `host`: by its alternative names, else
/// by its common name.
fn check_name(certificate: &X509Ref, host: &str) -> std::result::Result<(), Failure> {
    let address: Option<IpAddr> = host.parse().ok();
    let mut named = false;
    for name in certificate.subject_alt_names().iter().flatten() {
        // A name of the service rules out the common name; an address alone
        // does not (`has_service_id` of php_openssl_matches_san_list).
        named |= name.dnsname().is_some() || name.uri().is_some() || blitz_openssl::x509::is_srv_name(name);
        if let Some(dns) = name.dnsname() {
            if address.is_none() && name_matches(dns, host) {
                return Ok(());
            }
        } else if let Some(bytes) = name.ipaddress() {
            let found = <[u8; 4]>::try_from(bytes).map(IpAddr::from).or_else(|_| <[u8; 16]>::try_from(bytes).map(IpAddr::from));
            if found.is_ok_and(|found| Some(found) == address) {
                return Ok(());
            }
        }
    }
    if named {
        return Err(vec![format!("Peer certificate subjectAltName did not match expected name `{host}'")]);
    }
    let common = certificate
        .subject_name()
        .entries_by_nid(Nid::COMMONNAME)
        .next()
        .and_then(|entry| entry.data().as_utf8().ok().map(|text| text.to_string()));
    match common {
        Some(common) if name_matches(&common, host) => Ok(()),
        Some(common) => Err(vec![format!("Peer certificate CN=`{common}' did not match expected CN=`{host}'")]),
        None => Err(vec!["Unable to locate peer certificate CN".to_string()]),
    }
}

/// What a finished handshake must still pass: the certificate of the other
/// end, as the settings ask.
pub fn verify<S>(settings: &Settings, host: &str, stream: &SslStream<S>) -> std::result::Result<(), Failure> {
    if !(settings.verify_peer || settings.verify_peer_name || settings.fingerprint.is_some()) {
        return Ok(());
    }
    let Some(certificate) = stream.ssl().peer_certificate() else {
        return Err(vec!["Could not get peer certificate".to_string()]);
    };
    if settings.verify_peer {
        let result = stream.ssl().verify_result();
        let accepted = result == blitz_openssl::openssl::x509::X509VerifyResult::OK
            || (settings.allow_self_signed && result.as_raw() == DEPTH_ZERO_SELF_SIGNED_CERT);
        if !accepted {
            let code = result.as_raw();
            return Err(vec![format!("Could not verify peer: code:{code} {}", result.error_string())]);
        }
    }
    if let Some(expected) = &settings.fingerprint {
        check_fingerprint(&certificate, expected)?;
    }
    if settings.verify_peer_name {
        check_name(&certificate, settings.expected_name(host))?;
    }
    Ok(())
}
