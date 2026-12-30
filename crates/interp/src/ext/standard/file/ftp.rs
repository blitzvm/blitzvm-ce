//! The `ftp://` and `ftps://` wrapper: one file over a passive data
//! connection, directory lists and the file system functions.
//!
//! Translated from php-src 8.6 ext/standard/ftp_fopen_wrapper.c
//! (Copyright The PHP Group and Contributors), Modified BSD License
//! (BSD-3-Clause). Progress notifications are not sent.

use super::context;
use super::socket::Socket;
use super::stream::{Backend, Stream};
use super::transport;
use super::uri_parser::UriParser;
use crate::control::Result;
use crate::ext::standard::strings::encoding::url::Url;
use crate::ext::standard::strings::encoding::url_decode;
use crate::interp::Interp;
use blitz_runtime::convert::{to_bool, to_float, to_int};
use blitz_runtime::Value;
use std::time::Duration;

/// The longest reply line that is read.
const LINE: usize = 511;

/// Why something did not work, for the warning of the caller; empty when
/// there is nothing to add.
pub type Attempt<T> = Result<std::result::Result<T, String>>;

/// Whether the wrapper takes `path`.
pub fn handles(path: &[u8]) -> bool {
    let starts = |prefix: &[u8]| path.get(..prefix.len()).is_some_and(|s| s.eq_ignore_ascii_case(prefix));
    starts(b"ftp://") || starts(b"ftps://")
}

/// The control connection of a session.
struct Control {
    socket: Socket,
    /// The last reply line, with its end.
    line: Vec<u8>,
}

impl Control {
    /// Reads up to a complete status line and gives its code, or 0.
    fn reply(&mut self) -> i64 {
        let mut eof = false;
        self.line.clear();
        while let Some(line) = self.socket.read_line(LINE, 8192, &mut eof) {
            let complete = line.len() > 3 && line[..3].iter().all(u8::is_ascii_digit) && line[3] == b' ';
            self.line = line;
            if complete {
                return self.line[..3].iter().fold(0, |code, &d| code * 10 + i64::from(d - b'0'));
            }
        }
        0
    }

    fn command(&mut self, words: &[&[u8]]) -> i64 {
        let line = [words.join(&b' ').as_slice(), b"\r\n"].concat();
        // A lost connection shows in the reply.
        let _ = self.socket.write(&line);
        self.reply()
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.line).into_owned()
    }

    fn reports(&self) -> String {
        match self.line.is_empty() {
            true => String::new(),
            false => format!("FTP server reports {}", self.text()),
        }
    }
}

fn ok(code: i64) -> bool {
    (200..=299).contains(&code)
}

/// The components of the URL, as the parser of the context reads them.
fn parse(interp: &Interp, function: &str, path: &[u8], context: &Value) -> Result<Option<Url>> {
    let option = context::option(context, "ftp", "uri_parser_class");
    let Some(parser) = UriParser::named(option.as_ref()) else {
        let message = format!("{function}(): Provided stream context has invalid value for the \"uri_parser_class\" option");
        return Err(interp.value_error(message));
    };
    Ok(parser.parse(interp, path)?.map(|(url, _)| url))
}

fn connect_to(interp: &Interp, function: &str, host: &[u8], port: u16, context: &Value) -> Attempt<Socket> {
    let name = [b"tcp://", host, format!(":{port}").as_bytes()].concat();
    let seconds = interp.ini.get("default_socket_timeout").map_or(60.0, |v| to_float(&Value::str(v.to_vec())));
    let timeout = Duration::try_from_secs_f64(seconds).ok();
    transport::connect(interp, function, &name, timeout, context.clone())
}

/// A logged in control connection and the URL it is for, with a path.
struct Session {
    control: Control,
    path: Vec<u8>,
    host: Vec<u8>,
    encrypt_data: bool,
}

