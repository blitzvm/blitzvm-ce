//! One connection of an FTP session, in the clear or under TLS.

use blitz_openssl::openssl::ssl::{Ssl, SslConnector, SslContext, SslMethod, SslOptions, SslStream, SslVerifyMode};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

pub enum Channel {
    Plain(TcpStream),
    Secure(Box<SslStream<TcpStream>>),
}

/// The settings of every TLS connection of a session. As PHP's ftp extension
/// does, it takes any certificate.
pub fn tls_context() -> Option<SslContext> {
    let mut builder = SslConnector::builder(SslMethod::tls_client()).ok()?;
    builder.set_verify(SslVerifyMode::NONE);
    builder.set_options(SslOptions::ALL);
    Some(builder.build().into_context())
}

impl Channel {
    pub fn connect(address: &SocketAddr, timeout: Duration) -> io::Result<Channel> {
        let socket = TcpStream::connect_timeout(address, timeout)?;
        Ok(Channel::plain(socket, timeout))
    }

    pub fn plain(socket: TcpStream, timeout: Duration) -> Channel {
        let channel = Channel::Plain(socket);
        channel.set_timeout(timeout);
        channel
    }

    pub fn set_timeout(&self, timeout: Duration) {
        // Neither can fail for a time that is not zero.
        let _ = self.socket().set_read_timeout(Some(timeout));
        let _ = self.socket().set_write_timeout(Some(timeout));
    }

    pub fn socket(&self) -> &TcpStream {
        match self {
            Channel::Plain(socket) => socket,
            Channel::Secure(stream) => stream.get_ref(),
        }
    }

    /// Starts TLS on the connection; a data connection resumes the session of
    /// the control connection, which many servers insist on.
    pub fn secure(self, context: &SslContext, resume: Option<&Channel>) -> Option<Channel> {
        let Channel::Plain(socket) = self else {
            return Some(self);
        };
        let mut ssl = Ssl::new(context).ok()?;
        if let Some(Channel::Secure(control)) = resume {
            blitz_openssl::ssl::resume_session(&mut ssl, control.ssl()).ok()?;
        }
        ssl.connect(socket).ok().map(|stream| Channel::Secure(Box::new(stream)))
    }

    /// Whether there is something to read within a second.
    pub fn readable(&self, timeout: Duration) -> bool {
        if let Channel::Secure(stream) = self
            && stream.ssl().pending() > 0
        {
            return true;
        }
        let socket = self.socket();
        let _ = socket.set_read_timeout(Some(Duration::from_secs(1)));
        let waiting = socket.peek(&mut [0]).is_err_and(|error| timed_out(&error));
        let _ = socket.set_read_timeout(Some(timeout));
        !waiting
    }

    pub fn close(mut self) {
        if let Channel::Secure(stream) = &mut self {
            // The other end may be gone already.
            let _ = stream.shutdown();
        }
    }
}

/// A socket that waited for its whole time says it "would block".
pub fn timed_out(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut)
}

/// The warning of a wait that was too long.
pub const TIMED_OUT: &str = "Connection timed out";

impl Read for Channel {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Channel::Plain(socket) => socket.read(buffer),
            Channel::Secure(stream) => stream.read(buffer),
        }
    }
}

impl Write for Channel {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self {
            Channel::Plain(socket) => socket.write(data),
            Channel::Secure(stream) => stream.write(data),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
