//! Safe access to the system's libcurl. The bound functions are the ones
//! declared in `ffi.rs`.
//!
//! Why the calls are sound:
//! - An easy handle keeps everything libcurl only points to (lists, the form,
//!   the share, the error buffer) for as long as the handle lives.
//! - The callbacks reach the program through a pointer that is set only while
//!   a transfer call with a borrowed [`Host`] runs.
//! - Options are checked to be of the kind of the value given, so libcurl never
//!   reads a number as a pointer or the other way round.

mod ffi;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{c_char, c_double, c_int, c_long, c_void, CStr, CString};
use std::rc::Rc;

/// What a transfer asks of the program. `id` is the handle's.
pub trait Host {
    /// Takes body bytes; a number other than their length stops the transfer.
    fn write(&self, id: u64, data: &[u8]) -> usize;
    fn header(&self, id: u64, data: &[u8]) -> usize;
    /// Fills the buffer, or returns one of libcurl's read codes.
    fn read(&self, id: u64, buffer: &mut [u8]) -> usize;
    fn seek(&self, id: u64, offset: i64, origin: i32) -> i32;
    fn progress(&self, id: u64, amounts: [f64; 4]) -> i32;
    fn transfer_info(&self, id: u64, amounts: [i64; 4]) -> i32;
    fn debug(&self, id: u64, kind: i32, data: &[u8]);
    fn matches(&self, id: u64, pattern: &[u8], name: &[u8]) -> i32;
    /// Before a request is sent on a connection.
    fn connected(&self, id: u64, remote: &[u8], local: &[u8], remote_port: i32, local_port: i32) -> i32;
    fn host_key(&self, id: u64, kind: i32, key: &[u8]) -> i32;
}

/// The callbacks that are only set when the program wants them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Hook {
    Seek,
    Progress,
    TransferInfo,
    Matches,
    Connected,
    HostKey,
}

struct Context {
    id: u64,
    host: Cell<Option<*const (dyn Host + 'static)>>,
}

struct List(*mut ffi::Slist);

impl Drop for List {
    fn drop(&mut self) {
        // SAFETY: made by curl_slist_append and freed once.
        unsafe { ffi::curl_slist_free_all(self.0) };
    }
}

fn strings(mut list: *const ffi::Slist) -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    while !list.is_null() {
        // SAFETY: a list of libcurl: each node has a string and the next one.
        unsafe {
            all.push(text((*list).data).unwrap_or_default());
            list = (*list).next;
        }
    }
    all
}

/// SAFETY: null or a terminated string.
unsafe fn text(pointer: *const c_char) -> Option<Vec<u8>> {
    // SAFETY: as the caller says.
    (!pointer.is_null()).then(|| unsafe { CStr::from_ptr(pointer) }.to_bytes().to_vec())
}

fn terminated(bytes: &[u8]) -> CString {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    CString::new(&bytes[..end]).unwrap_or_default()
}

/// One part of a form.
pub struct Part {
    pub name: Vec<u8>,
    pub data: Vec<u8>,
    pub filename: Option<Vec<u8>>,
    pub content_type: Option<Vec<u8>>,
}

struct Form(*mut ffi::Mime);

impl Drop for Form {
    fn drop(&mut self) {
        // SAFETY: made by curl_mime_init and freed once.
        unsafe { ffi::curl_mime_free(self.0) };
    }
}

const WRITE_DATA: c_int = 10001;
const URL_OPTION: c_int = 10002;
const READ_DATA: c_int = 10009;
const ERROR_BUFFER: c_int = 10010;
const POSTFIELDS: c_int = 10015;
const HEADER_DATA: c_int = 10029;
const PROGRESS_DATA: c_int = 10057;
const DEBUG_DATA: c_int = 10095;
const SHARE_OPTION: c_int = 10100;
const COPY_POSTFIELDS: c_int = 10165;
const SEEK_DATA: c_int = 10168;
const MATCH_DATA: c_int = 10202;
const FORM: c_int = 10269;
const CONNECTED_DATA: c_int = 10313;
const HOST_KEY_DATA: c_int = 10317;
const WRITE_FUNCTION: c_int = 20011;
const READ_FUNCTION: c_int = 20012;
const PROGRESS_FUNCTION: c_int = 20056;
const HEADER_FUNCTION: c_int = 20079;
const DEBUG_FUNCTION: c_int = 20094;
const SEEK_FUNCTION: c_int = 20167;
const MATCH_FUNCTION: c_int = 20200;
const TRANSFER_INFO_FUNCTION: c_int = 20219;
const CONNECTED_FUNCTION: c_int = 20312;
const HOST_KEY_FUNCTION: c_int = 20316;
const POSTFIELD_SIZE: c_int = 30120;

