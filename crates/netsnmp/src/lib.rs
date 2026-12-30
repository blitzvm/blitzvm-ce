//! Safe faces for net-snmp. The library is loaded as the program runs; where
//! it is absent `available` says so and nothing else here may be called.

mod ffi;

use ffi::{Api, Counter64, PduHead, SessionHead, VariableHead};
use std::ffi::{CStr, CString, c_char, c_int, c_ulong};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

/// A part of an object identifier.
pub type SubId = c_ulong;

/// `MAX_OID_LEN`.
pub const MAX_OID_LEN: usize = 128;

pub const VERSION_1: i64 = 0;
pub const VERSION_2C: i64 = 1;
pub const VERSION_3: i64 = 3;

pub const MSG_GET: i32 = 0xA0;
pub const MSG_GETNEXT: i32 = 0xA1;
pub const MSG_SET: i32 = 0xA3;
pub const MSG_GETBULK: i32 = 0xA5;

/// The boolean settings of the library (`NETSNMP_DS_LIB_*`).
pub mod flag {
    pub const MIB_COMMENT_TERM: i32 = 2;
    pub const MIB_PARSE_LABEL: i32 = 3;
    pub const MIB_REPLACE: i32 = 7;
    pub const PRINT_NUMERIC_ENUM: i32 = 8;
    pub const DONT_BREAKDOWN_OIDS: i32 = 10;
    pub const QUICK_PRINT: i32 = 13;
    pub const NUMERIC_TIMETICKS: i32 = 18;
    pub const ESCAPE_QUOTES: i32 = 19;
    pub const EXTENDED_INDEX: i32 = 22;
    pub const PRINT_HEX_TEXT: i32 = 23;
    pub const DONT_PRINT_UNITS: i32 = 29;
    pub const DONT_PERSIST_STATE: i32 = 32;
}

/// The number settings (`NETSNMP_DS_LIB_*`).
pub mod number {
    pub const OID_OUTPUT_FORMAT: i32 = 4;
    pub const STRING_OUTPUT_FORMAT: i32 = 5;
}

const LIBRARY_ID: c_int = 0;
const MIBDIRS: c_int = 11;

static STARTED: OnceLock<Started> = OnceLock::new();
static MIB_CHANGED: AtomicBool = AtomicBool::new(false);

/// What the first use of the library found.
struct Started {
    /// Where `netsnmp_pdu` keeps its list of variables.
    variables_at: usize,
    output: OutputOptions,
    mib: [bool; 3],
}

pub fn available() -> bool {
    ffi::library().is_some()
}

fn loaded() -> &'static Api {
    ffi::library().expect("asked only where the library was found")
}

/// The library, initialised (PHP_MINIT of ext/snmp).
fn api() -> &'static Api {
    started();
    loaded()
}

fn started() -> &'static Started {
    STARTED.get_or_init(|| {
        let api = loaded();
        // SAFETY: called once, before any other use of the library.
        unsafe {
            (api.init_snmp)(c"snmpapp".as_ptr());
            (api.netsnmp_ds_set_boolean)(LIBRARY_ID, flag::DONT_PERSIST_STATE, 1);
            // Errors are reported by the calls, not logged: LOGHANDLER_NONE
            // at LOG_ERR.
            (api.snmp_disable_log)();
            (api.netsnmp_register_loghandler)(6, 3);
            let flag = |id| (api.netsnmp_ds_get_boolean)(LIBRARY_ID, id) != 0;
            Started {
                variables_at: find_variables(api),
                output: read_output_options(api),
                mib: [flag(flag::MIB_PARSE_LABEL), flag(flag::MIB_COMMENT_TERM), flag(flag::MIB_REPLACE)],
            }
        }
    })
}

