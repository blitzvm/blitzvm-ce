//! A client for the MySQL protocol, behaving as mysqlnd does. It waits for the
//! server on every operation and reads whole results.
//!
//! Not spoken: compression and the public-key exchange of
//! `caching_sha2_password` over an unprotected connection.
//!
//! Follows `ext/mysqlnd` of php-src 8.6, The PHP Group and
//! Contributors (Andrey Hristov); BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

mod auth;
mod infile;
pub mod charset;
pub mod codec;
mod packet;
pub mod tls;

use blitz_runtime::Value;
pub use infile::Infile;
use packet::{Channel, Reader, Socket};
use std::io;
use blitz_openssl::openssl::ssl::SslStream;
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// Column types (`enum_field_types`).
pub mod types {
    pub const DECIMAL: u8 = 0;
    pub const TINY: u8 = 1;
    pub const SHORT: u8 = 2;
    pub const LONG: u8 = 3;
    pub const FLOAT: u8 = 4;
    pub const DOUBLE: u8 = 5;
    pub const NULL: u8 = 6;
    pub const TIMESTAMP: u8 = 7;
    pub const LONGLONG: u8 = 8;
    pub const INT24: u8 = 9;
    pub const DATE: u8 = 10;
    pub const TIME: u8 = 11;
    pub const DATETIME: u8 = 12;
    pub const YEAR: u8 = 13;
    pub const NEWDATE: u8 = 14;
    pub const BIT: u8 = 16;
    pub const VECTOR: u8 = 242;
    pub const JSON: u8 = 245;
    pub const NEWDECIMAL: u8 = 246;
    pub const ENUM: u8 = 247;
    pub const SET: u8 = 248;
    pub const TINY_BLOB: u8 = 249;
    pub const MEDIUM_BLOB: u8 = 250;
    pub const LONG_BLOB: u8 = 251;
    pub const BLOB: u8 = 252;
    pub const VAR_STRING: u8 = 253;
    pub const STRING: u8 = 254;
    pub const GEOMETRY: u8 = 255;
}

/// The client flags of TLS; only the first is a capability the server is told.
pub const SSL: u32 = 2048;
pub const SSL_VERIFY: u32 = 1 << 30;
pub const SSL_DONT_VERIFY: u32 = 64;

/// Capabilities a caller may ask for at the start.
pub const FOUND_ROWS: u32 = 2;
pub const IGNORE_SPACE: u32 = 256;
pub const MULTI_STATEMENTS: u32 = 1 << 16;

const LONG_PASSWORD: u32 = 1;
const LONG_FLAG: u32 = 4;
/// The server may ask for a local file, which is refused.
const LOCAL_FILES: u32 = 128;
const CONNECT_WITH_DB: u32 = 8;
const PROTOCOL_41: u32 = 512;
const TRANSACTIONS: u32 = 1 << 13;
const SECURE_CONNECTION: u32 = 1 << 15;
const MULTI_RESULTS: u32 = 1 << 17;
const PLUGIN_AUTH: u32 = 1 << 19;
const CONNECT_ATTRS: u32 = 1 << 20;

/// A length-encoded integer that is NULL, and one that cannot be read, as
/// mysqlnd_wireprotocol.h numbers them.
const NULL_LENGTH: u64 = u64::MAX;
const NO_LENGTH: u64 = u64::MAX - 1;

/// Starts a notice that is raised without the name of the function.
pub const BARE: char = '\0';

/// Server status flags.
const IN_TRANSACTION: u16 = 1;
const MORE_RESULTS: u16 = 8;
const NO_BACKSLASH_ESCAPES: u16 = 512;

const QUIT: u8 = 1;
const INIT_DB: u8 = 2;
const QUERY: u8 = 3;
const REFRESH: u8 = 7;
const DEBUG: u8 = 13;
const CHANGE_USER: u8 = 17;
const SET_OPTION: u8 = 27;
const STATISTICS: u8 = 9;
const PING: u8 = 14;
const PREPARE: u8 = 22;
const EXECUTE: u8 = 23;
const CLOSE: u8 = 25;
const RESET: u8 = 26;