const ERROR_SIZE: usize = 256;

/// An easy handle.
pub struct Easy {
    raw: *mut ffi::Curl,
    context: Box<Context>,
    error: Box<[std::cell::UnsafeCell<u8>; ERROR_SIZE + 1]>,
    lists: RefCell<HashMap<i32, Rc<List>>>,
    form: RefCell<Option<Form>>,
    share: RefCell<Option<Rc<Share>>>,
    hooked: RefCell<Vec<Hook>>,
}

/// SAFETY: the handle outlives the call and `context` points to its Context.
unsafe fn with_host<T>(context: *mut c_void, fallback: T, call: impl FnOnce(&dyn Host, u64) -> T) -> T {
    // SAFETY: as the caller says.
    let context = unsafe { &*context.cast::<Context>() };
    match context.host.get() {
        // SAFETY: set only while the transfer call borrowing it runs.
        Some(host) => call(unsafe { &*host }, context.id),
        None => fallback,
    }
}

/// SAFETY: `data` points to `length` bytes, or is null with none.
unsafe fn bytes<'a>(data: *const c_char, length: usize) -> &'a [u8] {
    match length {
        0 => &[],
        // SAFETY: as the caller says.
        _ => unsafe { std::slice::from_raw_parts(data.cast(), length) },
    }
}

// SAFETY of the callbacks: libcurl passes the data pointer set in `hooks` and
// buffers of the stated sizes.
unsafe extern "C" fn on_write(data: *mut c_char, size: usize, count: usize, context: *mut c_void) -> usize {
    unsafe { with_host(context, 0, |host, id| host.write(id, bytes(data, size * count))) }
}

unsafe extern "C" fn on_header(data: *mut c_char, size: usize, count: usize, context: *mut c_void) -> usize {
    unsafe { with_host(context, 0, |host, id| host.header(id, bytes(data, size * count))) }
}

unsafe extern "C" fn on_read(data: *mut c_char, size: usize, count: usize, context: *mut c_void) -> usize {
    unsafe {
        let buffer = std::slice::from_raw_parts_mut(data.cast::<u8>(), size * count);
        buffer.fill(0);
        with_host(context, 0, |host, id| host.read(id, buffer))
    }
}

unsafe extern "C" fn on_seek(context: *mut c_void, offset: i64, origin: c_int) -> c_int {
    unsafe { with_host(context, 2, |host, id| host.seek(id, offset, origin)) }
}

unsafe extern "C" fn on_progress(context: *mut c_void, a: c_double, b: c_double, c: c_double, d: c_double) -> c_int {
    unsafe { with_host(context, 0, |host, id| host.progress(id, [a, b, c, d])) }
}

unsafe extern "C" fn on_transfer_info(context: *mut c_void, a: i64, b: i64, c: i64, d: i64) -> c_int {
    unsafe { with_host(context, 0, |host, id| host.transfer_info(id, [a, b, c, d])) }
}

unsafe extern "C" fn on_debug(_: *mut ffi::Curl, kind: c_int, data: *mut c_char, size: usize, context: *mut c_void) -> c_int {
    unsafe { with_host(context, (), |host, id| host.debug(id, kind, bytes(data, size))) };
    0
}

unsafe extern "C" fn on_match(context: *mut c_void, pattern: *const c_char, name: *const c_char) -> c_int {
    unsafe {
        let (pattern, name) = (text(pattern).unwrap_or_default(), text(name).unwrap_or_default());
        with_host(context, 2, |host, id| host.matches(id, &pattern, &name))
    }
}

unsafe extern "C" fn on_connected(context: *mut c_void, remote: *mut c_char, local: *mut c_char, remote_port: c_int, local_port: c_int) -> c_int {
    unsafe {
        let (remote, local) = (text(remote).unwrap_or_default(), text(local).unwrap_or_default());
        with_host(context, 0, |host, id| host.connected(id, &remote, &local, remote_port, local_port))
    }
}

unsafe extern "C" fn on_host_key(context: *mut c_void, kind: c_int, key: *const c_char, length: usize) -> c_int {
    unsafe { with_host(context, 1, |host, id| host.host_key(id, kind, bytes(key, length))) }
}