/// Puts a variable in a packet and looks for its address there, as the place
/// of the list differs between releases.
///
/// # Safety
/// The library must be initialised.
unsafe fn find_variables(api: &Api) -> usize {
    let oid: [SubId; 2] = [1, 3];
    // SAFETY: the packet is larger than the members before its list, and the
    // search ends at the list.
    unsafe {
        let pdu = (api.snmp_pdu_create)(MSG_GET);
        assert!(!pdu.is_null(), "out of memory");
        let added = (api.snmp_add_null_var)(pdu, oid.as_ptr(), oid.len()) as usize;
        let words = pdu.cast::<usize>();
        let at = (8..48).find(|&at| *words.add(at) == added).expect("net-snmp 5 keeps its variables in the packet");
        (api.snmp_free_pdu)(pdu);
        at
    }
}

/// The options that say how values and names are printed.
#[derive(Clone, Copy, Default)]
pub struct OutputOptions {
    pub quick_print: bool,
    pub enum_print: bool,
    pub numeric_index: bool,
    pub numeric_timeticks: bool,
    pub extended_index: bool,
    pub dont_print_units: bool,
    pub escape_quotes: bool,
    pub print_hex_text: bool,
    pub string_output_format: i32,
    pub oid_output_format: i32,
}

unsafe fn read_output_options(api: &Api) -> OutputOptions {
    // SAFETY: reads settings of the initialised library.
    unsafe {
        let flag = |id| (api.netsnmp_ds_get_boolean)(LIBRARY_ID, id) != 0;
        OutputOptions {
            quick_print: flag(flag::QUICK_PRINT),
            enum_print: flag(flag::PRINT_NUMERIC_ENUM),
            numeric_index: flag(flag::DONT_BREAKDOWN_OIDS),
            numeric_timeticks: flag(flag::NUMERIC_TIMETICKS),
            extended_index: flag(flag::EXTENDED_INDEX),
            dont_print_units: flag(flag::DONT_PRINT_UNITS),
            escape_quotes: flag(flag::ESCAPE_QUOTES),
            print_hex_text: flag(flag::PRINT_HEX_TEXT),
            string_output_format: (api.netsnmp_ds_get_int)(LIBRARY_ID, number::STRING_OUTPUT_FORMAT),
            oid_output_format: (api.netsnmp_ds_get_int)(LIBRARY_ID, number::OID_OUTPUT_FORMAT),
        }
    }
}

pub fn output_options() -> OutputOptions {
    // SAFETY: the library is initialised.
    unsafe { read_output_options(api()) }
}

pub fn set_output_options(options: &OutputOptions) {
    set_flag(flag::QUICK_PRINT, options.quick_print);
    set_flag(flag::PRINT_NUMERIC_ENUM, options.enum_print);
    set_flag(flag::DONT_BREAKDOWN_OIDS, options.numeric_index);
    set_flag(flag::NUMERIC_TIMETICKS, options.numeric_timeticks);
    set_flag(flag::EXTENDED_INDEX, options.extended_index);
    set_flag(flag::DONT_PRINT_UNITS, options.dont_print_units);
    set_flag(flag::ESCAPE_QUOTES, options.escape_quotes);
    set_flag(flag::PRINT_HEX_TEXT, options.print_hex_text);
    set_number(number::STRING_OUTPUT_FORMAT, options.string_output_format);
    set_number(number::OID_OUTPUT_FORMAT, options.oid_output_format);
}

pub fn flag_of(id: i32) -> bool {
    // SAFETY: reads a setting.
    unsafe { (api().netsnmp_ds_get_boolean)(LIBRARY_ID, id) != 0 }
}

pub fn set_flag(id: i32, value: bool) {
    // SAFETY: changes a setting.
    unsafe {
        (api().netsnmp_ds_set_boolean)(LIBRARY_ID, id, c_int::from(value));
    }
}

pub fn set_number(id: i32, value: i32) {
    // SAFETY: changes a setting.
    unsafe {
        (api().netsnmp_ds_set_int)(LIBRARY_ID, id, value);
    }
}

/// Puts the settings back to what they were before any script (the request
/// start and end of ext/snmp).
pub fn restore() {
    let Some(started) = STARTED.get() else { return };
    if MIB_CHANGED.swap(false, Ordering::Relaxed) {
        init_mib(None);
    }
    set_output_options(&started.output);
    set_flag(flag::MIB_PARSE_LABEL, started.mib[0]);
    set_flag(flag::MIB_COMMENT_TERM, started.mib[1]);
    set_flag(flag::MIB_REPLACE, started.mib[2]);
}

