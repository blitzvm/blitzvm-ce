//! Packets on the wire and the reading of their fields.
//!
//! Follows `ext/mysqlnd/mysqlnd_wireprotocol.c` of php-src 8.6, The PHP Group and
//! Contributors (Andrey Hristov); BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use blitz_openssl::openssl::ssl::SslStream;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::os::unix::net::UnixStream;

/// The longest payload of one packet; longer ones continue in the next.
const LIMIT: usize = 0xFF_FFFF;

pub enum Socket {
    Tcp(TcpStream),
    Unix(UnixStream),
    Tls(Box<SslStream<TcpStream>>),
    /// What is left when the handshake of TLS fails.
    Closed,
}

fn closed() -> io::Error {
    io::ErrorKind::NotConnected.into()
}

impl Socket {
    pub fn set_read_timeout(&self, timeout: Option<std::time::Duration>) {
        let _ = match self {
            Socket::Tcp(socket) => socket.set_read_timeout(timeout),
            Socket::Unix(socket) => socket.set_read_timeout(timeout),
            Socket::Tls(stream) => stream.get_ref().set_read_timeout(timeout),
            Socket::Closed => Ok(()),
        };
    }
}

impl Read for Socket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self {
            Socket::Tcp(socket) => socket.read(buffer),
            Socket::Unix(socket) => socket.read(buffer),
            Socket::Tls(stream) => stream.read(buffer),
            Socket::Closed => Err(closed()),
        }
    }
}

impl Write for Socket {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self {
            Socket::Tcp(socket) => socket.write(data),
            Socket::Unix(socket) => socket.write(data),
            Socket::Tls(stream) => stream.write(data),
            Socket::Closed => Err(closed()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

pub struct Channel {
    socket: io::BufReader<Socket>,
    /// The number the next packet of this exchange carries.
    pub sequence: u8,
}

impl Channel {
    pub fn new(socket: Socket) -> Channel {
        Channel { socket: io::BufReader::new(socket), sequence: 0 }
    }

    /// Puts the connection under TLS. It stays closed if that fails, if the
    /// server has already sent more in the clear, or over a Unix socket,
    /// which carries no TLS.
    pub fn secure(&mut self, timeout: Option<std::time::Duration>, secure: &super::Secure) -> bool {
        let unread = !self.socket.buffer().is_empty();
        let socket = std::mem::replace(self.socket.get_mut(), Socket::Closed);
        let Socket::Tcp(socket) = socket else {
            return false;
        };
        if unread {
            return false;
        }
        let _ = socket.set_read_timeout(timeout);
        let _ = socket.set_write_timeout(timeout);
        let Some(stream) = secure(socket) else {
            return false;
        };
        let _ = stream.get_ref().set_write_timeout(None);
        *self.socket.get_mut() = Socket::Tls(Box::new(stream));
        true
    }

    pub fn set_read_timeout(&self, timeout: Option<std::time::Duration>) {
        self.socket.get_ref().set_read_timeout(timeout);
    }

    pub fn read(&mut self) -> io::Result<Vec<u8>> {
        let mut payload = Vec::new();
        loop {
            let mut header = [0; 4];
            self.socket.read_exact(&mut header)?;
            let length = u32::from_le_bytes([header[0], header[1], header[2], 0]) as usize;
            self.sequence = header[3].wrapping_add(1);
            let start = payload.len();
            payload.resize(start + length, 0);
            self.socket.read_exact(&mut payload[start..])?;
            if length < LIMIT {
                return Ok(payload);
            }
        }
    }

    pub fn write(&mut self, payload: &[u8]) -> io::Result<()> {
        let mut rest = payload;
        loop {
            let length = rest.len().min(LIMIT);
            let mut packet = (length as u32).to_le_bytes();
            packet[3] = self.sequence;
            self.sequence = self.sequence.wrapping_add(1);
            let socket = self.socket.get_mut();
            socket.write_all(&packet)?;
            socket.write_all(&rest[..length])?;
            rest = &rest[length..];
            if length < LIMIT {
                return Ok(());
            }
        }
    }
}

/// The fields of one packet; every read is `None` when the packet is too short.
#[derive(Clone)]
pub struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Reader<'a> {
        Reader { data }
    }

    pub fn left(&self) -> usize {
        self.data.len()
    }

    pub fn rest(&mut self) -> &'a [u8] {
        std::mem::take(&mut self.data)
    }

    pub fn bytes(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.data.split_at_checked(count)?;
        self.data = rest;
        Some(taken)
    }

    /// A little-endian integer of up to eight bytes.
    pub fn integer(&mut self, width: usize) -> Option<u64> {
        let bytes = self.bytes(width)?;
        Some(bytes.iter().rev().fold(0, |value, &byte| value << 8 | u64::from(byte)))
    }

    /// A length-encoded integer; `Some(None)` is NULL.
    pub fn length(&mut self) -> Option<Option<u64>> {
        Some(match self.integer(1)? {
            0xFB => None,
            0xFC => Some(self.integer(2)?),
            0xFD => Some(self.integer(3)?),
            0xFE => Some(self.integer(8)?),
            small => Some(small),
        })
    }

    /// Bytes preceded by their length; `Some(None)` is NULL.
    pub fn counted(&mut self) -> Option<Option<&'a [u8]>> {
        match self.length()? {
            Some(length) => Some(Some(self.bytes(usize::try_from(length).ok()?)?)),
            None => Some(None),
        }
    }

    pub fn terminated(&mut self) -> Option<&'a [u8]> {
        let end = self.data.iter().position(|&b| b == 0)?;
        let text = self.bytes(end)?;
        self.bytes(1)?;
        Some(text)
    }
}

pub fn put_length(out: &mut Vec<u8>, number: u64) {
    match number {
        0..=250 => out.push(number as u8),
        251..=0xFFFF => {
            out.push(0xFC);
            out.extend_from_slice(&(number as u16).to_le_bytes());
        }
        0x1_0000..=0xFF_FFFF => {
            out.push(0xFD);
            out.extend_from_slice(&(number as u32).to_le_bytes()[..3]);
        }
        _ => {
            out.push(0xFE);
            out.extend_from_slice(&number.to_le_bytes());
        }
    }
}