impl Easy {
    /// A new handle that the callbacks name `id`.
    pub fn new(id: u64) -> Option<Easy> {
        // SAFETY: no arguments; null is checked.
        let raw = unsafe { ffi::curl_easy_init() };
        (!raw.is_null()).then(|| Easy::around(raw, id))
    }

    fn around(raw: *mut ffi::Curl, id: u64) -> Easy {
        let easy = Easy {
            raw,
            context: Box::new(Context { id, host: Cell::new(None) }),
            error: Box::new(std::array::from_fn(|_| Default::default())),
            lists: Default::default(),
            form: Default::default(),
            share: Default::default(),
            hooked: Default::default(),
        };
        easy.hooks();
        easy
    }

    /// Sets what every transfer of this handle uses.
    fn hooks(&self) {
        let context: *const Context = &*self.context;
        let context = context.cast_mut().cast::<c_void>();
        // SAFETY: the context and the error buffer live as long as the handle;
        // each function has the signature libcurl calls it with.
        unsafe {
            ffi::curl_easy_setopt(self.raw, ERROR_BUFFER, self.error[0].get());
            ffi::curl_easy_setopt(self.raw, WRITE_FUNCTION, on_write as unsafe extern "C" fn(_, _, _, _) -> _);
            ffi::curl_easy_setopt(self.raw, WRITE_DATA, context);
            ffi::curl_easy_setopt(self.raw, HEADER_FUNCTION, on_header as unsafe extern "C" fn(_, _, _, _) -> _);
            ffi::curl_easy_setopt(self.raw, HEADER_DATA, context);
            ffi::curl_easy_setopt(self.raw, READ_FUNCTION, on_read as unsafe extern "C" fn(_, _, _, _) -> _);
            ffi::curl_easy_setopt(self.raw, READ_DATA, context);
            ffi::curl_easy_setopt(self.raw, DEBUG_FUNCTION, on_debug as unsafe extern "C" fn(_, _, _, _, _) -> _);
            ffi::curl_easy_setopt(self.raw, DEBUG_DATA, context);
        }
    }

    /// Has the handle call the host for this from now on.
    pub fn hook(&self, hook: Hook) {
        let context: *const Context = &*self.context;
        let context = context.cast_mut().cast::<c_void>();
        self.hooked.borrow_mut().push(hook);
        // SAFETY: as in `hooks`.
        unsafe {
            match hook {
                Hook::Seek => {
                    ffi::curl_easy_setopt(self.raw, SEEK_FUNCTION, on_seek as unsafe extern "C" fn(_, _, _) -> _);
                    ffi::curl_easy_setopt(self.raw, SEEK_DATA, context);
                }
                Hook::Progress => {
                    ffi::curl_easy_setopt(self.raw, PROGRESS_FUNCTION, on_progress as unsafe extern "C" fn(_, _, _, _, _) -> _);
                    ffi::curl_easy_setopt(self.raw, PROGRESS_DATA, context);
                }
                Hook::TransferInfo => {
                    ffi::curl_easy_setopt(self.raw, TRANSFER_INFO_FUNCTION, on_transfer_info as unsafe extern "C" fn(_, _, _, _, _) -> _);
                    ffi::curl_easy_setopt(self.raw, PROGRESS_DATA, context);
                }
                Hook::Matches => {
                    ffi::curl_easy_setopt(self.raw, MATCH_FUNCTION, on_match as unsafe extern "C" fn(_, _, _) -> _);
                    ffi::curl_easy_setopt(self.raw, MATCH_DATA, context);
                }
                Hook::Connected => {
                    ffi::curl_easy_setopt(self.raw, CONNECTED_FUNCTION, on_connected as unsafe extern "C" fn(_, _, _, _, _) -> _);
                    ffi::curl_easy_setopt(self.raw, CONNECTED_DATA, context);
                }
                Hook::HostKey => {
                    ffi::curl_easy_setopt(self.raw, HOST_KEY_FUNCTION, on_host_key as unsafe extern "C" fn(_, _, _, _) -> _);
                    ffi::curl_easy_setopt(self.raw, HOST_KEY_DATA, context);
                }
            }
        }
    }

    pub fn id(&self) -> u64 {
        self.context.id
    }