#[derive(Debug, Clone)]
pub struct Error {
    pub code: u32,
    pub state: String,
    pub message: Vec<u8>,
    /// The warnings mysqlnd raises on the way to this error, without the
    /// name of the function.
    pub notices: Vec<String>,
    /// The connection keeps this error for all that its warnings tell it.
    kept: bool,
}

impl Error {
    /// An error the client finds itself.
    pub fn client(code: u32, message: impl Into<Vec<u8>>) -> Error {
        Error { code, state: "HY000".into(), message: message.into(), notices: Vec::new(), kept: false }
    }

    /// A packet that ends early, as the check at `line` of
    /// mysqlnd_wireprotocol.c reports it.
    fn short(line: u32, packet: &str) -> Error {
        Error::malformed()
            .with(format!("Premature end of data (mysqlnd_wireprotocol.c:{line})"))
            .with(format!("{packet} packet shorter than expected"))
    }

    fn with(mut self, notice: impl Into<String>) -> Error {
        self.notices.push(notice.into());
        self
    }

    /// The closing warning of a command answered by a lone OK or end packet.
    fn answering(mut self, command: &str) -> Error {
        self.kept = true;
        let id = std::process::id();
        self.with(format!("Error while reading {command}'s response packet. PID={id}"))
    }

    fn gone() -> Error {
        Error::client(2006, "MySQL server has gone away")
    }

    /// A packet that cannot be read is told about in warnings only: mysqlnd
    /// leaves the connection's error empty, so nothing else reports it. A
    /// lone OK or end packet is the exception (send_command_handle_OK).
    pub fn only_warned(&self) -> bool {
        !self.kept && self.code == Error::malformed().code && !self.notices.is_empty()
    }

    fn malformed() -> Error {
        Error::client(2027, "Malformed packet")
    }

    pub fn out_of_sync() -> Error {
        Error::client(2014, "Commands out of sync; you can't run this command now")
    }
}

pub struct Options<'a> {
    pub host: &'a [u8],
    pub port: u16,
    /// Connect to this Unix socket instead of the host.
    pub socket: Option<&'a [u8]>,
    pub user: &'a [u8],
    pub password: &'a [u8],
    pub database: &'a [u8],
    /// `FOUND_ROWS`, `IGNORE_SPACE`, `MULTI_STATEMENTS`.
    pub flags: u32,
    pub timeout: Option<Duration>,
    /// How long an answer may take (`mysqlnd.net_read_timeout`).
    pub read_timeout: Option<Duration>,
    /// Raises the warnings met so far, before the handshake goes on.
    pub warn: &'a dyn Fn(Vec<String>),
    /// Encrypts the connection, when the script asked for that; `None` from
    /// it ends the connection, its warnings given.
    pub tls: Option<&'a Secure<'a>>,
}

/// What turns a TCP connection into a TLS one.
pub type Secure<'a> = dyn Fn(TcpStream) -> Option<SslStream<TcpStream>> + 'a;

#[derive(Clone)]
pub struct Column {
    pub database: Vec<u8>,
    pub table: Vec<u8>,
    /// The names the table and the column have themselves, past aliases.
    pub org_table: Vec<u8>,
    pub org_name: Vec<u8>,
    pub charset: u16,
    pub name: Vec<u8>,
    pub length: u32,
    pub kind: u8,
    pub flags: u16,
    pub decimals: u8,
}

/// The answer to a statement.
pub enum Reply {
    Ok { affected: u64 },
    /// Text-protocol values are strings or null; binary ones have their types.
    Rows { columns: Vec<Column>, rows: Vec<Vec<Value>> },
}

pub struct Statement {
    pub id: u32,
    pub parameters: usize,
    /// What the result will have, as far as the server can tell ahead.
    pub columns: Vec<Column>,
}

/// How a result starts.
pub enum Head {
    Ok { affected: u64 },
    Rows { columns: Vec<Column> },
}