fn login(interp: &Interp, function: &str, path: &[u8], context: &Value) -> Attempt<Session> {
    let none = Ok(Err(String::new()));
    if !interp.ini.get_bool("allow_url_fopen") {
        let why = "wrapper is disabled in the server configuration by allow_url_fopen=0";
        interp.warning(format!("{function}(): ftp:// {why}"))?;
        return none;
    }
    let Some(url) = parse(interp, function, path, context)? else {
        return none;
    };
    let (Some(resource), Some(host)) = (url.path.clone(), url.host.clone()) else {
        return none;
    };
    // Nothing of the URL may start another command.
    if resource.iter().any(u8::is_ascii_control) {
        return none;
    }
    let secure = url.scheme.as_ref().is_some_and(|s| s.eq_ignore_ascii_case(b"ftps"));
    let port = url.port.filter(|&p| p != 0).unwrap_or(21);
    let socket = match connect_to(interp, function, &host, port, context)? {
        Ok(socket) => socket,
        Err(why) => {
            let at = String::from_utf8_lossy(&host);
            interp.warning(format!("{function}(): Unable to connect to tcp://{at}:{port} ({why})"))?;
            return none;
        }
    };
    let mut control = Control { socket, line: Vec::new() };
    if !ok(control.reply()) {
        return none;
    }
    let mut encrypt_data = false;
    if secure {
        let mut old_server = false;
        if control.command(&[b"AUTH TLS"]) != 234 {
            if control.command(&[b"AUTH SSL"]) != 334 {
                return Ok(Err("Server doesn't support FTPS.".to_string()));
            }
            old_server = true;
        }
        if !transport::encrypt(interp, function, &mut control.socket, &host)? {
            return Ok(Err("Unable to activate SSL mode".to_string()));
        }
        control.command(&[b"PBSZ 0"]);
        encrypt_data = ok(control.command(&[b"PROT P"])) || old_server;
    }
    let decoded = |part: &[u8]| {
        let decoded = url_decode(part, true);
        (!decoded.iter().any(u8::is_ascii_control)).then_some(decoded)
    };
    let user = match &url.user {
        None => b"anonymous".to_vec(),
        Some(user) => match decoded(user) {
            Some(user) => user,
            None => {
                let shown = String::from_utf8_lossy(&url_decode(user, true)).into_owned();
                return Ok(Err(format!("Invalid login {shown}")));
            }
        },
    };
    let mut code = control.command(&[b"USER", &user]);
    if (300..=399).contains(&code) {
        let password = match &url.pass {
            Some(password) => match decoded(password) {
                Some(password) => password,
                None => {
                    let shown = String::from_utf8_lossy(&url_decode(password, true)).into_owned();
                    return Ok(Err(format!("Invalid password {shown}")));
                }
            },
            None => match interp.ini.get("from") {
                Some(from) if !from.is_empty() => from.to_vec(),
                _ => b"anonymous".to_vec(),
            },
        };
        code = control.command(&[b"PASS", &password]);
    }
    if !ok(code) {
        return none;
    }
    Ok(Ok(Session { control, path: resource, host, encrypt_data }))
}

/// Asks for a passive data connection: where it listens.
fn passive(control: &mut Control, host: &[u8]) -> Option<(Vec<u8>, u16)> {
    let number = |text: &[u8]| {
        let digits = text.iter().take_while(|b| b.is_ascii_digit());
        digits.fold(0u64, |n, &d| n.saturating_mul(10).saturating_add(u64::from(d - b'0'))) as u16
    };
    // EPSV first, which IPv6 needs: "(|||6446|)".
    if control.command(&[b"EPSV"]) == 229 {
        let port = number(control.line.get(4..)?.split(|&b| b == b'|').nth(3)?);
        return (port != 0).then(|| (host.to_vec(), port));
    }
    // "(129,80,95,25,13,221)": the address and the port.
    if control.command(&[b"PASV"]) != 227 {
        return None;
    }
    let text = control.line.get(4..)?;
    let start = text.iter().position(u8::is_ascii_digit)?;
    let mut parts = text[start..].split(|&b| b == b',');
    let mut address = Vec::new();
    for _ in 0..4 {
        let part = parts.next()?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        address.push(part);
    }
    let high = parts.next()?;
    let low = parts.next()?;
    let port = number(high).wrapping_mul(256).wrapping_add(number(low));
    let address = address.join(&b'.');
    (port != 0 && address.len() < 16).then_some((address, port))
}