    /// The handle's options anew; the callbacks stay with the new handle.
    pub fn duplicate(&self, id: u64) -> Option<Easy> {
        // SAFETY: a live handle; null is checked.
        let raw = unsafe { ffi::curl_easy_duphandle(self.raw) };
        if raw.is_null() {
            return None;
        }
        let easy = Easy::around(raw, id);
        *easy.lists.borrow_mut() = self.lists.borrow().clone();
        *easy.share.borrow_mut() = self.share.borrow().clone();
        // The copy's callbacks still pointed at this handle.
        for &hook in self.hooked.borrow().iter() {
            easy.hook(hook);
        }
        Some(easy)
    }

    pub fn reset(&self) {
        // SAFETY: a live handle; reset forgets every pointer it held.
        unsafe { ffi::curl_easy_reset(self.raw) };
        self.lists.borrow_mut().clear();
        self.form.borrow_mut().take();
        self.hooked.borrow_mut().clear();
        self.hooks();
    }

    /// A number option (the long and off_t kinds).
    pub fn set_long(&self, option: i32, value: i64) -> i32 {
        match option {
            // SAFETY: the option takes a long.
            0..10000 => unsafe { ffi::curl_easy_setopt(self.raw, option, value as c_long) },
            // SAFETY: the option takes a curl_off_t.
            30000..40000 => unsafe { ffi::curl_easy_setopt(self.raw, option, value) },
            _ => 48,
        }
    }

    /// A string option, or none of it. libcurl copies the string.
    pub fn set_text(&self, option: i32, value: Option<&[u8]>) -> i32 {
        // Object options that libcurl does not copy, or that are no strings.
        if !(10000..20000).contains(&option) || [WRITE_DATA, READ_DATA, ERROR_BUFFER, POSTFIELDS, HEADER_DATA].contains(&option) {
            return 48;
        }
        let value = value.map(terminated);
        let pointer = value.as_ref().map_or(std::ptr::null(), |v| v.as_ptr());
        // SAFETY: the option takes a string, which libcurl copies.
        unsafe { ffi::curl_easy_setopt(self.raw, option, pointer) }
    }

    pub fn set_url(&self, url: &[u8]) -> i32 {
        self.set_text(URL_OPTION, Some(url))
    }

    /// A list option; the handle keeps the list.
    pub fn set_list(&self, option: i32, values: &[Vec<u8>]) -> Option<i32> {
        let mut head: *mut ffi::Slist = std::ptr::null_mut();
        for value in values {
            let value = terminated(value);
            // SAFETY: a list being built; the string is copied.
            let grown = unsafe { ffi::curl_slist_append(head, value.as_ptr()) };
            if grown.is_null() {
                drop(List(head));
                return None;
            }
            head = grown;
        }
        // SAFETY: the option takes a list, kept below until it is replaced.
        let code = unsafe { ffi::curl_easy_setopt(self.raw, option, head) };
        self.lists.borrow_mut().insert(option, Rc::new(List(head)));
        Some(code)
    }

    /// The body of a POST, which libcurl copies.
    pub fn set_body(&self, body: &[u8]) -> i32 {
        // SAFETY: the size is set first, so the copy reads just the body.
        unsafe {
            ffi::curl_easy_setopt(self.raw, POSTFIELD_SIZE, body.len() as i64);
            ffi::curl_easy_setopt(self.raw, COPY_POSTFIELDS, body.as_ptr())
        }
    }

    /// A multipart POST.
    pub fn set_form(&self, parts: &[Part]) -> i32 {
        // SAFETY: the form belongs to this handle and is kept with it; libcurl
        // copies what each part is given.
        unsafe {
            let form = Form(ffi::curl_mime_init(self.raw));
            if form.0.is_null() {
                return 27;
            }
            for part in parts {
                let added = ffi::curl_mime_addpart(form.0);
                if added.is_null() {
                    return 27;
                }
                ffi::curl_mime_name(added, terminated(&part.name).as_ptr());
                ffi::curl_mime_data(added, part.data.as_ptr().cast(), part.data.len());
                if let Some(filename) = &part.filename {
                    ffi::curl_mime_filename(added, terminated(filename).as_ptr());
                }
                if let Some(content_type) = &part.content_type {
                    ffi::curl_mime_type(added, terminated(content_type).as_ptr());
                }
            }
            let code = ffi::curl_easy_setopt(self.raw, FORM, form.0);
            *self.form.borrow_mut() = Some(form);
            code
        }
    }