/// A parameter of a prepared statement.
pub enum Parameter {
    Null,
    Int(i64),
    Double(f64),
    Bytes(Vec<u8>),
}

pub struct Client {
    channel: Channel,
    pub server_version: Vec<u8>,
    status: u16,
    pub insert_id: u64,
    pub warnings: u16,
    /// The number of the connection on the server.
    pub thread_id: u32,
    /// What the last statement had to say about the rows it touched.
    pub info: Option<Vec<u8>>,
    /// Character set of the connection, for escaping.
    pub charset: charset::Cset,
    /// The connection's character set, by name, as the server greeted.
    pub charset_name: &'static str,
    pub over_unix: bool,
    /// The connection is under TLS.
    secure: bool,
    /// The connection broke; nothing more can be sent.
    broken: bool,
    /// Rows of a result are still to be read.
    unread: bool,
    /// A row that cannot be read ends a result instead of failing it: mysqli
    /// says so only when the row is fetched.
    pub lazy_rows: bool,
    bad_rows: Vec<String>,
    /// Set for a statement whose rows are asked for later: an error the server
    /// sends among them waits for that instead of failing the execution.
    pub defer_row_errors: bool,
    row_error: Option<Error>,
    /// The warnings of an authentication that went on in spite of them.
    pub notices: Vec<String>,
    /// The rows of an executed statement have not been taken.
    held: bool,
    /// Which files the server may ask for.
    pub infile: Infile,
    /// The greeting's challenge and method, for another user later.
    nonce: Vec<u8>,
    plugin: Vec<u8>,
    /// The collation the server greeted with, and the client's attributes.
    collation: u8,
    attributes: Vec<u8>,
}

pub fn read_timeout(interp: &crate::interp::Interp) -> Option<Duration> {
    let seconds = interp.ini.get_int("mysqlnd.net_read_timeout");
    u64::try_from(seconds).ok().filter(|&s| s > 0).map(Duration::from_secs)
}

fn open_socket(options: &Options) -> Result<Socket, Error> {
    let failed = |error: io::Error| {
        let text = error.to_string();
        let text = text.split(" (os error").next().unwrap_or_default();
        Error::client(2002, text)
    };
    if let Some(path) = options.socket {
        use std::os::unix::ffi::OsStrExt;
        let socket = UnixStream::connect(std::ffi::OsStr::from_bytes(path)).map_err(failed)?;
        return Ok(Socket::Unix(socket));
    }
    let host = String::from_utf8_lossy(options.host);
    let addresses = (&*host, options.port).to_socket_addrs().map_err(|_| {
        Error::client(
            2002,
            format!("php_network_getaddresses: getaddrinfo for {host} failed: Name or service not known"),
        )
    })?;
    let mut last = Error::client(2002, "Connection refused");
    for address in addresses {
        let connected = match options.timeout {
            Some(timeout) => TcpStream::connect_timeout(&address, timeout),
            None => TcpStream::connect(address),
        };
        match connected {
            Ok(socket) => {
                let _ = socket.set_nodelay(true);
                return Ok(Socket::Tcp(socket));
            }
            Err(error) => last = failed(error),
        }
    }
    Err(last)
}

/// What an OK packet says, with its message as far as the packet holds it.
struct Answer<'a> {
    affected: u64,
    insert_id: u64,
    status: u16,
    warnings: u16,
    /// The length the message is said to have; 0 for none.
    length: u64,
    rest: &'a [u8],
}