pub fn version() -> Vec<u8> {
    // SAFETY: the library returns a string of its own.
    unsafe { text((api().netsnmp_get_version)()) }
}

/// Adds the definitions of a MIB file; the error is the C library's.
pub fn read_mib(path: &CStr) -> Result<(), std::io::Error> {
    MIB_CHANGED.store(true, Ordering::Relaxed);
    // SAFETY: the path ends in NUL.
    let tree = unsafe { (api().read_mib)(path.as_ptr()) };
    if tree.is_null() { Err(std::io::Error::last_os_error()) } else { Ok(()) }
}

/// Reads the MIB tree afresh, from `directories` if given.
pub fn init_mib(directories: Option<&CStr>) {
    if directories.is_some() {
        MIB_CHANGED.store(true, Ordering::Relaxed);
    }
    let api = api();
    // SAFETY: the library copies the string.
    unsafe {
        (api.shutdown_mib)();
        (api.netsnmp_ds_set_string)(LIBRARY_ID, MIBDIRS, directories.map_or(std::ptr::null(), CStr::as_ptr));
        (api.netsnmp_init_mib)();
    }
}

unsafe fn text(pointer: *const c_char) -> Vec<u8> {
    if pointer.is_null() {
        return Vec::new();
    }
    // SAFETY: the caller gives a string that ends in NUL.
    unsafe { CStr::from_ptr(pointer) }.to_bytes().to_vec()
}

pub fn parse_oid(name: &CStr) -> Option<Vec<SubId>> {
    let mut oid = [0; MAX_OID_LEN];
    let mut length = MAX_OID_LEN;
    // SAFETY: `length` is the room in `oid`.
    let found = unsafe { (api().snmp_parse_oid)(name.as_ptr(), oid.as_mut_ptr(), &mut length) };
    (!found.is_null()).then(|| oid[..length].to_vec())
}

fn printed(buffer: &[u8]) -> Vec<u8> {
    let end = buffer.iter().position(|&b| b == 0).unwrap_or(buffer.len());
    buffer[..end].to_vec()
}

/// An object identifier in the output format now set.
pub fn print_oid(oid: &[SubId]) -> Vec<u8> {
    let mut buffer = [0u8; 2048];
    // SAFETY: the buffer's length is passed with it.
    unsafe {
        (api().snprint_objid)(buffer.as_mut_ptr().cast(), buffer.len(), oid.as_ptr(), oid.len());
    }
    printed(&buffer)
}

/// The text of an error status of a reply.
pub fn error_status_text(status: i64) -> Vec<u8> {
    // SAFETY: the library returns a string of its own.
    unsafe { text((api().snmp_errstring)(status as c_int)) }
}

/// The text of an error code of the library.
pub fn api_error_text(code: i32) -> Vec<u8> {
    // SAFETY: the library returns a string of its own.
    unsafe { text((api().snmp_api_errstring)(code)) }
}

/// Whether a key can be made of the pass phrase for the protocol.
pub fn check_key(protocol: &[SubId], pass: &[u8]) -> Result<(), i32> {
    let mut key = [0u8; 64];
    let mut length = key.len();
    // SAFETY: each pointer comes with its length.
    let code = unsafe {
        (api().generate_Ku)(protocol.as_ptr(), protocol.len() as u32, pass.as_ptr(), pass.len(), key.as_mut_ptr(), &mut length)
    };
    if code == 0 { Ok(()) } else { Err(code) }
}

/// Whether the text is a context engine ID: hexadecimal of at most 32 bytes.
pub fn is_engine_id(hex: &CStr) -> bool {
    hex_to_bytes(hex).is_some()
}

fn hex_to_bytes(hex: &CStr) -> Option<Vec<u8>> {
    let mut bytes = [0u8; 32];
    let mut buffer = bytes.as_mut_ptr();
    let (mut room, mut length) = (bytes.len(), 0);
    // SAFETY: reallocation is refused, so the buffer stays ours.
    let read = unsafe { (api().snmp_hex_to_binary)(&mut buffer, &mut room, &mut length, 0, hex.as_ptr()) != 0 };
    read.then(|| bytes[..length].to_vec())
}