/// Opens one file for reading, writing or appending.
pub fn open(interp: &Interp, function: &str, path: &[u8], mode: &str, context: &Value) -> Attempt<Stream> {
    let reads = mode.contains(['r', '+']);
    let writes = mode.contains(['w', 'a', '+']);
    if reads && writes {
        return Ok(Err("FTP does not support simultaneous read/write connections".to_string()));
    }
    if !reads && !writes {
        return Ok(Err("Unknown file open mode".to_string()));
    }
    if context::option(context, "ftp", "proxy").is_some() {
        // A proxy is spoken to over HTTP, and only reads.
        return match reads {
            true => super::http::open(interp, function, path, context, false),
            false => Ok(Err("FTP proxy may only be used in read mode".to_string())),
        };
    }
    let mut session = match login(interp, function, path, context)? {
        Ok(session) => session,
        Err(why) => return Ok(Err(why)),
    };
    let control = &mut session.control;
    if !ok(control.command(&[b"TYPE I"])) {
        return Ok(Err(control.reports()));
    }
    let size = control.command(&[b"SIZE", &session.path]);
    if reads {
        if !ok(size) {
            return Ok(Err(control.reports()));
        }
    } else if !mode.contains('a') && ok(size) {
        if !context::option(context, "ftp", "overwrite").is_some_and(|v| to_bool(&v)) {
            return Ok(Err("Remote file already exists and overwrite context option not specified".to_string()));
        }
        if !ok(control.command(&[b"DELE", &session.path])) {
            return Ok(Err(control.reports()));
        }
    }
    let Some((address, port)) = passive(control, &session.host) else {
        return Ok(Err(control.reports()));
    };
    let verb: &[u8] = if reads {
        if let Some(Value::Int(from)) = context::option(context, "ftp", "resume_pos")
            && from > 0
        {
            let code = control.command(&[b"REST", from.to_string().as_bytes()]);
            if !(300..=399).contains(&code) {
                return Ok(Err(format!("Unable to resume from offset {from}")));
            }
        }
        b"RETR"
    } else if mode.contains('a') {
        b"APPE"
    } else {
        b"STOR"
    };
    // The answer comes once the data connection is there.
    let _ = control.socket.write(&[verb, b" ", &session.path, b"\r\n"].concat());
    let mut data = match connect_to(interp, function, &address, port, context)? {
        Ok(data) => data,
        Err(why) => return Ok(Err(format!("Failed to set up data channel: {why}"))),
    };
    let code = control.reply();
    if code != 150 && code != 125 {
        return Ok(Err(control.reports()));
    }
    if session.encrypt_data && !transport::encrypt(interp, function, &mut data, &session.host)? {
        return Ok(Err("Unable to activate SSL mode".to_string()));
    }
    let mut stream = Stream::new(Backend::Socket(Box::new(data)), mode, path);
    stream.ftp = Some(Box::new(session.control.socket));
    Ok(Ok(stream))
}

/// The end of a file that was opened: the server says whether it has all
/// that was written, which it knows once the data connection is closed.
pub fn finish(interp: &Interp, stream: &mut Stream, control: Socket) -> bool {
    let mut control = Control { socket: control, line: Vec::new() };
    let mut done = true;
    if stream.writable {
        stream.backend = Backend::Memory(Vec::new());
        let code = control.reply();
        if code != 226 && code != 250 {
            let message = format!("fclose(): FTP server error {code}:{}", control.text());
            if let Err(unwind) = interp.warning(message) {
                super::userstream::keep(interp, unwind);
            }
            done = false;
        }
    }
    let _ = control.socket.write(b"QUIT\r\n");
    done
}

/// The names in a directory.
pub fn list(interp: &Interp, function: &str, path: &[u8], context: &Value) -> Attempt<Vec<Vec<u8>>> {
    let mut session = match login(interp, function, path, context)? {
        Ok(session) => session,
        Err(why) => return Ok(Err(why)),
    };
    let control = &mut session.control;
    if !ok(control.command(&[b"TYPE A"])) {
        return Ok(Err(control.reports()));
    }
    let Some((address, port)) = passive(control, &session.host) else {
        return Ok(Err(control.reports()));
    };
    let mut data = match connect_to(interp, function, &address, port, context)? {
        Ok(data) => data,
        Err(_) => return Ok(Err(String::new())),
    };
    let code = control.command(&[b"NLST", &session.path]);
    if code != 150 && code != 125 {
        return Ok(Err(control.reports()));
    }
    if session.encrypt_data && !transport::encrypt(interp, function, &mut data, &session.host)? {
        return Ok(Err("Unable to activate SSL mode".to_string()));
    }
    let mut names = Vec::new();
    let mut eof = false;
    while let Some(line) = data.read_line(4096, 8192, &mut eof) {
        let end = line.iter().rposition(|b| !matches!(b, b'\n' | b'\r' | b'\t' | b' ')).map_or(0, |i| i + 1);
        let name = line[..end].rsplit(|&b| b == b'/').find(|part| !part.is_empty()).unwrap_or_default();
        names.push(name.to_vec());
    }
    Ok(Ok(names))
}

/// Seconds since 1970 of a `YYYYMMDDHHMMSS` time in UTC.
fn time_of(text: &[u8]) -> Option<i64> {
    let start = text.iter().position(u8::is_ascii_digit)?;
    let digits = text.get(start..start + 14)?;
    if !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let number = |from: usize, to: usize| digits[from..to].iter().fold(0, |n, &d| n * 10 + i64::from(d - b'0'));
    let (year, month, day) = (number(0, 4), number(4, 6), number(6, 8));
    // Days from the civil date, with years that begin in March.
    let year = if month <= 2 { year - 1 } else { year };
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + day_of_year - 719_468;
    Some(days * 86_400 + number(8, 10) * 3600 + number(10, 12) * 60 + number(12, 14))
}

