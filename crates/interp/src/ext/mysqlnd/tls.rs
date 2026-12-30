//! TLS for a connection that asks for it, set up as mysqlnd does it: the
//! options become those of a stream's `ssl` context and the TLS of the
//! streams does the rest. Follows php-src 8.6 ext/mysqlnd/mysqlnd_vio.c
//! (`enable_ssl`) and mysqlnd_commands.c (`enable_ssl`) (BSD-3-Clause, The
//! PHP Group and Contributors).

use crate::control::Result;
use crate::ext::standard::file::tls::{self, Settings};
use crate::ext::standard::file::tls_session::Refusal;
use crate::ext::standard::file::transport::check_file;
use crate::interp::Interp;
use blitz_openssl::openssl::ssl::SslStream;
use blitz_runtime::{Array, Value};
use std::net::TcpStream;

/// `STREAM_CRYPTO_METHOD_TLS_CLIENT`.
const TLS_CLIENT: i64 = 121;

/// What a script asked of the connection's TLS: `mysqli_ssl_set`, the
/// `PDO::MYSQL_ATTR_SSL_*` attributes and the client flags.
#[derive(Clone, Default)]
pub struct Wanted {
    pub key: Option<Vec<u8>>,
    pub certificate: Option<Vec<u8>>,
    pub ca: Option<Vec<u8>>,
    pub ca_path: Option<Vec<u8>>,
    pub ciphers: Option<Vec<u8>>,
    /// `MYSQLI_CLIENT_SSL`.
    pub flag: bool,
    /// Whether the server's certificate is to be verified; `None` when the
    /// script does not say.
    pub verify: Option<bool>,
}

impl Wanted {
    fn files(&self) -> [(&'static str, &Option<Vec<u8>>); 5] {
        [
            ("local_pk", &self.key),
            ("local_cert", &self.certificate),
            ("cafile", &self.ca),
            ("capath", &self.ca_path),
            ("ciphers", &self.ciphers),
        ]
    }

    /// Whether the connection has to be encrypted
    /// (mysqlnd_conn_data::connect). Saying whether to verify does not ask.
    pub fn asked(&self) -> bool {
        self.flag || self.files().iter().any(|(_, value)| value.is_some())
    }

    /// The `ssl` options. With nothing to verify against and no word on it,
    /// the certificate is not verified.
    fn context(&self) -> std::result::Result<Array, tls::Failure> {
        let mut ssl = Array::new();
        let mut any = false;
        for (name, value) in self.files() {
            let Some(value) = value else { continue };
            any = true;
            if name == "local_pk" && self.certificate.is_none() {
                continue;
            }
            // The C library takes each up to its first NUL.
            let value = value.split(|&b| b == 0).next().unwrap_or_default();
            // Another file could bear the name that would be left of it.
            if std::str::from_utf8(value).is_err() {
                return Err(vec![format!("The SSL option {name} must be valid UTF-8")]);
            }
            ssl.set_str(name, Value::str(value.to_vec()));
        }
        // A certificate without a key holds it itself; a key without a
        // certificate is not looked at (php_openssl_set_local_cert).
        if self.key.is_none() && let Some(certificate) = ssl.get_str("local_cert") {
            ssl.set_str("local_pk", certificate);
        }
        let verify = self.verify.unwrap_or(any);
        ssl.set_str("verify_peer", Value::Bool(verify));
        ssl.set_str("verify_peer_name", Value::Bool(verify));
        if !verify {
            ssl.set_str("allow_self_signed", Value::Bool(true));
        }
        Ok(ssl)
    }

    fn settings(&self, interp: &Interp, function: &str) -> Result<std::result::Result<Settings, tls::Failure>> {
        let ssl = match self.context() {
            Ok(ssl) => ssl,
            Err(failure) => return Ok(Err(failure)),
        };
        let mut settings = match tls::settings(interp, &ssl, false, false) {
            Ok(settings) => settings,
            Err(Refusal::Warned(warning)) => return Ok(Err(vec![warning])),
            Err(Refusal::Thrown(unwind)) => return Err(unwind),
        };
        // `open_basedir` holds for this end's own files.
        for (what, path) in settings.certificate_files() {
            match check_file(interp, function, what, path)? {
                Ok(full) => *path = full,
                Err(failure) => return Ok(Err(failure)),
            }
        }
        Ok(Ok(settings))
    }

    /// Shakes hands with the server named `host` and checks its certificate;
    /// `Err` holds the warnings of a failure.
    pub fn handshake(
        &self,
        interp: &Interp,
        function: &str,
        host: &[u8],
        socket: TcpStream,
    ) -> Result<std::result::Result<SslStream<TcpStream>, tls::Failure>> {
        let settings = match self.settings(interp, function)? {
            Ok(settings) => settings,
            Err(failure) => return Ok(Err(failure)),
        };
        let host = String::from_utf8_lossy(host);
        let shaken = tls::client(&settings, &host, TLS_CLIENT).and_then(|ssl| {
            let stream = ssl.connect(socket).map_err(|error| tls::handshake_failure(&error))?;
            tls::verify(&settings, &host, &stream)?;
            Ok(stream)
        });
        Ok(shaken)
    }
}
