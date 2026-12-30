//! Writing a response, and the log on standard error.

use crate::status::reason;
use blitz_interp::web::{Client, Ending, Head};
use std::io::{self, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;
use std::cell::Cell;
use std::rc::Rc;

/// Set when there is more than one worker: lines then name the process.
/// Per process, as the workers are.
static NAME_PROCESS: AtomicBool = AtomicBool::new(false);

pub fn name_process_in_log() {
    NAME_PROCESS.store(true, Ordering::Relaxed);
}

/// How much is logged, as PHP numbers it: a line is left out when its level is
/// above this. `-q` lowers it. Per process.
static LOG_LEVEL: AtomicU8 = AtomicU8::new(MESSAGE);
const PROCESS: u8 = 1;
const ERROR: u8 = 2;
const MESSAGE: u8 = 3;

/// Each `-q` takes away one level; the lines about the process always stay.
pub fn be_quiet(times: u8) {
    LOG_LEVEL.store(MESSAGE.saturating_sub(times).max(PROCESS), Ordering::Relaxed);
}

/// A line of the log about a request, with the local time.
pub fn log(message: &str) {
    log_bytes(MESSAGE, message.as_bytes());
}

/// A line about something that went wrong.
pub fn log_error(message: &str) {
    log_bytes(ERROR, message.as_bytes());
}

/// A line about the server itself.
pub fn log_process(message: &str) {
    log_bytes(PROCESS, message.as_bytes());
}

fn log_bytes(level: u8, message: &[u8]) {
    if LOG_LEVEL.load(Ordering::Relaxed) < level {
        return;
    }
    let time = jiff::Zoned::now().strftime("%a %b %e %H:%M:%S %Y").to_string();
    let process = if NAME_PROCESS.load(Ordering::Relaxed) { format!("[{}] ", std::process::id()) } else { String::new() };
    let line = [format!("{process}[{time}] ").as_bytes(), message, b"\n"].concat();
    let _ = io::stderr().write_all(&line);
}

/// "Thu, 19 Nov 1981 08:52:00 GMT"
fn date() -> String {
    jiff::Timestamp::now().to_zoned(jiff::tz::TimeZone::UTC).strftime("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

/// The status line and the headers every response has. `own` are the lines
/// that follow, and a `Date` among them stands.
pub fn head(minor: u8, status: i64, status_line: Option<&[u8]>, own: &[Vec<u8>]) -> Vec<u8> {
    let mut out = match status_line {
        Some(line) => line.to_vec(),
        None => format!("HTTP/1.{minor} {status} {}", reason(status)).into_bytes(),
    };
    out.extend_from_slice(b"\r\n");
    if !own.iter().any(|line| line.len() > 5 && line[..5].eq_ignore_ascii_case(b"Date:")) {
        out.extend(format!("Date: {}\r\n", date()).bytes());
    }
    out.extend_from_slice(b"Connection: close\r\n");
    for line in own.iter().filter(|line| !line.is_empty()) {
        out.extend_from_slice(line);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"\r\n");
    out
}

/// One connection and what the log says of its request.
pub struct Connection {
    pub stream: TcpStream,
    /// "address:port"
    pub peer: String,
    pub method: String,
    pub target: Vec<u8>,
    pub minor: u8,
}

impl Connection {
    /// "[status]: METHOD target - message"
    pub fn log_status(&self, status: i64, message: &[u8]) {
        let mut line = format!("{} [{status}]: {} ", self.peer, self.method).into_bytes();
        line.extend_from_slice(&self.target);
        if !message.is_empty() {
            line.extend_from_slice(b" - ");
            line.extend_from_slice(message);
        }
        log_bytes(MESSAGE, &line);
    }

    /// The same connection to write to after this value is gone.
    pub fn try_clone(&self) -> io::Result<Connection> {
        Ok(Connection {
            stream: self.stream.try_clone()?,
            peer: self.peer.clone(),
            method: self.method.clone(),
            target: self.target.clone(),
            minor: self.minor,
        })
    }

    pub fn close(&self) {
        let _ = self.stream.shutdown(Shutdown::Write);
        log(&format!("{} Closing", self.peer));
    }
}

/// The response of a script.
pub struct Scripted {
    pub connection: Connection,
    /// A `Status:` header sets the status line, as behind a FastCGI server.
    pub status_header: bool,
    /// Held until the response is complete.
    pub busy: Option<Busy>,
    /// No line for the status, as for what a router script answered.
    pub quiet: Rc<Cell<bool>>,
}

/// One request the interpreter has not finished: while there is any, no new
/// connection is accepted, so that an idle worker process gets it.
pub struct Busy(Arc<AtomicUsize>);

impl Busy {
    pub fn new(count: &Arc<AtomicUsize>) -> Busy {
        count.fetch_add(1, Ordering::SeqCst);
        Busy(count.clone())
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Client for Scripted {
    fn send_head(&mut self, sent: &Head) -> io::Result<()> {
        let mut lines = sent.lines.to_vec();
        let mut status_line = sent.status_line.map(<[u8]>::to_vec);
        if self.status_header
            && let Some(at) = lines.iter().position(|l| l.len() > 7 && l[..7].eq_ignore_ascii_case(b"Status:"))
        {
            let status = lines.remove(at);
            status_line = Some([format!("HTTP/1.{} ", self.connection.minor).as_bytes(), status[7..].trim_ascii()].concat());
        }
        let out = head(self.connection.minor, sent.status, status_line.as_deref(), &lines);
        self.connection.stream.write_all(&out)
    }

    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.connection.stream.write_all(data)
    }

    fn finish(&mut self, ending: &Ending) {
        let message = ending.fatal.as_ref().map_or_else(Vec::new, |(message, file, line)| {
            [message.as_slice(), b" in ", file, format!(" on line {line}").as_bytes()].concat()
        });
        if !self.quiet.get() {
            self.connection.log_status(ending.status, &message);
        }
        self.busy = None;
        self.connection.close();
    }

    fn log(&mut self, message: &[u8]) {
        log_bytes(MESSAGE, message);
    }
}