impl<'a> Answer<'a> {
    /// `None` if the packet ends before the message.
    fn read(packet: &'a [u8]) -> Option<Answer<'a>> {
        let mut reader = Reader::new(packet.get(1..)?);
        let affected = reader.length()?.unwrap_or(NULL_LENGTH);
        let insert_id = reader.length()?.unwrap_or(NULL_LENGTH);
        let status = reader.integer(2)? as u16;
        let warnings = reader.integer(2)? as u16;
        let length = match reader.left() {
            0 => 0,
            _ => reader.length().map_or(NO_LENGTH, |length| length.unwrap_or(NULL_LENGTH)),
        };
        Some(Answer { affected, insert_id, status, warnings, length, rest: reader.rest() })
    }

    /// Whether the message would reach past the packet.
    fn overruns(&self) -> bool {
        self.length > self.rest.len() as u64
    }

    fn message(&self) -> Option<Vec<u8>> {
        let length = usize::try_from(self.length).unwrap_or(usize::MAX).min(self.rest.len());
        Some(self.rest[..length].to_vec()).filter(|text| !text.is_empty())
    }
}

fn server_error(packet: &[u8]) -> Error {
    let mut reader = Reader::new(packet.get(1..).unwrap_or_default());
    let code = reader.integer(2).unwrap_or(2000) as u32;
    let mut state = "HY000".to_string();
    let mut message = reader.rest();
    if message.first() == Some(&b'#') && message.len() >= 6 {
        state = String::from_utf8_lossy(&message[1..6]).into_owned();
        message = &message[6..];
    }
    Error { code, state, message: message.to_vec(), notices: Vec::new(), kept: false }
}

/// What is wrong with a column definition that cannot be read.
fn bad_column(packet: &[u8]) -> Error {
    if packet.first() == Some(&0xFE) && packet.len() < 8 {
        return Error::malformed().with("Premature EOF in result field metadata");
    }
    if has_default(packet) {
        return Error::malformed()
            .with("Protocol error. Server sent default for unsupported field list (mysqlnd_wireprotocol.c:1373)");
    }
    let mut reader = Reader::new(packet);
    for _ in 0..6 {
        // A length past the end of the packet, NULL's among them.
        if reader.counted().flatten().is_none() {
            return Error::malformed().with("Protocol error. Server sent NULL_LENGTH. The server is faulty");
        }
    }
    let error = Error::short(1435, "Result set field");
    if reader.integer(1).is_some_and(|length| length != 12) {
        let mut wrong = Error::malformed().with("Protocol error. Server sent false length. Expected 12");
        wrong.notices.extend(error.notices);
        return wrong;
    }
    error
}

/// What a column definition has after its fixed block: a default value, which
/// only the answer to `COM_FIELD_LIST` had.
fn has_default(packet: &[u8]) -> bool {
    let mut reader = Reader::new(packet);
    let fixed = (|| {
        for _ in 0..6 {
            reader.counted()?;
        }
        reader.bytes(13)
    })();
    fixed.is_some() && reader.length().flatten().is_some()
}

fn parse_column(packet: &[u8]) -> Option<Column> {
    let mut reader = Reader::new(packet);
    reader.counted()?; // catalog
    let database = reader.counted()??.to_vec();
    let table = reader.counted()??.to_vec();
    let org_table = reader.counted()??.to_vec();
    let name = reader.counted()??.to_vec();
    let org_name = reader.counted()??.to_vec();
    // Twelve bytes of fields of a fixed length, all of which have to be there,
    // whatever the byte before them says.
    reader.integer(1)?;
    let mut reader = Reader::new(reader.bytes(12)?);
    let charset = reader.integer(2)? as u16;
    let length = reader.integer(4)? as u32;
    let kind = reader.integer(1)? as u8;
    let flags = reader.integer(2)? as u16;
    let decimals = reader.integer(1)? as u8;
    if has_default(packet) {
        return None;
    }
    Some(Column { database, table, org_table, org_name, charset, name, length, kind, flags, decimals })
}

/// The end marker of a list of columns or rows.
fn is_end(packet: &[u8]) -> bool {
    packet.first() == Some(&0xFE) && packet.len() < 9
}

impl Client {
    pub fn connect(options: &Options) -> Result<Client, Error> {
        let socket = open_socket(options)?;
        socket.set_read_timeout(options.read_timeout);
        let mut client = Client {
            channel: Channel::new(socket),
            server_version: Vec::new(),
            status: 0,
            insert_id: 0,
            warnings: 0,
            thread_id: 0,
            info: None,
            charset: charset::Cset::Single,
            charset_name: "",
            over_unix: options.socket.is_some(),
            secure: false,
            broken: false,
            unread: false,
            lazy_rows: false,
            bad_rows: Vec::new(),
            defer_row_errors: false,
            row_error: None,
            notices: Vec::new(),
            held: false,
            infile: Infile::default(),
            nonce: Vec::new(),
            plugin: Vec::new(),
            collation: 0,
            attributes: Vec::new(),
        };
        auth::handshake(&mut client, options).map_err(|mut error| {
            // Nothing from the server says why, so the client says what it can.
            let unexplained = error.code == Error::malformed().code && !error.notices.is_empty();
            error.notices.splice(0..0, std::mem::take(&mut client.notices));
            if unexplained {
                let host = String::from_utf8_lossy(options.host);
                error.code = 2002;
                error.message = format!("Unknown error while trying to connect via tcp://{host}:{}", options.port).into_bytes();
            }
            error
        })?;
        Ok(client)
    }

