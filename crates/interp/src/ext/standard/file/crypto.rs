//! TLS on a socket stream: the handshake as client or server, waiting or
//! not. Follows php-src 8.6 ext/openssl/xp_ssl.c (BSD-3-Clause, The PHP Group
//! and Contributors).

use super::socket::{crypto_status, wait, Crypto, Socket, Wire};
use super::tls::{self, Settings};
use super::tls_session::{Asked, Bound, Removed, EARLY_DATA_CHUNK};
use blitz_openssl::openssl::ssl::{ErrorCode, HandshakeError, SslRef, SslStream};
#[allow(deprecated)]
use blitz_openssl::openssl::ssl::SslStreamBuilder;
use blitz_openssl::openssl::x509::X509;
use blitz_openssl::session;
use blitz_runtime::{Array, Value};
use rustix::event::PollFlags;
use std::os::fd::AsFd;
use std::time::Instant;

/// The certificates the other end sent, for the context to keep.
#[derive(Default)]
pub struct Sent {
    pub certificate: Option<X509>,
    pub chain: Vec<X509>,
}

impl Sent {
    fn of(ssl: &SslRef) -> Sent {
        let certificate = ssl.peer_certificate();
        // A server's list leaves out the client's own certificate.
        let own = ssl.is_server().then(|| certificate.clone()).flatten();
        let listed = ssl.peer_cert_chain().into_iter().flatten().map(|c| c.to_owned());
        Sent { chain: own.into_iter().chain(listed).collect(), certificate }
    }
}

type Outcome = Result<SslStream<Wire>, HandshakeError<Wire>>;

/// A connection that is still sending or reading early data.
#[allow(deprecated)]
pub struct Early {
    builder: SslStreamBuilder<Wire>,
    written: usize,
}

impl Socket {
    /// Goes on with a handshake, or starts one; `true` when it is done and
    /// `false` when a non-blocking socket has to be asked again. Bit 0 of
    /// `method` says that this end is the client.
    pub fn enable_crypto(
        &mut self,
        settings: &Settings,
        method: i64,
        sent: &mut Sent,
        asked: &mut Asked,
    ) -> Result<bool, tls::Failure> {
        let client = method & 1 == 1;
        let blocking = self.blocking;
        // The handshake is stepped through, so that it can be given up.
        let _ = rustix::io::ioctl_fionbio(&self.fd, true);
        let finished = self.handshake(settings, method, client, sent, asked);
        let _ = rustix::io::ioctl_fionbio(&self.fd, !blocking);
        let Some(stream) = finished? else {
            return Ok(false);
        };
        *sent = Sent::of(stream.ssl());
        if client {
            tls::verify(settings, &self.host, &stream)?;
        } else if settings.verify_peer {
            // A server that asks for a certificate must get a good one.
            tls::verify(&settings.without_name_check(), &self.host, &stream)?;
        }
        self.wanted = 0;
        self.crypto = Crypto::On(Box::new(stream));
        Ok(true)
    }

    fn handshake(
        &mut self,
        settings: &Settings,
        method: i64,
        client: bool,
        sent: &mut Sent,
        asked: &mut Asked,
    ) -> Result<Option<SslStream<Wire>>, tls::Failure> {
        let deadline = self.connect_timeout.and_then(|t| Instant::now().checked_add(t));
        let mut outcome: Outcome = match std::mem::replace(&mut self.crypto, Crypto::Off) {
            Crypto::Waiting(mid) => match &self.bound {
                Some(bound) => bound.link.clone().during(asked, || mid.handshake()),
                None => mid.handshake(),
            },
            Crypto::On(stream) => {
                self.crypto = Crypto::On(stream);
                return Err(vec!["SSL/TLS already set-up for this stream".to_string()]);
            }
            Crypto::Early(early) => match self.early_data_handshake(early, client, deadline, asked)? {
                Some(outcome) => outcome,
                None => return Ok(None),
            },
            Crypto::Off => match self.start_handshake(settings, method, client, deadline, asked)? {
                Some(outcome) => outcome,
                None => return Ok(None),
            },
        };
        loop {
            match outcome {
                Ok(stream) => return Ok(Some(stream)),
                Err(HandshakeError::WouldBlock(mid)) => {
                    self.wanted = crypto_status(mid.error().code());
                    if !self.blocking {
                        self.crypto = Crypto::Waiting(Box::new(mid));
                        return Ok(None);
                    }
                    self.wait_for_handshake(mid.error().code(), deadline)?;
                    outcome = match &self.bound {
                        Some(bound) => bound.link.clone().during(asked, || mid.handshake()),
                        None => mid.handshake(),
                    };
                }
                Err(error) => {
                    if let HandshakeError::Failure(mid) = &error {
                        *sent = Sent::of(mid.ssl());
                    }
                    return Err(tls::handshake_failure(&error));
                }
            }
        }
    }