/// The fields of `stat()`, of which FTP tells few.
pub fn status(interp: &Interp, function: &str, path: &[u8]) -> Result<Option<[i64; 13]>> {
    let context = context::or_default(interp, &Value::Null);
    let Ok(mut session) = login(interp, function, path, &context)? else {
        return Ok(None);
    };
    let control = &mut session.control;
    // What one can change into is a directory.
    let directory = ok(control.command(&[b"CWD", &session.path]));
    let mode = if directory { 0o040_755 } else { 0o100_644 };
    // Some servers give no SIZE in ASCII mode.
    if !ok(control.command(&[b"TYPE I"])) {
        return Ok(None);
    }
    let size = match ok(control.command(&[b"SIZE", &session.path])) {
        true => to_int(&Value::str(control.line.get(4..).unwrap_or_default().trim_ascii().to_vec())),
        false if directory => 0,
        false => return Ok(None),
    };
    let modified = match control.command(&[b"MDTM", &session.path]) {
        213 => control.line.get(4..).and_then(time_of).unwrap_or(-1),
        _ => -1,
    };
    let blocks = (4095 + size) / 4096;
    Ok(Some([0, 0, mode, 1, 0, 0, -1, size, -1, modified, -1, 4096, blocks]))
}

/// `unlink`, `rmdir`: one command on the path of the URL.
pub fn remove(interp: &Interp, function: &str, path: &[u8], context: &Value) -> Result<bool> {
    let context = context::or_default(interp, context);
    let Ok(mut session) = login(interp, function, path, &context)? else {
        let at = String::from_utf8_lossy(path);
        interp.warning(format!("{function}(): Unable to connect to {at}"))?;
        return Ok(false);
    };
    let (verb, what): (&[u8], &str) = match function {
        "rmdir" => (b"RMD", ""),
        _ => (b"DELE", "Error Deleting file: "),
    };
    let done = ok(session.control.command(&[verb, &session.path]));
    if !done {
        interp.warning(format!("{function}(): {what}{}", session.control.text()))?;
    }
    Ok(done)
}

pub fn rename(interp: &Interp, from: &[u8], to: &[u8], context: &Value) -> Result<bool> {
    let context = context::or_default(interp, context);
    let (Some(source), Some(target)) =
        (parse(interp, "rename", from, &context)?, parse(interp, "rename", to, &context)?)
    else {
        return Ok(false);
    };
    // The same server: ports are equal, or one of them is the usual one left out.
    let (a, b) = (source.port.unwrap_or(0), target.port.unwrap_or(0));
    let same_port = a == b || (a == 0 || b == 0) && u32::from(a) + u32::from(b) == 21;
    let (Some(target_path), true) = (target.path, source.scheme == target.scheme && source.host == target.host && same_port)
    else {
        return Ok(false);
    };
    if target_path.iter().any(u8::is_ascii_control) {
        return Ok(false);
    }
    let Ok(mut session) = login(interp, "rename", from, &context)? else {
        let at = String::from_utf8_lossy(source.host.as_deref().unwrap_or_default());
        interp.warning(format!("rename(): Unable to connect to {at}"))?;
        return Ok(false);
    };
    let control = &mut session.control;
    let started = (300..=399).contains(&control.command(&[b"RNFR", &session.path]));
    let done = started && ok(control.command(&[b"RNTO", &target_path]));
    if !done {
        interp.warning(format!("rename(): Error Renaming file: {}", control.text()))?;
    }
    Ok(done)
}

pub fn make_directory(interp: &Interp, path: &[u8], recursive: bool, context: &Value) -> Result<bool> {
    let context = context::or_default(interp, context);
    let Ok(mut session) = login(interp, "mkdir", path, &context)? else {
        let at = String::from_utf8_lossy(path);
        interp.warning(format!("mkdir(): Unable to connect to {at}"))?;
        return Ok(false);
    };
    let control = &mut session.control;
    if !recursive {
        return Ok(ok(control.command(&[b"MKD", &session.path])));
    }
    let full = &session.path;
    let slashes: Vec<usize> = (0..full.len()).filter(|&i| full[i] == b'/').collect();
    let or_root = |part: &[u8]| if part.is_empty() { b"/".to_vec() } else { part.to_vec() };
    // The deepest directory that is there; what is below it is created.
    let found = slashes.iter().rposition(|&at| ok(control.command(&[b"CWD", &or_root(&full[..at])])));
    let first = found.map_or(0, |i| i + 1);
    let ends = slashes.iter().skip(first).copied().chain([full.len()]);
    let mut done = false;
    for end in ends {
        // The root only when nothing was there; not after a trailing slash.
        if (end == 0 && found.is_some()) || full[..end].ends_with(b"/") {
            continue;
        }
        let first_one = !done;
        done = ok(control.command(&[b"MKD", &or_root(&full[..end])]));
        if !done {
            if !first_one {
                interp.warning(format!("mkdir(): {}", control.text()))?;
            }
            break;
        }
    }
    Ok(done)
}
