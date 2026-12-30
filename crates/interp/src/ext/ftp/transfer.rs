//! Moving file contents between a stream and a data connection, at once or a
//! buffer at a time (`ftp_nb_*`). Follows php-src ext/ftp/ftp.c.

use super::channel::Channel;
use super::client::BUFFER;
use crate::control::Result;
use crate::ext::standard::file::{close_stream, stream};
use crate::interp::Interp;
use blitz_runtime::Resource;
use std::io::{Read, Write};
use std::rc::Rc;

/// A transfer under way: its data connection and the local stream.
pub struct Transfer {
    pub data: Channel,
    pub local: Rc<Resource>,
    /// From the local stream to the server.
    pub sending: bool,
    /// Line ends are CR LF on the wire.
    pub ascii: bool,
    /// A CR was received whose LF may follow.
    pending_cr: bool,
    /// The local stream was opened for this transfer.
    pub owns_local: bool,
}

pub enum Step {
    More,
    /// Everything has been moved; the server is still to confirm it.
    Done,
    Failed,
}

impl Transfer {
    pub fn new(data: Channel, local: Rc<Resource>, sending: bool, ascii: bool) -> Transfer {
        Transfer { data, local, sending, ascii, pending_cr: false, owns_local: false }
    }

    /// Moves one buffer.
    pub fn step(&mut self, interp: &Interp, function: &str) -> Result<Step> {
        match self.sending {
            true => self.send(interp, function),
            false => self.receive(interp, function),
        }
    }

    /// Moves all that is left.
    pub fn run(&mut self, interp: &Interp, function: &str) -> Result<bool> {
        loop {
            match self.step(interp, function)? {
                Step::More => {}
                Step::Done => return Ok(true),
                Step::Failed => return Ok(false),
            }
        }
    }

    fn write_local(&self, interp: &Interp, function: &str, bytes: &[u8]) -> Result<bool> {
        let written = stream::with_stream(interp, function, "stream", Some(self.local.clone()), |local| {
            local.write(interp, bytes).is_ok_and(|n| n == bytes.len())
        })?;
        Ok(written)
    }

    fn receive(&mut self, interp: &Interp, function: &str) -> Result<Step> {
        let mut buffer = [0; BUFFER];
        let Ok(received) = self.data.read(&mut buffer) else {
            return Ok(Step::Failed);
        };
        if received == 0 {
            if std::mem::take(&mut self.pending_cr) {
                self.write_local(interp, function, b"\r")?;
            }
            return Ok(Step::Done);
        }
        let mut bytes = &buffer[..received];
        let mut text = Vec::new();
        if self.ascii {
            // CR LF becomes LF; a CR on its own stays.
            if std::mem::take(&mut self.pending_cr) && bytes[0] != b'\n' {
                text.push(b'\r');
            }
            for (at, &byte) in bytes.iter().enumerate() {
                match (byte, bytes.get(at + 1)) {
                    (b'\r', Some(b'\n')) => {}
                    (b'\r', None) => self.pending_cr = true,
                    _ => text.push(byte),
                }
            }
            bytes = &text;
        }
        Ok(if self.write_local(interp, function, bytes)? { Step::More } else { Step::Failed })
    }

    fn send(&mut self, interp: &Interp, function: &str) -> Result<Step> {
        let read = stream::with_stream(interp, function, "stream", Some(self.local.clone()), |local| {
            local.read(interp, BUFFER).map(|bytes| (bytes, local.eof))
        })?;
        let Ok((mut bytes, at_end)) = read else {
            return Ok(Step::Failed);
        };
        let nothing = bytes.is_empty();
        if self.ascii {
            let mut text = Vec::with_capacity(bytes.len());
            for byte in bytes {
                if byte == b'\n' {
                    text.push(b'\r');
                }
                text.push(byte);
            }
            bytes = text;
        }
        if self.data.write_all(&bytes).is_err() {
            return Ok(Step::Failed);
        }
        Ok(if nothing || at_end { Step::Done } else { Step::More })
    }

    /// Closes the data connection, and the local stream if it is the
    /// transfer's own.
    pub fn finish(self, interp: &Interp) -> Result<()> {
        self.data.close();
        if self.owns_local {
            close(interp, &self.local)?;
        }
        Ok(())
    }
}

/// Closes a stream this extension opened.
pub fn close(interp: &Interp, local: &Rc<Resource>) -> Result<()> {
    let data = local.data.borrow_mut().take();
    if let Some(data) = data
        && let Ok(stream) = data.downcast::<stream::Stream>()
    {
        close_stream(interp, *stream)?;
    }
    Ok(())
}