    /// The first step of a new connection, after the early data if it has any.
    fn start_handshake(
        &mut self,
        settings: &Settings,
        method: i64,
        client: bool,
        deadline: Option<Instant>,
        asked: &mut Asked,
    ) -> Result<Option<Outcome>, tls::Failure> {
        let (mut ssl, removed) = match (client, &self.shared) {
            (true, _) => (tls::client(settings, &self.host, method)?, Removed::default()),
            (false, Some(server)) => (server.connection()?, server.removed.clone()),
            (false, None) => {
                let server = tls::server_context(settings, method)?;
                (server.connection()?, server.removed.clone())
            }
        };
        let link = session::attach(&mut ssl);
        let early = match client {
            true => !settings.resumption.early_data.is_empty() && session::takes_early_data(&ssl),
            false => session::reads_early_data(&ssl),
        };
        let resumption = settings.resumption.clone();
        self.bound = Some(Box::new(Bound { resumption, link: link.clone(), removed, early }));
        let wire = Wire(self.fd.clone());
        if !early {
            return Ok(Some(link.during(asked, || match client {
                true => ssl.connect(wire),
                false => ssl.accept(wire),
            })));
        }
        #[allow(deprecated)]
        let mut builder = SslStreamBuilder::new(ssl, wire);
        #[allow(deprecated)]
        match client {
            true => builder.set_connect_state(),
            false => builder.set_accept_state(),
        }
        self.early_data_handshake(Box::new(Early { builder, written: 0 }), client, deadline, asked)
    }

    /// Sends or reads the early data, then goes on with the handshake;
    /// `None` when a non-blocking socket has to be asked again.
    #[allow(deprecated)]
    fn early_data_handshake(
        &mut self,
        mut early: Box<Early>,
        client: bool,
        deadline: Option<Instant>,
        asked: &mut Asked,
    ) -> Result<Option<Outcome>, tls::Failure> {
        let Some(link) = self.bound.as_ref().map(|bound| bound.link.clone()) else {
            return Err(vec!["SSL context lost during the handshake".to_string()]);
        };
        let data = asked.early_data_to_send();
        let mut buffer = vec![0; EARLY_DATA_CHUNK as usize];
        loop {
            let step = link.during(asked, || match client {
                true => early.builder.write_early_data(&data[early.written.min(data.len())..]),
                false => early.builder.read_early_data(&mut buffer),
            });
            match step {
                Ok(count) if client => {
                    early.written += count;
                    if early.written >= data.len() {
                        break;
                    }
                }
                Ok(0) => break,
                Ok(count) => asked.early_data(&buffer[..count]),
                Err(e) if matches!(e.code(), ErrorCode::WANT_READ | ErrorCode::WANT_WRITE) => {
                    self.wanted = crypto_status(e.code());
                    if !self.blocking {
                        self.crypto = Crypto::Early(early);
                        return Ok(None);
                    }
                    self.wait_for_handshake(e.code(), deadline)?;
                }
                // The handshake that follows says what is wrong.
                Err(_) => break,
            }
        }
        let builder = early.builder;
        Ok(Some(link.during(asked, || match client {
            true => builder.connect(),
            false => builder.accept(),
        })))
    }

    fn wait_for_handshake(&self, code: ErrorCode, deadline: Option<Instant>) -> Result<(), tls::Failure> {
        let events = match code {
            ErrorCode::WANT_WRITE => PollFlags::OUT,
            _ => PollFlags::IN,
        };
        let left = deadline.map(|d| d.saturating_duration_since(Instant::now()));
        match wait(self.fd.as_fd(), events, left) {
            true => Ok(()),
            false => Err(vec!["SSL: Handshake timed out".to_string()]),
        }
    }

    pub fn disable_crypto(&mut self) {
        if let Crypto::On(mut stream) = std::mem::replace(&mut self.crypto, Crypto::Off) {
            let _ = stream.shutdown();
        }
    }

    /// What `stream_get_meta_data` says of the TLS session.
    pub fn crypto_meta_data(&self) -> Option<Array> {
        let Crypto::On(stream) = &self.crypto else {
            return None;
        };
        let ssl = stream.ssl();
        let mut out = Array::new();
        out.set_str("protocol", Value::from(ssl.version_str()));
        if let Some(cipher) = ssl.current_cipher() {
            out.set_str("cipher_name", Value::from(cipher.name()));
            out.set_str("cipher_bits", i64::from(cipher.bits().secret));
            out.set_str("cipher_version", Value::from(cipher.version()));
        }
        out.set_str("session_reused", ssl.session_reused());
        if self.bound.as_ref().is_some_and(|bound| bound.early) {
            out.set_str("early_data", Value::from(session::early_data_status(ssl)));
        }
        if let Some(protocol) = ssl.selected_alpn_protocol() {
            out.set_str("alpn_protocol", Value::str(protocol.to_vec()));
        }
        Some(out)
    }
}