    fn read(&mut self) -> Result<Vec<u8>, Error> {
        self.channel.read().map_err(|_| {
            self.broken = true;
            Error::gone()
        })
    }

    fn write(&mut self, payload: &[u8]) -> Result<(), Error> {
        self.channel.write(payload).map_err(|_| {
            self.broken = true;
            Error::gone()
        })
    }

    /// Starts a new exchange. Results still to be read forbid it.
    fn command(&mut self, command: u8, argument: &[u8]) -> Result<(), Error> {
        if self.broken {
            return Err(Error::gone());
        }
        if self.unread || self.held || self.more_results() {
            return Err(Error::out_of_sync());
        }
        self.channel.sequence = 0;
        let mut payload = Vec::with_capacity(argument.len() + 1);
        payload.push(command);
        payload.extend_from_slice(argument);
        self.write(&payload)
    }

    /// Takes leave of the server; every later command finds it gone.
    pub fn quit(&mut self) {
        if !self.broken {
            self.channel.sequence = 0;
            let _ = self.channel.write(&[QUIT]);
            self.broken = true;
        }
    }

    /// A statement has rows nobody has taken yet, or keeps them from others.
    pub fn hold(&mut self, held: bool) {
        self.held = held;
    }

    /// The flags the server last said its state has.
    pub fn server_status(&self) -> u16 {
        self.status
    }

    pub fn more_results(&self) -> bool {
        self.status & MORE_RESULTS != 0
    }

    pub fn in_transaction(&self) -> bool {
        self.status & IN_TRANSACTION != 0
    }

    pub fn no_backslash_escapes(&self) -> bool {
        self.status & NO_BACKSLASH_ESCAPES != 0
    }

    /// The status of an OK or end packet.
    /// `None` if the packet ends early.
    fn finish(&mut self, packet: &[u8]) -> Option<u64> {
        if packet.first() == Some(&0) {
            let answer = Answer::read(packet).filter(|answer| answer.length != NO_LENGTH)?;
            return Some(self.take(&answer));
        }
        let mut reader = Reader::new(packet.get(1..)?);
        if packet.len() > 1 {
            self.warnings = reader.integer(2)? as u16;
            self.status = reader.integer(2)? as u16;
        } else {
            self.warnings = 0;
            self.status = 0;
        }
        Some(0)
    }

    /// Keeps what an OK packet says and gives the number of rows.
    fn take(&mut self, answer: &Answer) -> u64 {
        self.insert_id = answer.insert_id;
        self.status = answer.status;
        self.warnings = answer.warnings;
        self.info = answer.message();
        answer.affected
    }

    /// Why the answer to a statement cannot be read.
    fn bad_header(packet: &[u8]) -> Error {
        let mut error = Error::short(1232, "RSET_HEADER");
        // The text after the counts of an OK answer.
        let answer = Answer::read(packet).filter(|_| packet.first() == Some(&0));
        if let Some(answer) = answer.filter(|answer| answer.length != NO_LENGTH && answer.overruns()) {
            let over = answer.length - answer.rest.len() as u64;
            error = Error::malformed()
                .with(format!("RSET_HEADER packet additional data length is past {over} bytes the packet size"));
        }
        error.with("Error reading result set's header")
    }

