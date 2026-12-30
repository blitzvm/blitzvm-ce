//! The FTP protocol on the client's side. Follows php-src ext/ftp/ftp.c
//! (BSD-3-Clause, The PHP Group and Contributors; see THIRD_PARTY_NOTICES.md).

use super::channel::{self, Channel};
use blitz_openssl::openssl::ssl::SslContext;
use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

/// The most that is read or written at once, and the longest reply line.
pub const BUFFER: usize = 4096;

/// A data connection: waited for in active mode, or made already.
enum Data {
    Listening(TcpListener),
    Open(Channel),
}

pub struct Client {
    control: Channel,
    /// The text of the last reply, without its number.
    pub reply: Vec<u8>,
    pub code: u32,
    /// What has been received beyond the last line.
    unread: Vec<u8>,
    tls: Option<SslContext>,
    /// `ftp_ssl_connect`: TLS is asked for when logging in.
    pub wants_tls: bool,
    data_is_secure: bool,
    /// The type last asked for, so that it is not asked for again.
    ascii: Option<bool>,
    pub passive: bool,
    pub timeout: Duration,
    pub autoseek: bool,
    pub use_passive_address: bool,
    data: Option<Data>,
    /// Warnings to give once the operation is over.
    pub warnings: Vec<&'static str>,
}

/// Why no connection was made.
pub enum Refusal {
    Resolve(io::Error),
    Silent,
}