    pub fn set_blob(&self, option: i32, data: &[u8]) -> i32 {
        if !(40000..50000).contains(&option) {
            return 48;
        }
        // CURL_BLOB_COPY
        let blob = ffi::Blob { data: data.as_ptr().cast(), len: data.len(), flags: 1 };
        // SAFETY: the option takes a blob, which libcurl copies.
        unsafe { ffi::curl_easy_setopt(self.raw, option, &blob as *const ffi::Blob) }
    }

    pub fn set_share(&self, share: Rc<Share>) {
        // SAFETY: the share is kept as long as the handle uses it.
        unsafe { ffi::curl_easy_setopt(self.raw, SHARE_OPTION, share.0) };
        *self.share.borrow_mut() = Some(share);
    }

    /// Runs the transfer.
    pub fn perform(&self, host: &dyn Host) -> i32 {
        let before = self.context.host.replace(Some(erase(host)));
        // SAFETY: a live handle; the host is borrowed until the call returns.
        let code = unsafe { ffi::curl_easy_perform(self.raw) };
        self.context.host.set(before);
        code
    }

    /// The message of the last failure, if libcurl wrote one.
    pub fn error_text(&self) -> Vec<u8> {
        // SAFETY: the buffer is ours and libcurl terminates what it writes.
        unsafe { text(self.error[0].get().cast()) }.unwrap_or_default()
    }

    pub fn clear_error(&self) {
        // SAFETY: our own buffer, with no transfer writing it now.
        unsafe { *self.error[0].get() = 0 };
    }

    pub fn info_text(&self, info: i32) -> Result<Option<Vec<u8>>, i32> {
        if info & 0xf00000 != 0x100000 {
            return Err(43);
        }
        let mut pointer: *const c_char = std::ptr::null();
        // SAFETY: a string info writes a pointer to a string.
        match unsafe { ffi::curl_easy_getinfo(self.raw, info, &mut pointer as *mut *const c_char) } {
            0 => Ok(unsafe { text(pointer) }),
            code => Err(code),
        }
    }

    /// A long, off_t or socket info.
    pub fn info_long(&self, info: i32) -> Option<i64> {
        match info & 0xf00000 {
            0x200000 => {
                let mut value: c_long = 0;
                // SAFETY: a long info writes a long.
                let code = unsafe { ffi::curl_easy_getinfo(self.raw, info, &mut value as *mut c_long) };
                (code == 0).then_some(value as i64)
            }
            0x600000 => {
                let mut value: i64 = 0;
                // SAFETY: an off_t info writes a curl_off_t.
                let code = unsafe { ffi::curl_easy_getinfo(self.raw, info, &mut value as *mut i64) };
                (code == 0).then_some(value)
            }
            _ => None,
        }
    }

    pub fn info_double(&self, info: i32) -> Option<f64> {
        if info & 0xf00000 != 0x300000 {
            return None;
        }
        let mut value: c_double = 0.0;
        // SAFETY: a double info writes a double.
        let code = unsafe { ffi::curl_easy_getinfo(self.raw, info, &mut value as *mut c_double) };
        (code == 0).then_some(value)
    }

    /// The list infos that are the caller's to free: cookies and engines.
    pub fn info_list(&self, info: i32) -> Option<Vec<Vec<u8>>> {
        // CURLINFO_SSL_ENGINES, CURLINFO_COOKIELIST
        if ![0x40001b, 0x40001c].contains(&info) {
            return None;
        }
        let mut list: *mut ffi::Slist = std::ptr::null_mut();
        // SAFETY: these write a list the caller frees.
        let code = unsafe { ffi::curl_easy_getinfo(self.raw, info, &mut list as *mut *mut ffi::Slist) };
        (code == 0).then(|| strings(List(list).0))
    }

    /// The lines of each certificate of the server's chain.
    pub fn certificates(&self) -> Option<Vec<Vec<Vec<u8>>>> {
        let mut info: *const ffi::CertInfo = std::ptr::null();
        // SAFETY: CURLINFO_CERTINFO writes a pointer that stays the handle's.
        unsafe {
            if ffi::curl_easy_getinfo(self.raw, 0x400022, &mut info as *mut *const ffi::CertInfo) != 0 {
                return None;
            }
            let Some(info) = info.as_ref() else { return Some(Vec::new()) };
            Some((0..info.count.max(0) as usize).map(|i| strings(*info.certificates.add(i))).collect())
        }
    }