/// What a session of version 3 is secured by.
#[derive(Clone)]
pub struct Security {
    pub level: CString,
    pub authentication: Option<(CString, CString)>,
    pub privacy: Option<(CString, CString)>,
    pub context_name: Option<CString>,
    pub context_engine_id: Option<CString>,
}

/// What a session is opened with.
#[derive(Clone)]
pub struct Settings {
    pub version: i64,
    /// The address, as the library names a peer.
    pub peername: CString,
    /// The community, or the security name in version 3.
    pub community: CString,
    pub security: Option<Security>,
    pub timeout: i64,
    pub retries: i32,
}

/// Room enough for `netsnmp_session`.
type SessionRoom = [u64; 1024];

/// An open session.
pub struct Connection {
    session: *mut SessionHead,
}

impl Drop for Connection {
    fn drop(&mut self) {
        // SAFETY: the session was opened and is closed once.
        unsafe {
            (api().snmp_close)(self.session);
        }
    }
}

/// The message of the last failure of a session.
fn session_error(session: *mut SessionHead) -> Vec<u8> {
    let mut message = std::ptr::null_mut();
    // SAFETY: the library allocates the message, which is freed here.
    unsafe {
        (api().snmp_error)(session, std::ptr::null_mut(), std::ptr::null_mut(), &mut message);
        let copy = text(message);
        libc::free(message.cast());
        copy
    }
}

/// Fills a version 3 session by the library's own reading of command line
/// options, which makes the keys and knows the layout of the structure.
///
/// The session may point into the returned arguments, which must live until it
/// is opened. What the library allocates for it is not freed: releases differ
/// in which members are theirs.
fn parse_security(session: *mut SessionHead, settings: &Settings, security: &Security) -> Option<Vec<Vec<u8>>> {
    let mut arguments: Vec<Vec<u8>> = vec![b"snmp\0".to_vec()];
    let mut option = |name: &str, value: &CStr| {
        arguments.push(format!("{name}\0").into_bytes());
        arguments.push(value.to_bytes_with_nul().to_vec());
    };
    option("-v", c"3");
    option("-u", &settings.community);
    option("-l", &security.level);
    if let Some((protocol, pass)) = &security.authentication {
        option("-a", protocol);
        option("-A", pass);
    }
    if let Some((protocol, pass)) = &security.privacy {
        option("-x", protocol);
        option("-X", pass);
    }
    if let Some(name) = &security.context_name {
        option("-n", name);
    }
    // The library's option takes no engine ID of under five bytes, so a
    // stand-in is read, to be replaced by the one asked for.
    if security.context_engine_id.is_some() {
        option("-E", ENGINE_STAND_IN);
    }
    // The reading wants a host after the options, and takes an argument that
    // starts with a dash for one more option (-Lf names a file to log to).
    // The session's peer is set afterwards, so a fixed name serves here.
    arguments.push(b"localhost\0".to_vec());
    // The library writes over pass phrases, so it is given copies.
    let mut pointers: Vec<*mut c_char> = arguments.iter_mut().map(|a| a.as_mut_ptr().cast()).collect();
    let count = pointers.len() as c_int;
    pointers.push(std::ptr::null_mut());
    // SAFETY: each argument ends in NUL, and the session has room for the
    // whole structure.
    let parsed = unsafe { (api().snmp_parse_args)(count, pointers.as_mut_ptr(), session, c"".as_ptr(), std::ptr::null()) };
    if parsed < 0 {
        return None;
    }
    if let Some(id) = &security.context_engine_id {
        // SAFETY: `session` is the room just filled.
        let bytes = unsafe { set_context_engine_id(session, id) }?;
        arguments.push(bytes);
    }
    Some(arguments)
}

/// Thirty-one bytes, a length no other member of a session has.
const ENGINE_STAND_IN: &CStr = c"80000000b1e9d2c4a6f7089123456789abcdef0011223344556677889900aa";