impl Client {
    pub fn connect(host: &str, port: u16, timeout: Duration) -> Result<Client, Refusal> {
        let addresses = (host, port).to_socket_addrs().map_err(Refusal::Resolve)?;
        let control = addresses.into_iter().find_map(|address| Channel::connect(&address, timeout).ok());
        let mut client = Client {
            control: control.ok_or(Refusal::Silent)?,
            reply: Vec::new(),
            code: 0,
            unread: Vec::new(),
            tls: None,
            wants_tls: false,
            data_is_secure: false,
            ascii: None,
            passive: false,
            timeout,
            autoseek: true,
            use_passive_address: true,
            data: None,
            warnings: Vec::new(),
        };
        match client.answered(&[220]) {
            true => Ok(client),
            false => Err(Refusal::Silent),
        }
    }

    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
        self.control.set_timeout(timeout);
    }

    /// Sends a command. One with a line break in it is not sent.
    fn send(&mut self, command: &[u8], argument: &[u8]) -> bool {
        let breaks = |text: &[u8]| text.iter().any(|&b| b == b'\r' || b == b'\n');
        if breaks(command) || breaks(argument) {
            return false;
        }
        // PHP's argument ends at its first NUL.
        let argument = argument.split(|&b| b == 0).next().unwrap_or_default();
        let mut line = command.to_vec();
        if !argument.is_empty() {
            line.push(b' ');
            line.extend_from_slice(argument);
        }
        if line.len() + 3 > BUFFER {
            return false;
        }
        line.extend_from_slice(b"\r\n");
        self.reply.clear();
        self.unread.clear();
        self.control.write_all(&line).is_ok()
    }

    /// The next line, which ends with CR, LF or both.
    fn line(&mut self) -> Option<Vec<u8>> {
        loop {
            if let Some(end) = self.unread.iter().position(|&b| b == b'\r' || b == b'\n') {
                let mut line: Vec<u8> = self.unread.drain(..=end).collect();
                if line.pop() == Some(b'\r') && self.unread.first() == Some(&b'\n') {
                    self.unread.remove(0);
                }
                return Some(line);
            }
            let mut buffer = [0; BUFFER];
            let room = BUFFER.saturating_sub(self.unread.len() + 1);
            if room == 0 {
                return None;
            }
            match self.control.read(&mut buffer[..room]) {
                Ok(0) => return None,
                Ok(received) => self.unread.extend_from_slice(&buffer[..received]),
                Err(error) => {
                    if channel::timed_out(&error) {
                        self.warnings.push(channel::TIMED_OUT);
                    }
                    return None;
                }
            }
        }
    }

    /// Reads a reply, which may go over several lines, up to the one that
    /// starts with its number and a space.
    fn response(&mut self) -> bool {
        self.code = 0;
        loop {
            let Some(line) = self.line() else {
                // What there is of the line is what the server said.
                self.reply = std::mem::take(&mut self.unread);
                return false;
            };
            self.reply = line;
            if let [a, b, c, b' ', ..] = self.reply[..]
                && [a, b, c].iter().all(u8::is_ascii_digit)
            {
                self.code = [a, b, c].iter().fold(0, |code, &digit| code * 10 + u32::from(digit - b'0'));
                self.reply.drain(..4);
                return true;
            }
        }
    }

    fn answered(&mut self, codes: &[u32]) -> bool {
        self.response() && codes.contains(&self.code)
    }

    /// A command and whether the reply to it is one of `codes`.
    pub fn command(&mut self, command: &str, argument: &[u8], codes: &[u32]) -> bool {
        self.send(command.as_bytes(), argument) && self.answered(codes)
    }

    pub fn login(&mut self, user: &[u8], password: &[u8]) -> Result<bool, &'static str> {
        if self.wants_tls && !matches!(self.control, Channel::Secure(_)) && !self.start_tls()? {
            return Ok(false);
        }
        if !(self.send(b"USER", user) && self.response()) {
            return Ok(false);
        }
        match self.code {
            230 => Ok(true),
            331 => Ok(self.command("PASS", password, &[230])),
            _ => Ok(false),
        }
    }

    /// `AUTH TLS`, or the older `AUTH SSL`, which protects the data as well.
    fn start_tls(&mut self) -> Result<bool, &'static str> {
        let mut old = false;
        if !(self.send(b"AUTH", b"TLS") && self.response()) {
            return Ok(false);
        }
        if self.code != 234 {
            if !self.command("AUTH", b"SSL", &[334]) {
                return Ok(false);
            }
            old = true;
        }
        let context = channel::tls_context().ok_or("Failed to create the SSL context")?;
        let socket = self.control.socket().try_clone().map_err(|_| "Failed to create the SSL handle")?;
        let Some(secured) = Channel::plain(socket, self.timeout).secure(&context, None) else {
            return Err("SSL/TLS handshake failed");
        };
        self.control = secured;
        self.tls = Some(context);
        self.data_is_secure = old;
        if !old {
            if !(self.send(b"PBSZ", b"0") && self.response() && self.send(b"PROT", b"P") && self.response()) {
                return Ok(false);
            }
            self.data_is_secure = (200..300).contains(&self.code);
        }
        Ok(true)
    }

    /// `TYPE A` or `TYPE I`, unless that is the type already.
    fn set_type(&mut self, ascii: bool) -> bool {
        if self.ascii == Some(ascii) {
            return true;
        }
        if !self.command("TYPE", if ascii { b"A" } else { b"I" }, &[200]) {
            return false;
        }
        self.ascii = Some(ascii);
        true
    }

    /// The lines of the reply to a command of the script's own.
    pub fn raw(&mut self, command: &[u8]) -> Option<Vec<Vec<u8>>> {
        if !self.send(command, b"") {
            return None;
        }
        let mut lines = Vec::new();
        while let Some(line) = self.line() {
            let last = matches!(line[..], [a, b, c, b' ', ..] if [a, b, c].iter().all(u8::is_ascii_digit));
            lines.push(line);
            if last {
                break;
            }
        }
        Some(lines)
    }

    /// Asks the server where to connect to, in passive mode.
    fn passive_address(&mut self) -> Option<SocketAddr> {
        let mut address = self.control.socket().peer_addr().ok()?;
        if address.is_ipv6() && self.send(b"EPSV", b"") && self.response() && self.code == 229 {
            // "(|||port|)", with any delimiter.
            let open = self.reply.iter().position(|&b| b == b'(')?;
            let delimiter = *self.reply.get(open + 1)?;
            let port = self.reply[open + 1..].split(|&b| b == delimiter).nth(3)?;
            address.set_port(std::str::from_utf8(port).ok()?.parse().ok()?);
            return Some(address);
        }
        if !self.command("PASV", b"", &[227]) {
            return None;
        }
        let start = self.reply.iter().position(u8::is_ascii_digit)?;
        let mut numbers = self.reply[start..].split(|b| !b.is_ascii_digit());
        let mut six = [0u8; 6];
        for number in &mut six {
            let text = std::str::from_utf8(numbers.next()?).ok()?;
            *number = text.parse::<u64>().ok()? as u8;
        }
        if self.use_passive_address {
            address.set_ip(IpAddr::from([six[0], six[1], six[2], six[3]]));
        }
        address.set_port(u16::from_be_bytes([six[4], six[5]]));
        Some(address)
    }

    pub fn set_passive(&mut self, passive: bool) -> bool {
        self.passive = false;
        if !passive {
            return true;
        }
        self.passive = self.passive_address().is_some();
        self.passive
    }

    /// Makes ready for a data connection, before the command that uses it.
    /// The `Err` is a warning to give.
    fn prepare_data(&mut self) -> Result<bool, String> {
        self.data = None;
        if self.passive {
            let Some(address) = self.passive_address() else {
                return Ok(false);
            };
            let channel = Channel::connect(&address, self.timeout)
                .map_err(|error| format!("php_connect_nonb() failed: {}", words(&error)))?;
            self.data = Some(Data::Open(channel));
            return Ok(true);
        }
        let Ok(local) = self.control.socket().local_addr() else {
            return Ok(false);
        };
        let listener = TcpListener::bind((local.ip(), 0)).map_err(|error| format!("bind() failed: {}", words(&error)))?;
        let Ok(port) = listener.local_addr().map(|address| address.port()) else {
            return Ok(false);
        };
        let told = match local.ip() {
            IpAddr::V4(ip) => {
                let [a, b, c, d] = ip.octets();
                let [high, low] = port.to_be_bytes();
                self.command("PORT", format!("{a},{b},{c},{d},{high},{low}").as_bytes(), &[200])
            }
            IpAddr::V6(ip) => self.command("EPRT", format!("|2|{ip}|{port}|").as_bytes(), &[200]),
        };
        if told {
            self.data = Some(Data::Listening(listener));
        }
        Ok(told)
    }

    /// The connection that was prepared, now that the server is using it.
    fn accept_data(&mut self) -> Result<Channel, Option<String>> {
        let channel = match self.data.take() {
            Some(Data::Open(channel)) => channel,
            Some(Data::Listening(listener)) => {
                let Some(socket) = accept(&listener, self.timeout) else {
                    self.warnings.push(channel::TIMED_OUT);
                    return Err(None);
                };
                Channel::plain(socket, self.timeout)
            }
            None => return Err(None),
        };
        match &self.tls {
            Some(context) if self.data_is_secure => channel
                .secure(context, Some(&self.control))
                .ok_or_else(|| Some("data_accept: SSL/TLS handshake failed".to_string())),
            _ => Ok(channel),
        }
    }

    /// Starts a command that transfers data, from `offset` on. `Ok(None)` is a
    /// refusal, whose words are in `reply`.
    pub fn transfer(
        &mut self,
        ascii: bool,
        command: &str,
        argument: &[u8],
        offset: i64,
        codes: &[u32],
    ) -> Result<Option<Channel>, String> {
        if !self.set_type(ascii) || !self.prepare_data()? {
            return Ok(None);
        }
        if offset > 0 && !self.command("REST", offset.to_string().as_bytes(), &[350]) {
            return Ok(None);
        }
        if !self.command(command, argument, codes) {
            return Ok(None);
        }
        // "226": there is nothing to transfer, and no connection is made.
        if self.code == 226 {
            return Ok(None);
        }
        match self.accept_data() {
            Ok(channel) => Ok(Some(channel)),
            Err(None) => Ok(None),
            Err(Some(warning)) => Err(warning),
        }
    }

    /// Gives up the data connection of a transfer that failed.
    pub fn drop_data(&mut self) {
        self.data = None;
    }

    /// Whether the server says the transfer is complete.
    pub fn completed(&mut self) -> bool {
        self.answered(&[226, 250])
    }

    pub fn stored(&mut self) -> bool {
        self.answered(&[226, 250, 200])
    }

    /// The lines of `NLST`, `LIST` or `MLSD`.
    pub fn list(&mut self, command: &str, path: &[u8]) -> Result<Option<Vec<Vec<u8>>>, String> {
        let Some(mut data) = self.transfer(true, command, path, 0, &[150, 125, 226])? else {
            return Ok((self.code == 226).then(Vec::new));
        };
        let mut text = Vec::new();
        if data.read_to_end(&mut text).is_err() {
            return Ok(None);
        }
        data.close();
        let mut lines = Vec::new();
        let mut start = 0;
        for at in 1..text.len() {
            if text[at] == b'\n' && text[at - 1] == b'\r' {
                lines.push(text[start..at - 1].to_vec());
                start = at + 1;
            }
        }
        Ok(self.completed().then_some(lines))
    }
}

/// The connection of the server, waiting no longer than `timeout`.
fn accept(listener: &TcpListener, timeout: Duration) -> Option<TcpStream> {
    listener.set_nonblocking(true).ok()?;
    let started = Instant::now();
    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                socket.set_nonblocking(false).ok()?;
                return Some(socket);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock && started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(_) => return None,
        }
    }
}

/// An error as C words it.
fn words(error: &io::Error) -> String {
    let text = error.to_string();
    match (error.raw_os_error(), text.split_once(" (os error")) {
        (Some(number), Some((words, _))) => format!("{words} ({number})"),
        _ => text,
    }
}