    pub fn pause(&self, bitmask: i32) -> i32 {
        // SAFETY: a live handle.
        unsafe { ffi::curl_easy_pause(self.raw, bitmask) }
    }

    pub fn upkeep(&self) -> i32 {
        // SAFETY: a live handle.
        unsafe { ffi::curl_easy_upkeep(self.raw) }
    }

    pub fn escape(&self, data: &[u8]) -> Option<Vec<u8>> {
        // A length of zero would have libcurl look for the end itself.
        if data.is_empty() {
            return Some(Vec::new());
        }
        let length = c_int::try_from(data.len()).ok()?;
        // SAFETY: `length` bytes are read; the result is freed by curl_free.
        unsafe {
            let out = ffi::curl_easy_escape(self.raw, data.as_ptr().cast(), length);
            let copy = text(out);
            ffi::curl_free(out.cast());
            copy
        }
    }

    pub fn unescape(&self, data: &[u8]) -> Option<Vec<u8>> {
        if data.is_empty() {
            return Some(Vec::new());
        }
        let length = c_int::try_from(data.len()).ok()?;
        let mut written: c_int = 0;
        // SAFETY: `length` bytes are read; `written` bytes come back.
        unsafe {
            let out = ffi::curl_easy_unescape(self.raw, data.as_ptr().cast(), length, &mut written);
            if out.is_null() {
                return None;
            }
            let copy = bytes(out, written.max(0) as usize).to_vec();
            ffi::curl_free(out.cast());
            Some(copy)
        }
    }
}

impl Drop for Easy {
    fn drop(&mut self) {
        // The handle goes before what it points to.
        // SAFETY: cleaned up once; a Multi holds its handles by Rc, so none is
        // still in one.
        unsafe { ffi::curl_easy_cleanup(self.raw) };
    }
}

fn erase<'a>(host: &'a dyn Host) -> *const (dyn Host + 'static) {
    // SAFETY: only the lifetime goes; the pointer is cleared before `'a` ends.
    unsafe { std::mem::transmute::<*const (dyn Host + 'a), *const (dyn Host + 'static)>(host) }
}

/// A multi handle and the easy handles in it.
pub struct Multi {
    raw: *mut ffi::Multi,
    handles: RefCell<Vec<Rc<Easy>>>,
}

/// A finished transfer.
pub struct Done {
    pub message: i32,
    pub result: i32,
    pub handle: Option<Rc<Easy>>,
}

impl Multi {
    pub fn new() -> Option<Multi> {
        // SAFETY: no arguments; null is checked.
        let raw = unsafe { ffi::curl_multi_init() };
        (!raw.is_null()).then(|| Multi { raw, handles: Default::default() })
    }

    pub fn add(&self, easy: Rc<Easy>) -> i32 {
        // SAFETY: both live; the handle is kept while it is in the multi.
        let code = unsafe { ffi::curl_multi_add_handle(self.raw, easy.raw) };
        if code == 0 {
            self.handles.borrow_mut().push(easy);
        }
        code
    }

    pub fn remove(&self, easy: &Rc<Easy>) -> i32 {
        // SAFETY: both live.
        let code = unsafe { ffi::curl_multi_remove_handle(self.raw, easy.raw) };
        if code == 0 {
            let mut handles = self.handles.borrow_mut();
            handles.retain(|held| !Rc::ptr_eq(held, easy));
        }
        code
    }

    pub fn handles(&self) -> Vec<Rc<Easy>> {
        self.handles.borrow().clone()
    }

    pub fn perform(&self, host: &dyn Host, running: &mut i32) -> i32 {
        let handles = self.handles();
        let host = erase(host);
        let before: Vec<_> = handles.iter().map(|easy| easy.context.host.replace(Some(host))).collect();
        // SAFETY: the host is borrowed until the call returns.
        let code = unsafe { ffi::curl_multi_perform(self.raw, running) };
        for (easy, before) in handles.iter().zip(before) {
            easy.context.host.set(before);
        }
        code
    }

    /// Waits for something to do: how many descriptors are ready.
    pub fn wait(&self, milliseconds: i32) -> Result<i32, i32> {
        let mut ready = 0;
        // SAFETY: no extra descriptors.
        match unsafe { ffi::curl_multi_wait(self.raw, std::ptr::null_mut(), 0, milliseconds, &mut ready) } {
            0 => Ok(ready),
            code => Err(code),
        }
    }