/// Puts the bytes of `id` where the stand-in was read to
/// (`snmp_session_set_contextEngineID`). The session points into the result.
///
/// # Safety
/// `session` is a `SessionRoom` filled with the stand-in.
unsafe fn set_context_engine_id(session: *mut SessionHead, id: &CStr) -> Option<Vec<u8>> {
    let (stand_in, mut bytes) = (hex_to_bytes(ENGINE_STAND_IN)?, hex_to_bytes(id)?);
    let words = session.cast::<usize>();
    // SAFETY: the search stays in the room. The member before its length is
    // the pointer to the ID, and only a length of the stand-in is followed.
    unsafe {
        for at in 0..size_of::<SessionRoom>() / size_of::<usize>() - 1 {
            let pointer = *words.add(at) as *const u8;
            if *words.add(at + 1) != stand_in.len() || pointer.is_null() {
                continue;
            }
            if std::slice::from_raw_parts(pointer, stand_in.len()) == stand_in {
                *words.add(at) = bytes.as_mut_ptr() as usize;
                *words.add(at + 1) = bytes.len();
                return Some(bytes);
            }
        }
    }
    None
}

impl Connection {
    pub fn open(settings: &Settings) -> Result<Connection, Vec<u8>> {
        let api = api();
        let mut room: Box<SessionRoom> = Box::new([0; 1024]);
        let session = room.as_mut_ptr().cast::<SessionHead>();
        let mut peername = settings.peername.as_bytes_with_nul().to_vec();
        let mut community = settings.community.as_bytes_with_nul().to_vec();
        let _arguments;
        // SAFETY: `session` has room for the structure; the strings it is
        // given live until `snmp_open` has copied them.
        unsafe {
            match &settings.security {
                Some(security) => {
                    let Some(arguments) = parse_security(session, settings, security) else {
                        return Err(session_error(session));
                    };
                    _arguments = arguments;
                }
                None => {
                    (api.snmp_sess_init)(session);
                    (*session).version = settings.version;
                    if settings.version != VERSION_3 {
                        (*session).community = community.as_mut_ptr();
                        (*session).community_len = community.len() - 1;
                    }
                }
            }
            (*session).peername = peername.as_mut_ptr().cast();
            (*session).timeout = settings.timeout;
            (*session).retries = settings.retries;
            let opened = (api.snmp_open)(session);
            if opened.is_null() { Err(session_error(session)) } else { Ok(Connection { session: opened }) }
        }
    }

    /// Sends a packet and waits for the answer.
    pub fn send(&self, pdu: Pdu) -> Reply {
        let mut response = std::ptr::null_mut();
        let request = pdu.0;
        // The library frees what it sends.
        std::mem::forget(pdu);
        // SAFETY: the session is open and the packet ours to give.
        let status = unsafe { (api().snmp_synch_response)(self.session, request, &mut response) };
        let response = (!response.is_null()).then_some(Pdu(response));
        match (status, response) {
            (0, Some(response)) => Reply::Response(response),
            (2, _) => Reply::Timeout,
            _ => Reply::Error(session_error(self.session)),
        }
    }
}

pub enum Reply {
    Response(Pdu),
    Timeout,
    Error(Vec<u8>),
}

/// A request or an answer.
pub struct Pdu(*mut PduHead);

impl Drop for Pdu {
    fn drop(&mut self) {
        // SAFETY: the packet is owned and freed once.
        unsafe { (api().snmp_free_pdu)(self.0) }
    }
}

impl Pdu {
    pub fn new(command: i32) -> Pdu {
        // SAFETY: makes an empty packet.
        let pdu = unsafe { (api().snmp_pdu_create)(command) };
        assert!(!pdu.is_null(), "out of memory");
        Pdu(pdu)
    }

    /// The numbers of a GETBULK request, kept where an answer has its status.
    pub fn set_bulk(&mut self, non_repeaters: i64, max_repetitions: i64) {
        // SAFETY: the packet is ours.
        unsafe {
            (*self.0).errstat = non_repeaters;
            (*self.0).errindex = max_repetitions;
        }
    }

    pub fn add_null(&mut self, name: &[SubId]) {
        // SAFETY: the name comes with its length and is copied.
        unsafe {
            (api().snmp_add_null_var)(self.0, name.as_ptr(), name.len());
        }
    }