    /// Reads one result of a query or of an executed statement, rows and all.
    fn result(&mut self, binary: bool) -> Result<Reply, Error> {
        match self.head()? {
            Head::Ok { affected } => Ok(Reply::Ok { affected }),
            Head::Rows { columns } => {
                let rows = self.all_rows(&columns, binary)?;
                Ok(Reply::Rows { columns, rows })
            }
        }
    }

    /// Every row left of the result being read.
    pub fn all_rows(&mut self, columns: &[Column], binary: bool) -> Result<Vec<Vec<Value>>, Error> {
        let mut rows = Vec::new();
        loop {
            match self.row(columns, binary) {
                Ok(Some(row)) => rows.push(row),
                Ok(None) => return Ok(rows),
                Err(error) if self.lazy_rows && !error.notices.is_empty() => {
                    self.bad_rows = error.notices;
                    self.discard_rows();
                    return Ok(rows);
                }
                // It came from the server, which has ended the result.
                Err(error) if self.defer_row_errors && !self.broken && !self.unread && error.notices.is_empty() => {
                    self.row_error = Some(error);
                    return Ok(rows);
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// The error that ended the rows of the statement just executed.
    pub fn take_row_error(&mut self) -> Option<Error> {
        self.row_error.take()
    }

    /// What is to be said after the last row of the result just read.
    pub fn take_bad_rows(&mut self) -> Vec<String> {
        std::mem::take(&mut self.bad_rows)
    }

    /// Reads how a result starts. Rows, if it has any, are then read one by
    /// one with `row`, and nothing else can be sent until they all are.
    fn head(&mut self) -> Result<Head, Error> {
        self.bad_rows.clear();
        self.row_error = None;
        let head = self.read()?;
        // What the last statement said of its rows is gone with the answer.
        self.info = None;
        // After an answer that cannot be read the connection counts as left:
        // nothing more is sent over it, not even the farewell.
        let unreadable = |client: &mut Client| {
            client.broken = true;
            Client::bad_header(&head)
        };
        match head.first() {
            Some(0) => {
                // A length that cannot be read is no message at all here.
                let answer = Answer::read(&head)
                    .filter(|answer| answer.length == NO_LENGTH || !answer.overruns())
                    .ok_or_else(|| unreadable(self))?;
                let affected = self.take(&answer);
                if answer.length == NO_LENGTH {
                    self.info = None;
                }
                return Ok(Head::Ok { affected });
            }
            Some(0xFF) => {
                self.status &= !MORE_RESULTS;
                return Err(server_error(&head));
            }
            Some(0xFB) => return self.send_file(&head[1..]),
            _ => {}
        }
        let count = Reader::new(&head).length().flatten().ok_or_else(|| unreadable(self))?;
        let columns = self.columns(count as usize)?;
        // A result set has no identifier of a new row.
        self.insert_id = 0;
        self.unread = true;
        Ok(Head::Rows { columns })
    }

    /// The next row of the result being read, `None` after the last.
    pub fn row(&mut self, columns: &[Column], binary: bool) -> Result<Option<Vec<Value>>, Error> {
        if !self.unread {
            return Ok(None);
        }
        // The connection was closed under the result.
        if self.broken {
            self.unread = false;
            return Err(Error::out_of_sync());
        }
        let packet = self.read()?;
        if is_end(&packet) {
            self.unread = false;
            // Too short a marker says nothing about warnings and status.
            if packet.len() >= 5 {
                self.finish(&packet);
            }
            return Ok(None);
        }
        if packet.first() == Some(&0xFF) {
            self.unread = false;
            self.status &= !MORE_RESULTS;
            return Err(server_error(&packet));
        }
        let row = if binary {
            codec::binary_row(&packet, columns)
        } else {
            let mut reader = Reader::new(&packet);
            columns
                .iter()
                .map(|_| Some(reader.counted()?.map_or(Value::Null, |v| Value::str(v.to_vec()))))
                .collect::<Option<Vec<_>>>()
                .ok_or("Field length pointing after end of packet")
        };
        row.map_err(|what| Error::malformed().with(format!("Malformed server packet. {what}"))).map(Some)
    }

    /// Reads and drops the rows of the result being read.
    pub fn discard_rows(&mut self) {
        while self.unread {
            match self.read() {
                Ok(packet) if is_end(&packet) => {
                    self.unread = false;
                    let _ = self.finish(&packet);
                }
                Ok(packet) if packet.first() != Some(&0xFF) => {}
                _ => self.unread = false,
            }
        }
    }

    /// Sends a query and reads how its first result starts.
    pub fn open_query(&mut self, sql: &[u8]) -> Result<Head, Error> {
        self.command(QUERY, sql)?;
        self.head()
    }

    /// The start of the result after the last one; only while `more_results`.
    pub fn open_next_result(&mut self) -> Result<Head, Error> {
        self.head()
    }

    /// The column definitions and the marker after them.
    fn columns(&mut self, count: usize) -> Result<Vec<Column>, Error> {
        let columns = self.definitions(count)?;
        self.end_of_definitions(count)?;
        Ok(columns)
    }

    fn definitions(&mut self, count: usize) -> Result<Vec<Column>, Error> {
        let mut columns = Vec::new();
        for _ in 0..count {
            let packet = self.read()?;
            columns.push(parse_column(&packet).ok_or_else(|| bad_column(&packet))?);
        }
        Ok(columns)
    }

    fn end_of_definitions(&mut self, count: usize) -> Result<(), Error> {
        if count > 0 {
            let end = self.read()?;
            if end.first() == Some(&0xFE) && (2..5).contains(&end.len()) {
                return Err(Error::short(1049, "EOF"));
            }
            // It says whether more results follow this one.
            if is_end(&end) {
                self.finish(&end).ok_or_else(|| Error::short(1049, "EOF"))?;
            }
        }
        Ok(())
    }

    /// Sends a query and reads its first result.
    pub fn query(&mut self, sql: &[u8]) -> Result<Reply, Error> {
        self.command(QUERY, sql)?;
        self.result(false)
    }

    /// The result after the last one read; only while `more_results`.
    pub fn next_result(&mut self, binary: bool) -> Result<Reply, Error> {
        self.result(binary)
    }

    /// Reads and drops what is left of several results.
    pub fn drain(&mut self, binary: bool) -> Result<(), Error> {
        while self.more_results() {
            self.next_result(binary)?;
        }
        Ok(())
    }

    pub fn prepare(&mut self, sql: &[u8]) -> Result<Statement, Error> {
        self.command(PREPARE, sql)?;
        let head = self.read()?;
        if head.first() != Some(&0) {
            return Err(server_error(&head));
        }
        let mut reader = Reader::new(&head[1..]);
        let id = reader.integer(4).ok_or_else(Error::malformed)? as u32;
        let columns = reader.integer(2).ok_or_else(Error::malformed)? as usize;
        let parameters = reader.integer(2).ok_or_else(Error::malformed)? as usize;
        self.columns(parameters)?;
        let statement = Statement { id, parameters, columns: Vec::new() };
        // A statement whose result cannot be described is given up, but not
        // one that only lacks the marker after the description.
        let described = self.definitions(columns).inspect_err(|_| self.close(&statement))?;
        self.end_of_definitions(columns)?;
        Ok(Statement { columns: described, ..statement })
    }

    pub fn execute(&mut self, statement: &Statement, parameters: &[Parameter]) -> Result<Reply, Error> {
        let mut request = statement.id.to_le_bytes().to_vec();
        // No cursor; one iteration.
        request.extend_from_slice(&[0, 1, 0, 0, 0]);
        if !parameters.is_empty() {
            let mut nulls = vec![0u8; parameters.len().div_ceil(8)];
            let mut kinds = Vec::new();
            let mut values = Vec::new();
            for (index, parameter) in parameters.iter().enumerate() {
                let kind = match parameter {
                    Parameter::Null => {
                        nulls[index / 8] |= 1 << (index % 8);
                        types::NULL
                    }
                    Parameter::Int(i) => {
                        values.extend_from_slice(&i.to_le_bytes());
                        types::LONGLONG
                    }
                    Parameter::Double(d) => {
                        values.extend_from_slice(&d.to_le_bytes());
                        types::DOUBLE
                    }
                    Parameter::Bytes(bytes) => {
                        packet::put_length(&mut values, bytes.len() as u64);
                        values.extend_from_slice(bytes);
                        types::VAR_STRING
                    }
                };
                kinds.extend_from_slice(&[kind, 0]);
            }
            request.extend_from_slice(&nulls);
            request.push(1); // the types follow
            request.extend_from_slice(&kinds);
            request.extend_from_slice(&values);
        }
        self.command(EXECUTE, &request)?;
        self.result(true)
    }

    /// Frees a prepared statement; the server does not answer.
    pub fn close(&mut self, statement: &Statement) {
        if !self.broken && !self.more_results() {
            let _ = self.command(CLOSE, &statement.id.to_le_bytes());
        }
    }

    pub fn reset(&mut self, statement: &Statement) -> Result<(), Error> {
        self.command(RESET, &statement.id.to_le_bytes())?;
        let packet = self.read()?;
        match packet.first() {
            Some(0) => Ok(()),
            _ => Err(server_error(&packet)),
        }
    }

    /// Lets a query hold several statements, or no longer.
    pub fn set_multi_statements(&mut self, allowed: bool) -> Result<(), Error> {
        self.command(SET_OPTION, &[u8::from(!allowed), 0])?;
        let packet = self.read()?;
        match packet.first() {
            Some(0xFF) => Err(server_error(&packet)),
            _ if packet.len() > 1 && self.finish(&packet).is_none() => {
                Err(Error::short(1049, "EOF").answering("SET_OPTION"))
            }
            _ => Ok(()),
        }
    }

    /// Sends a statement; its answer is the next result.
    pub fn send_query(&mut self, sql: &[u8]) -> Result<(), Error> {
        self.command(QUERY, sql)
    }

    pub fn dump_debug_info(&mut self) -> Result<(), Error> {
        self.simple(DEBUG, &[])
    }

    pub fn refresh(&mut self, options: u8) -> Result<(), Error> {
        self.simple(REFRESH, &[options])
    }

    /// A command answered by success or an error.
    fn simple(&mut self, command: u8, data: &[u8]) -> Result<(), Error> {
        self.command(command, data)?;
        let packet = self.read()?;
        match packet.first() {
            Some(0xFF) => Err(server_error(&packet)),
            _ => Ok(()),
        }
    }

    pub fn change_user(&mut self, user: &[u8], password: &[u8], database: &[u8]) -> Result<(), Error> {
        auth::change_user(self, user, password, database)
    }

    pub fn ping(&mut self) -> Result<(), Error> {
        self.command(PING, &[])?;
        let packet = self.read()?;
        // It leaves the identifier of the last new row as it was.
        let inserted = self.insert_id;
        let done = self.finish(&packet);
        self.insert_id = inserted;
        done.map(|_| ()).ok_or_else(|| Error::short(965, "OK").answering("PING"))
    }

    /// `COM_INIT_DB`.
    pub fn select_db(&mut self, name: &[u8]) -> Result<(), Error> {
        self.command(INIT_DB, name)?;
        let packet = self.read()?;
        match packet.first() {
            Some(0xFF) => Err(server_error(&packet)),
            _ => {
                let done = self.finish(&packet);
                done.map(|_| ()).ok_or_else(|| Error::short(965, "OK").answering("INIT_DB"))
            }
        }
    }

    pub fn statistics(&mut self) -> Result<Vec<u8>, Error> {
        self.command(STATISTICS, &[])?;
        self.read()
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.quit();
    }
}