    pub fn next_message(&self) -> Option<(Done, i32)> {
        let mut queued = 0;
        // SAFETY: the message is read before anything else touches the multi.
        let (message, result, raw) = unsafe {
            let message = ffi::curl_multi_info_read(self.raw, &mut queued).as_ref()?;
            (message.msg, message.result.result, message.easy)
        };
        let handle = self.handles.borrow().iter().find(|easy| easy.raw == raw).cloned();
        Some((Done { message, result, handle }, queued))
    }

    pub fn set_long(&self, option: i32, value: i64) -> i32 {
        if !(0..10000).contains(&option) {
            return 6;
        }
        // SAFETY: the option takes a long.
        unsafe { ffi::curl_multi_setopt(self.raw, option, value as c_long) }
    }

    pub fn clear(&self) {
        for easy in self.handles.take() {
            // SAFETY: both live.
            unsafe { ffi::curl_multi_remove_handle(self.raw, easy.raw) };
        }
    }
}

impl Drop for Multi {
    fn drop(&mut self) {
        self.clear();
        // SAFETY: cleaned up once, with no handles left in it.
        unsafe { ffi::curl_multi_cleanup(self.raw) };
    }
}

/// Data that handles share.
pub struct Share(*mut ffi::Share);

impl Share {
    pub fn new() -> Option<Share> {
        // SAFETY: no arguments; null is checked.
        let raw = unsafe { ffi::curl_share_init() };
        (!raw.is_null()).then_some(Share(raw))
    }

    /// CURLSHOPT_SHARE and CURLSHOPT_UNSHARE, which take an int.
    pub fn set(&self, option: i32, value: i64) -> i32 {
        if ![1, 2].contains(&option) {
            return 1;
        }
        // SAFETY: both options take an int; no lock functions are needed, as
        // one thread uses the share.
        unsafe { ffi::curl_share_setopt(self.0, option, value as c_int) }
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        // SAFETY: the handles using it hold an Rc, so none is left.
        unsafe { ffi::curl_share_cleanup(self.0) };
    }
}

pub fn easy_message(code: i32) -> Option<Vec<u8>> {
    // SAFETY: any code gives a static string.
    unsafe { text(ffi::curl_easy_strerror(code)) }
}

pub fn multi_message(code: i32) -> Option<Vec<u8>> {
    // SAFETY: as above.
    unsafe { text(ffi::curl_multi_strerror(code)) }
}

pub fn share_message(code: i32) -> Option<Vec<u8>> {
    // SAFETY: as above.
    unsafe { text(ffi::curl_share_strerror(code)) }
}

/// What the library says of itself.
pub struct VersionInfo {
    pub age: i32,
    pub version_number: u32,
    pub features: i32,
    pub ssl_version_number: i64,
    pub version: Vec<u8>,
    pub host: Vec<u8>,
    pub ssl_version: Option<Vec<u8>>,
    pub libz_version: Option<Vec<u8>>,
    pub protocols: Vec<Vec<u8>>,
    pub ares: Option<Vec<u8>>,
    pub ares_number: i32,
    pub libidn: Option<Vec<u8>>,
    pub iconv_version_number: i32,
    pub libssh_version: Option<Vec<u8>>,
    pub brotli_version_number: u32,
    pub brotli_version: Option<Vec<u8>>,
}

pub fn version() -> VersionInfo {
    // SAFETY: the structure is static; any library this builds against has the
    // fields up to brotli's (CURLVERSION_FOURTH, age 3, and later).
    unsafe {
        let info = &*ffi::curl_version_info(10);
        let mut protocols = Vec::new();
        let mut next = info.protocols;
        while !next.is_null() && !(*next).is_null() {
            protocols.extend(text(*next));
            next = next.add(1);
        }
        VersionInfo {
            age: info.age,
            version_number: info.version_number,
            features: info.features,
            ssl_version_number: info.ssl_version_number as i64,
            version: text(info.version).unwrap_or_default(),
            host: text(info.host).unwrap_or_default(),
            ssl_version: text(info.ssl_version),
            libz_version: text(info.libz_version),
            protocols,
            ares: text(info.ares),
            ares_number: info.ares_number,
            libidn: text(info.libidn),
            iconv_version_number: info.iconv_version_number,
            libssh_version: text(info.libssh_version),
            brotli_version_number: info.brotli_version_number,
            brotli_version: text(info.brotli_version),
        }
    }
}
