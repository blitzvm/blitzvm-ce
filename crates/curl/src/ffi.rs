//! The declarations of curl/curl.h that are used.

use std::ffi::{c_char, c_int, c_long, c_uint, c_void};

pub enum Curl {}
pub enum Multi {}
pub enum Share {}
pub enum Mime {}
pub enum Part {}

#[repr(C)]
pub struct Slist {
    pub data: *const c_char,
    pub next: *mut Slist,
}

#[repr(C)]
pub struct Message {
    pub msg: c_int,
    pub easy: *mut Curl,
    pub result: MessageData,
}

#[repr(C)]
pub union MessageData {
    pub whatever: *mut c_void,
    pub result: c_int,
}

#[repr(C)]
pub struct Blob {
    pub data: *const c_void,
    pub len: usize,
    pub flags: c_uint,
}

#[repr(C)]
pub struct CertInfo {
    pub count: c_int,
    pub certificates: *mut *mut Slist,
}

#[repr(C)]
pub struct Version {
    pub age: c_int,
    pub version: *const c_char,
    pub version_number: c_uint,
    pub host: *const c_char,
    pub features: c_int,
    pub ssl_version: *const c_char,
    pub ssl_version_number: c_long,
    pub libz_version: *const c_char,
    pub protocols: *const *const c_char,
    pub ares: *const c_char,
    pub ares_number: c_int,
    pub libidn: *const c_char,
    pub iconv_version_number: c_int,
    pub libssh_version: *const c_char,
    pub brotli_version_number: c_uint,
    pub brotli_version: *const c_char,
}

unsafe extern "C" {
    pub fn curl_easy_init() -> *mut Curl;
    pub fn curl_easy_cleanup(curl: *mut Curl);
    pub fn curl_easy_duphandle(curl: *mut Curl) -> *mut Curl;
    pub fn curl_easy_reset(curl: *mut Curl);
    pub fn curl_easy_setopt(curl: *mut Curl, option: c_int, ...) -> c_int;
    pub fn curl_easy_getinfo(curl: *mut Curl, info: c_int, ...) -> c_int;
    pub fn curl_easy_perform(curl: *mut Curl) -> c_int;
    pub fn curl_easy_pause(curl: *mut Curl, bitmask: c_int) -> c_int;
    pub fn curl_easy_upkeep(curl: *mut Curl) -> c_int;
    pub fn curl_easy_escape(curl: *mut Curl, text: *const c_char, length: c_int) -> *mut c_char;
    pub fn curl_easy_unescape(curl: *mut Curl, text: *const c_char, length: c_int, out: *mut c_int) -> *mut c_char;
    pub fn curl_easy_strerror(code: c_int) -> *const c_char;
    pub fn curl_free(pointer: *mut c_void);
    pub fn curl_version_info(age: c_int) -> *const Version;

    pub fn curl_slist_append(list: *mut Slist, text: *const c_char) -> *mut Slist;
    pub fn curl_slist_free_all(list: *mut Slist);

    pub fn curl_mime_init(curl: *mut Curl) -> *mut Mime;
    pub fn curl_mime_free(mime: *mut Mime);
    pub fn curl_mime_addpart(mime: *mut Mime) -> *mut Part;
    pub fn curl_mime_name(part: *mut Part, name: *const c_char) -> c_int;
    pub fn curl_mime_data(part: *mut Part, data: *const c_char, size: usize) -> c_int;
    pub fn curl_mime_filename(part: *mut Part, name: *const c_char) -> c_int;
    pub fn curl_mime_type(part: *mut Part, mime_type: *const c_char) -> c_int;

    pub fn curl_multi_init() -> *mut Multi;
    pub fn curl_multi_cleanup(multi: *mut Multi) -> c_int;
    pub fn curl_multi_add_handle(multi: *mut Multi, curl: *mut Curl) -> c_int;
    pub fn curl_multi_remove_handle(multi: *mut Multi, curl: *mut Curl) -> c_int;
    pub fn curl_multi_perform(multi: *mut Multi, running: *mut c_int) -> c_int;
    pub fn curl_multi_wait(multi: *mut Multi, extra: *mut c_void, count: c_uint, timeout_ms: c_int, ready: *mut c_int) -> c_int;
    pub fn curl_multi_info_read(multi: *mut Multi, queued: *mut c_int) -> *const Message;
    pub fn curl_multi_setopt(multi: *mut Multi, option: c_int, ...) -> c_int;
    pub fn curl_multi_strerror(code: c_int) -> *const c_char;

    pub fn curl_share_init() -> *mut Share;
    pub fn curl_share_cleanup(share: *mut Share) -> c_int;
    pub fn curl_share_setopt(share: *mut Share, option: c_int, ...) -> c_int;
    pub fn curl_share_strerror(code: c_int) -> *const c_char;
}