    /// Adds a value written as text; `kind` is the letter of its type.
    pub fn add(&mut self, name: &[SubId], kind: u8, value: &CStr) -> Result<(), i32> {
        // SAFETY: the name comes with its length, and both are copied.
        let code = unsafe { (api().snmp_add_var)(self.0, name.as_ptr(), name.len(), kind as c_char, value.as_ptr()) };
        if code == 0 { Ok(()) } else { Err(code) }
    }

    pub fn error_status(&self) -> i64 {
        // SAFETY: the packet is ours.
        unsafe { (*self.0).errstat }
    }

    pub fn error_index(&self) -> i64 {
        // SAFETY: the packet is ours.
        unsafe { (*self.0).errindex }
    }

    pub fn variables(&self) -> Vec<Variable<'_>> {
        let mut all = Vec::new();
        // SAFETY: the list was found at this place in packets of this library,
        // and lives as long as the packet.
        unsafe {
            let mut next = *self.0.cast::<usize>().add(started().variables_at) as *const VariableHead;
            while let Some(variable) = next.as_ref() {
                all.push(Variable(variable));
                next = variable.next;
            }
        }
        all
    }

    /// A new request without the variable the answer complains of.
    pub fn fixed(&self, command: i32) -> Option<Pdu> {
        // SAFETY: the answer is read and a new packet made.
        let pdu = unsafe { (api().snmp_fix_pdu)(self.0, command) };
        (!pdu.is_null()).then_some(Pdu(pdu))
    }
}

/// One variable of an answer.
#[derive(Clone, Copy)]
pub struct Variable<'a>(&'a VariableHead);

impl Variable<'_> {
    pub fn name(&self) -> &[SubId] {
        // SAFETY: the name has this many parts.
        unsafe { std::slice::from_raw_parts(self.0.name, self.0.name_length) }
    }

    /// The ASN.1 type.
    pub fn kind(&self) -> u8 {
        self.0.kind
    }

    pub fn length(&self) -> usize {
        self.0.value_length
    }

    pub fn bytes(&self) -> &[u8] {
        if self.0.value.is_null() {
            return &[];
        }
        // SAFETY: the value has this many bytes.
        unsafe { std::slice::from_raw_parts(self.0.value.cast(), self.0.value_length) }
    }

    /// The value of the integer types.
    pub fn integer(&self) -> i64 {
        // SAFETY: those types keep a `long`.
        unsafe { self.0.value.cast::<std::ffi::c_long>().as_ref().map_or(0, |&n| n as i64) }
    }

    pub fn object_id(&self) -> &[SubId] {
        if self.0.value.is_null() {
            return &[];
        }
        // SAFETY: the value of an object identifier is its parts.
        unsafe { std::slice::from_raw_parts(self.0.value.cast(), self.0.value_length / size_of::<SubId>()) }
    }

    pub fn counter64(&self) -> u64 {
        // SAFETY: the 64-bit types keep a `struct counter64`.
        let counter = unsafe { self.0.value.cast::<Counter64>().as_ref() };
        counter.map_or(0, |c| (c.high << 32) | (c.low & 0xffff_ffff))
    }

    pub fn float(&self) -> f32 {
        // SAFETY: the type keeps a `float`.
        unsafe { self.0.value.cast::<f32>().as_ref().copied().unwrap_or(0.0) }
    }

    pub fn double(&self) -> f64 {
        // SAFETY: the type keeps a `double`.
        unsafe { self.0.value.cast::<f64>().as_ref().copied().unwrap_or(0.0) }
    }

    /// The value as net-snmp prints it, if it fits in `room` bytes.
    pub fn print(&self, room: usize) -> Option<Vec<u8>> {
        let mut buffer = vec![0u8; room];
        // SAFETY: the buffer's length is passed with it.
        let written = unsafe {
            (api().snprint_value)(buffer.as_mut_ptr().cast(), buffer.len(), self.0.name, self.0.name_length, self.0)
        };
        (written != -1).then(|| printed(&buffer))
    }
}
