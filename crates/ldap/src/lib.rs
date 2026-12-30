//! LDAP by libldap (`libldap.so.2`), which is loaded when first asked for.
//!
//! Every text handed to the library ends at its first NUL, as C sees it.

mod control;
mod ffi;

pub use control::{Attributes, Control, Decoded, SortKey, Vlv, attribute_list, values_filter};

use ffi::{Api, BerVal, Controls, LdapMod, Msg, api};
use std::cell::Cell;
use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::marker::PhantomData;
use std::ptr;
use std::rc::Rc;

pub const SUCCESS: c_int = 0;
pub const SIZELIMIT_EXCEEDED: c_int = 0x04;
pub const COMPARE_FALSE: c_int = 0x05;
pub const COMPARE_TRUE: c_int = 0x06;
pub const REFERRAL: c_int = 0x0a;
pub const ADMINLIMIT_EXCEEDED: c_int = 0x0b;
/// What a rebind callback that cannot answer returns.
pub const OTHER: c_int = 0x50;

pub const SCOPE_BASE: c_int = 0;
pub const SCOPE_ONELEVEL: c_int = 1;
pub const SCOPE_SUBTREE: c_int = 2;

pub const MOD_ADD: c_int = 0;
pub const MOD_DELETE: c_int = 1;
pub const MOD_REPLACE: c_int = 2;
const MOD_BVALUES: c_int = 0x80;

/// Whether the library is there.
pub fn available() -> bool {
    api().is_some()
}

fn c_string(bytes: &[u8]) -> CString {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    CString::new(&bytes[..end]).unwrap_or_default()
}

/// The bytes of a C string that may be missing.
///
/// # Safety
/// `text` is null or ends with a NUL.
unsafe fn text(text: *const c_char) -> Option<Vec<u8>> {
    if text.is_null() {
        return None;
    }
    Some(unsafe { CStr::from_ptr(text) }.to_bytes().to_vec())
}

/// The bytes a `berval` names.
///
/// # Safety
/// `value` names `len` readable bytes, or nothing.
unsafe fn bytes(value: &BerVal) -> Vec<u8> {
    if value.val.is_null() {
        return Vec::new();
    }
    unsafe { std::slice::from_raw_parts(value.val.cast::<u8>(), value.len as usize) }.to_vec()
}

/// A `berval` over bytes that the library only reads.
fn berval(bytes: Option<&[u8]>) -> BerVal {
    match bytes {
        Some(bytes) => BerVal { len: bytes.len() as c_ulong, val: bytes.as_ptr() as *mut c_char },
        None => BerVal { len: 0, val: ptr::null_mut() },
    }
}

/// A message of the server, or the chain of them that answers a request.
pub struct Message {
    api: &'static Api,
    ptr: Msg,
}

impl Drop for Message {
    fn drop(&mut self) {
        unsafe { (self.api.ldap_msgfree)(self.ptr) };
    }
}

/// One entry or reference of a chain, which it keeps alive.
#[derive(Clone)]
pub struct Entry {
    message: Rc<Message>,
    ptr: Msg,
}

/// How far the attributes of an entry have been walked.
pub struct Cursor {
    api: &'static Api,
    ber: ffi::Ber,
}

impl Cursor {
    /// Whether the entry had no attributes to walk at all.
    pub fn is_empty(&self) -> bool {
        self.ber.is_null()
    }
}

impl Drop for Cursor {
    fn drop(&mut self) {
        if !self.ber.is_null() {
            unsafe { (self.api.ber_free)(self.ber, 0) };
        }
    }
}

/// What to do to one attribute of an entry.
pub struct Change {
    pub operation: c_int,
    pub attribute: Vec<u8>,
    pub values: Option<Vec<Vec<u8>>>,
}

pub struct Search<'a> {
    pub base: &'a [u8],
    pub scope: c_int,
    pub filter: &'a [u8],
    /// The attributes wanted; all of them when none are named.
    pub attributes: Option<&'a [Vec<u8>]>,
    pub attributes_only: bool,
    pub sizelimit: c_int,
}

/// What the server says about how a request ended.
pub struct Outcome {
    pub code: c_int,
    pub matched: Option<Vec<u8>>,
    pub message: Option<Vec<u8>>,
    pub referrals: Vec<Vec<u8>>,
    pub controls: Vec<Control>,
}

/// What a SASL mechanism is told when it asks.
#[derive(Default)]
pub struct Sasl<'a> {
    pub dn: Option<&'a [u8]>,
    pub password: Option<&'a [u8]>,
    pub mechanism: Option<&'a [u8]>,
    pub realm: Option<&'a [u8]>,
    pub authentication_id: Option<&'a [u8]>,
    pub authorization_id: Option<&'a [u8]>,
    pub properties: Option<&'a [u8]>,
}

struct Answers {
    realm: Option<CString>,
    authentication_id: Option<CString>,
    password: Option<CString>,
    authorization_id: Option<CString>,
}

const SASL_QUIET: c_uint = 2;
const OPT_X_SASL_MECH: c_int = 0x6100;
const OPT_X_SASL_REALM: c_int = 0x6101;
const OPT_X_SASL_AUTHCID: c_int = 0x6102;
const OPT_X_SASL_AUTHZID: c_int = 0x6103;
const OPT_X_SASL_SECPROPS: c_int = 0x6106;

unsafe extern "C" fn interact(_ld: ffi::Ld, _flags: c_uint, defaults: *mut c_void, list: *mut c_void) -> c_int {
    // `defaults` is the `Answers` given to the bind, which is still running,
    // and `list` ends with the id 0.
    let answers = unsafe { &*defaults.cast::<Answers>() };
    let mut question = list.cast::<ffi::Interact>();
    unsafe {
        while (*question).id != 0 {
            let answer = match (*question).id {
                0x4008 => &answers.realm,
                0x4002 => &answers.authentication_id,
                0x4001 => &answers.authorization_id,
                0x4004 => &answers.password,
                _ => &None,
            };
            if let Some(answer) = answer {
                (*question).result = answer.as_ptr().cast();
                (*question).len = answer.as_bytes().len() as c_uint;
            }
            question = question.add(1);
        }
    }
    SUCCESS
}

/// Asked for each server a referral leads to, with its URL; answers with a
/// result code.
pub type Rebind<'a> = dyn FnMut(&[u8]) -> c_int + 'a;

thread_local! {
    static REBIND: Cell<Option<*mut Rebind<'static>>> = const { Cell::new(None) };
}

/// Runs `call` with `handler` answering the referrals it follows.
pub fn with_rebind<R>(handler: &mut Rebind<'_>, call: impl FnOnce() -> R) -> R {
    // The lifetime is forgotten only until `call` returns, when the handler
    // of before is put back.
    let handler = unsafe { std::mem::transmute::<*mut Rebind<'_>, *mut Rebind<'static>>(handler) };
    let before = REBIND.replace(Some(handler));
    let result = call();
    REBIND.set(before);
    result
}

unsafe extern "C" fn rebind(_ld: ffi::Ld, url: ffi::Text, _request: c_ulong, _id: c_int, _: *mut c_void) -> c_int {
    let Some(handler) = REBIND.take() else {
        return OTHER;
    };
    let url = unsafe { text(url) }.unwrap_or_default();
    // Set only while the `with_rebind` that owns the handler runs, and taken
    // while it is borrowed here.
    let code = unsafe { (*handler)(&url) };
    REBIND.set(Some(handler));
    code
}

#[repr(C)]
struct TimeVal {
    seconds: c_long,
    microseconds: c_long,
}

/// A session with a server, or the settings that new sessions start with.
pub struct Connection {
    api: &'static Api,
    ld: ffi::Ld,
    /// The session stays on its thread.
    _thread: PhantomData<*const ()>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        if !self.ld.is_null() {
            unsafe { (self.api.ldap_destroy)(self.ld) };
        }
    }
}

/// The library's words for a result code.
pub fn error_string(code: c_int) -> Vec<u8> {
    api().and_then(|api| unsafe { text((api.ldap_err2string)(code)) }).unwrap_or_default()
}

pub fn is_url(url: &[u8]) -> bool {
    api().is_some_and(|api| unsafe { (api.ldap_is_ldap_url)(c_string(url).as_ptr()) != 0 })
}

/// The parts of a name, or nothing when it is not one.
pub fn explode_dn(dn: &[u8], values_only: c_int) -> Option<Vec<Vec<u8>>> {
    let api = api()?;
    let list = unsafe { (api.ldap_explode_dn)(c_string(dn).as_ptr(), values_only) };
    if list.is_null() {
        return None;
    }
    // The library ends the list with a null.
    Some(unsafe { take_list(api, list) })
}

/// # Safety
/// `list` is a list of the library's strings that ends with a null.
unsafe fn take_list(api: &Api, list: *mut *mut c_char) -> Vec<Vec<u8>> {
    let mut all = Vec::new();
    if list.is_null() {
        return all;
    }
    unsafe {
        let mut at = list;
        while let Some(item) = text(*at) {
            all.push(item);
            at = at.add(1);
        }
        (api.ldap_memvfree)(list.cast());
    }
    all
}

/// # Safety
/// `value` is null or a string the library allocated.
unsafe fn take_text(api: &Api, value: *mut c_char) -> Option<Vec<u8>> {
    let copy = unsafe { text(value) };
    if !value.is_null() {
        unsafe { (api.ldap_memfree)(value.cast()) };
    }
    copy
}

/// # Safety
/// `value` is null or a `berval` the library allocated, with its bytes.
unsafe fn take_berval(api: &Api, value: *mut BerVal) -> Option<Vec<u8>> {
    if value.is_null() {
        return None;
    }
    unsafe {
        let copy = bytes(&*value);
        (api.ldap_memfree)((*value).val.cast());
        (api.ldap_memfree)(value.cast());
        Some(copy)
    }
}

pub fn user_friendly_name(dn: &[u8]) -> Option<Vec<u8>> {
    let api = api()?;
    unsafe { take_text(api, (api.ldap_dn2ufn)(c_string(dn).as_ptr())) }
}

/// Makes the next TLS context anew, from the settings of the process.
const OPT_X_TLS_NEWCTX: c_int = 0x600f;
const OPT_PROTOCOL_VERSION: c_int = 0x11;
/// The settings of TLS that name files and ciphers.
const TLS_TEXT_OPTIONS: [c_int; 9] = [0x6003, 0x6002, 0x6004, 0x6008, 0x6005, 0x6009, 0x6010, 0x600e, 0x6012];
/// The lowest and highest protocol of TLS.
const TLS_NUMBER_OPTIONS: [c_int; 2] = [0x6007, 0x601b];

impl Connection {
    /// A session for the URL, or for the configured server. Nothing is sent
    /// until the first request.
    pub fn open(url: Option<&[u8]>) -> Result<Connection, c_int> {
        let api = api().ok_or(OTHER)?;
        let url = url.map(c_string);
        let mut ld = ptr::null_mut();
        let code = unsafe { (api.ldap_initialize)(&mut ld, url.as_ref().map_or(ptr::null(), |u| u.as_ptr())) };
        if code != SUCCESS || ld.is_null() {
            return Err(code);
        }
        Ok(Connection { api, ld, _thread: PhantomData })
    }

    /// The settings of no session in particular.
    pub fn global() -> Option<Connection> {
        Some(Connection { api: api()?, ld: ptr::null_mut(), _thread: PhantomData })
    }

    pub fn get_int(&self, option: c_int) -> Option<c_int> {
        let mut value: c_int = 0;
        let code = unsafe { (self.api.ldap_get_option)(self.ld, option, (&raw mut value).cast()) };
        (code == SUCCESS).then_some(value)
    }

    /// For the options whose value is an `int`.
    pub fn set_int(&self, option: c_int, value: c_int) -> bool {
        unsafe { (self.api.ldap_set_option)(self.ld, option, (&raw const value).cast()) == SUCCESS }
    }

    /// For the options that are on or off.
    pub fn set_switch(&self, option: c_int, on: bool) -> bool {
        // Any pointer but null stands for on.
        static ON: u8 = 1;
        let value = if on { (&raw const ON).cast() } else { ptr::null() };
        unsafe { (self.api.ldap_set_option)(self.ld, option, value) == SUCCESS }
    }

    /// The whole seconds of a time option, when it is set.
    pub fn get_seconds(&self, option: c_int) -> Option<i64> {
        let mut value: *mut TimeVal = ptr::null_mut();
        let code = unsafe { (self.api.ldap_get_option)(self.ld, option, (&raw mut value).cast()) };
        if value.is_null() {
            return None;
        }
        // The library allocates the time it hands out.
        let seconds = unsafe { (*value).seconds };
        unsafe { (self.api.ldap_memfree)(value.cast()) };
        (code == SUCCESS).then_some(seconds.into())
    }

    pub fn set_seconds(&self, option: c_int, seconds: i64) -> bool {
        let value = TimeVal { seconds: seconds as c_long, microseconds: 0 };
        unsafe { (self.api.ldap_set_option)(self.ld, option, (&raw const value).cast()) == SUCCESS }
    }

    /// For the options whose value is a string.
    pub fn get_text(&self, option: c_int) -> Option<Vec<u8>> {
        let mut value: *mut c_char = ptr::null_mut();
        let code = unsafe { (self.api.ldap_get_option)(self.ld, option, (&raw mut value).cast()) };
        let copy = unsafe { take_text(self.api, value) };
        copy.filter(|_| code == SUCCESS)
    }

    pub fn set_text(&self, option: c_int, value: &[u8]) -> bool {
        let value = c_string(value);
        unsafe { (self.api.ldap_set_option)(self.ld, option, value.as_ptr().cast()) == SUCCESS }
    }

    pub fn get_controls(&self, option: c_int) -> Option<Vec<Control>> {
        let mut list: Controls = ptr::null_mut();
        let code = unsafe { (self.api.ldap_get_option)(self.ld, option, (&raw mut list).cast()) };
        if list.is_null() {
            return None;
        }
        let controls = unsafe { control::take(self.api, list) };
        (code == SUCCESS).then_some(controls)
    }

    pub fn set_controls(&self, option: c_int, controls: &[Control]) -> bool {
        control::lend(Some(controls), |list| unsafe {
            (self.api.ldap_set_option)(self.ld, option, list.cast()) == SUCCESS
        })
    }

    /// A simple bind that waits for the answer.
    pub fn bind(&self, dn: Option<&[u8]>, password: Option<&[u8]>) -> c_int {
        let dn = dn.map(c_string);
        let mut secret = berval(password);
        let dn = dn.as_ref().map_or(ptr::null(), |d| d.as_ptr());
        unsafe {
            (self.api.ldap_sasl_bind_s)(
                self.ld,
                dn,
                ptr::null(),
                &mut secret,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        }
    }

    /// Sends a simple bind and says the number of the request.
    pub fn start_bind(
        &self,
        dn: Option<&[u8]>,
        password: Option<&[u8]>,
        controls: Option<&[Control]>,
    ) -> Result<c_int, c_int> {
        let dn = dn.map(c_string);
        let mut secret = berval(password);
        let dn = dn.as_ref().map_or(ptr::null(), |d| d.as_ptr());
        self.started(controls, |list, id| unsafe {
            (self.api.ldap_sasl_bind)(self.ld, dn, ptr::null(), &mut secret, list, ptr::null_mut(), id)
        })
    }

    pub fn sasl_bind(&self, sasl: &Sasl<'_>) -> c_int {
        let dn = sasl.dn.map(c_string);
        let given = |value: Option<&[u8]>, option| value.map(c_string).or_else(|| self.get_text(option).map(|v| c_string(&v)));
        let mechanism = given(sasl.mechanism, OPT_X_SASL_MECH);
        let answers = Answers {
            realm: given(sasl.realm, OPT_X_SASL_REALM),
            authentication_id: given(sasl.authentication_id, OPT_X_SASL_AUTHCID),
            password: sasl.password.map(c_string),
            authorization_id: given(sasl.authorization_id, OPT_X_SASL_AUTHZID),
        };
        if let Some(properties) = sasl.properties {
            self.set_text(OPT_X_SASL_SECPROPS, properties);
        }
        unsafe {
            (self.api.ldap_sasl_interactive_bind_s)(
                self.ld,
                dn.as_ref().map_or(ptr::null(), |d| d.as_ptr()),
                mechanism.as_ref().map_or(ptr::null(), |m| m.as_ptr()),
                ptr::null_mut(),
                ptr::null_mut(),
                SASL_QUIET,
                interact,
                (&raw const answers).cast_mut().cast(),
            )
        }
    }

    /// Sends a request that `send` makes with the controls, and gives the
    /// number it was told.
    fn started(
        &self,
        controls: Option<&[Control]>,
        send: impl FnOnce(Controls, *mut c_int) -> c_int,
    ) -> Result<c_int, c_int> {
        let mut id = 0;
        let code = control::lend(controls, |list| send(list, &mut id));
        if code == SUCCESS { Ok(id) } else { Err(code) }
    }

    /// Waits for the whole answer to a request, or to any when `id` is -1.
    pub fn result(&self, id: c_int) -> Option<Rc<Message>> {
        let mut message = ptr::null_mut();
        let kind = unsafe { (self.api.ldap_result)(self.ld, id, 1, ptr::null_mut(), &mut message) };
        let message = (!message.is_null()).then(|| Rc::new(Message { api: self.api, ptr: message }));
        message.filter(|_| kind != -1)
    }

    fn with_search<R>(search: &Search<'_>, call: impl FnOnce(ffi::Text, ffi::Text, *mut *mut c_char) -> R) -> R {
        let base = c_string(search.base);
        let filter = c_string(search.filter);
        let names: Vec<CString> = search.attributes.unwrap_or_default().iter().map(|a| c_string(a)).collect();
        let mut list: Vec<*mut c_char> = names.iter().map(|n| n.as_ptr().cast_mut()).collect();
        list.push(ptr::null_mut());
        let list = if search.attributes.is_some() { list.as_mut_ptr() } else { ptr::null_mut() };
        call(base.as_ptr(), filter.as_ptr(), list)
    }

    /// A search that waits: the result code and whatever came.
    pub fn search(&self, search: &Search<'_>, controls: Option<&[Control]>) -> (c_int, Option<Rc<Message>>) {
        let mut message = ptr::null_mut();
        let code = Self::with_search(search, |base, filter, attributes| {
            control::lend(controls, |list| unsafe {
                (self.api.ldap_search_ext_s)(
                    self.ld,
                    base,
                    search.scope,
                    filter,
                    attributes,
                    search.attributes_only.into(),
                    list,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    search.sizelimit,
                    &mut message,
                )
            })
        });
        (code, (!message.is_null()).then(|| Rc::new(Message { api: self.api, ptr: message })))
    }

    pub fn start_search(&self, search: &Search<'_>, controls: Option<&[Control]>) -> Result<c_int, c_int> {
        Self::with_search(search, |base, filter, attributes| {
            self.started(controls, |list, id| unsafe {
                (self.api.ldap_search_ext)(
                    self.ld,
                    base,
                    search.scope,
                    filter,
                    attributes,
                    search.attributes_only.into(),
                    list,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    search.sizelimit,
                    id,
                )
            })
        })
    }

    fn with_changes<R>(changes: &[Change], call: impl FnOnce(*mut *mut LdapMod) -> R) -> R {
        let names: Vec<CString> = changes.iter().map(|c| c_string(&c.attribute)).collect();
        let mut values: Vec<Option<Vec<BerVal>>> = changes
            .iter()
            .map(|c| c.values.as_ref().map(|all| all.iter().map(|v| berval(Some(v))).collect()))
            .collect();
        let mut lists: Vec<Option<Vec<*mut BerVal>>> = values
            .iter_mut()
            .map(|all| {
                all.as_mut().map(|all| {
                    all.iter_mut().map(|v| v as *mut BerVal).chain([ptr::null_mut()]).collect()
                })
            })
            .collect();
        let mut mods: Vec<LdapMod> = changes
            .iter()
            .zip(&names)
            .zip(&mut lists)
            .map(|((change, name), list)| LdapMod {
                op: change.operation | MOD_BVALUES,
                attribute: name.as_ptr().cast_mut(),
                values: list.as_mut().map_or(ptr::null_mut(), |l| l.as_mut_ptr()),
            })
            .collect();
        let mut all: Vec<*mut LdapMod> = mods.iter_mut().map(|m| m as *mut LdapMod).collect();
        all.push(ptr::null_mut());
        call(all.as_mut_ptr())
    }

    /// Adds an entry (`new`) or modifies one, and waits.
    pub fn write(&self, new: bool, dn: &[u8], changes: &[Change], controls: Option<&[Control]>) -> c_int {
        let dn = c_string(dn);
        let call = if new { self.api.ldap_add_ext_s } else { self.api.ldap_modify_ext_s };
        Self::with_changes(changes, |mods| {
            control::lend(controls, |list| unsafe { call(self.ld, dn.as_ptr(), mods, list, ptr::null_mut()) })
        })
    }

    pub fn start_write(
        &self,
        new: bool,
        dn: &[u8],
        changes: &[Change],
        controls: Option<&[Control]>,
    ) -> Result<c_int, c_int> {
        let dn = c_string(dn);
        let call = if new { self.api.ldap_add_ext } else { self.api.ldap_modify_ext };
        Self::with_changes(changes, |mods| {
            self.started(controls, |list, id| unsafe { call(self.ld, dn.as_ptr(), mods, list, ptr::null_mut(), id) })
        })
    }

    pub fn delete(&self, dn: &[u8], controls: Option<&[Control]>) -> c_int {
        let dn = c_string(dn);
        control::lend(controls, |list| unsafe {
            (self.api.ldap_delete_ext_s)(self.ld, dn.as_ptr(), list, ptr::null_mut())
        })
    }

    pub fn start_delete(&self, dn: &[u8], controls: Option<&[Control]>) -> Result<c_int, c_int> {
        let dn = c_string(dn);
        self.started(controls, |list, id| unsafe {
            (self.api.ldap_delete_ext)(self.ld, dn.as_ptr(), list, ptr::null_mut(), id)
        })
    }

    pub fn compare(&self, dn: &[u8], attribute: &[u8], value: &[u8], controls: Option<&[Control]>) -> c_int {
        let (dn, attribute) = (c_string(dn), c_string(attribute));
        let mut value = berval(Some(value));
        control::lend(controls, |list| unsafe {
            (self.api.ldap_compare_ext_s)(self.ld, dn.as_ptr(), attribute.as_ptr(), &mut value, list, ptr::null_mut())
        })
    }

    pub fn rename(
        &self,
        dn: &[u8],
        rdn: &[u8],
        parent: Option<&[u8]>,
        delete_old: bool,
        controls: Option<&[Control]>,
    ) -> c_int {
        let (dn, rdn, parent) = (c_string(dn), c_string(rdn), parent.map(c_string));
        let parent = parent.as_ref().map_or(ptr::null(), |p| p.as_ptr());
        control::lend(controls, |list| unsafe {
            (self.api.ldap_rename_s)(self.ld, dn.as_ptr(), rdn.as_ptr(), parent, delete_old.into(), list, ptr::null_mut())
        })
    }

    pub fn start_rename(
        &self,
        dn: &[u8],
        rdn: &[u8],
        parent: Option<&[u8]>,
        delete_old: bool,
        controls: Option<&[Control]>,
    ) -> Result<c_int, c_int> {
        let (dn, rdn, parent) = (c_string(dn), c_string(rdn), parent.map(c_string));
        let parent = parent.as_ref().map_or(ptr::null(), |p| p.as_ptr());
        self.started(controls, |list, id| unsafe {
            (self.api.ldap_rename)(
                self.ld,
                dn.as_ptr(),
                rdn.as_ptr(),
                parent,
                delete_old.into(),
                list,
                ptr::null_mut(),
                id,
            )
        })
    }

    pub fn count_entries(&self, message: &Message) -> c_int {
        unsafe { (self.api.ldap_count_entries)(self.ld, message.ptr) }
    }

    pub fn count_references(&self, message: &Message) -> c_int {
        unsafe { (self.api.ldap_count_references)(self.ld, message.ptr) }
    }

    fn entry(message: &Rc<Message>, ptr: Msg) -> Option<Entry> {
        (!ptr.is_null()).then(|| Entry { message: message.clone(), ptr })
    }

    pub fn first_entry(&self, message: &Rc<Message>) -> Option<Entry> {
        Self::entry(message, unsafe { (self.api.ldap_first_entry)(self.ld, message.ptr) })
    }

    pub fn next_entry(&self, entry: &Entry) -> Option<Entry> {
        Self::entry(&entry.message, unsafe { (self.api.ldap_next_entry)(self.ld, entry.ptr) })
    }

    pub fn first_reference(&self, message: &Rc<Message>) -> Option<Entry> {
        Self::entry(message, unsafe { (self.api.ldap_first_reference)(self.ld, message.ptr) })
    }

    pub fn next_reference(&self, entry: &Entry) -> Option<Entry> {
        Self::entry(&entry.message, unsafe { (self.api.ldap_next_reference)(self.ld, entry.ptr) })
    }

    /// The name of the first attribute, and where the walk goes on from.
    pub fn first_attribute(&self, entry: &Entry) -> (Option<Vec<u8>>, Cursor) {
        let mut ber = ptr::null_mut();
        let name = unsafe { (self.api.ldap_first_attribute)(self.ld, entry.ptr, &mut ber) };
        (unsafe { take_text(self.api, name) }, Cursor { api: self.api, ber })
    }

    pub fn next_attribute(&self, entry: &Entry, cursor: &mut Cursor) -> Option<Vec<u8>> {
        if cursor.ber.is_null() {
            return None;
        }
        let name = unsafe { (self.api.ldap_next_attribute)(self.ld, entry.ptr, cursor.ber) };
        unsafe { take_text(self.api, name) }
    }

    pub fn values(&self, entry: &Entry, attribute: &[u8]) -> Option<Vec<Vec<u8>>> {
        let attribute = c_string(attribute);
        let list = unsafe { (self.api.ldap_get_values_len)(self.ld, entry.ptr, attribute.as_ptr()) };
        if list.is_null() {
            return None;
        }
        let mut values = Vec::new();
        // The library ends the list with a null.
        unsafe {
            let mut at = list;
            while !(*at).is_null() {
                values.push(bytes(&**at));
                at = at.add(1);
            }
            (self.api.ldap_value_free_len)(list);
        }
        Some(values)
    }

    pub fn dn(&self, entry: &Entry) -> Option<Vec<u8>> {
        unsafe { take_text(self.api, (self.api.ldap_get_dn)(self.ld, entry.ptr)) }
    }

    pub fn parse_result(&self, message: &Message) -> Result<Outcome, c_int> {
        let mut code = 0;
        let (mut matched, mut said) = (ptr::null_mut(), ptr::null_mut());
        let mut referrals = ptr::null_mut();
        let mut controls = ptr::null_mut();
        let parsed = unsafe {
            (self.api.ldap_parse_result)(
                self.ld,
                message.ptr,
                &mut code,
                &mut matched,
                &mut said,
                &mut referrals,
                &mut controls,
                0,
            )
        };
        if parsed != SUCCESS {
            return Err(parsed);
        }
        // What the library hands out is the caller's to free.
        unsafe {
            Ok(Outcome {
                code,
                matched: take_text(self.api, matched),
                message: take_text(self.api, said),
                referrals: take_list(self.api, referrals),
                controls: control::take(self.api, controls),
            })
        }
    }

    /// The OID and the data of an extended operation's answer.
    #[allow(clippy::type_complexity)]
    pub fn parse_extended_result(&self, message: &Message) -> Result<(Option<Vec<u8>>, Option<Vec<u8>>), c_int> {
        let mut oid = ptr::null_mut();
        let mut data = ptr::null_mut();
        let code = unsafe { (self.api.ldap_parse_extended_result)(self.ld, message.ptr, &mut oid, &mut data, 0) };
        if code != SUCCESS {
            return Err(code);
        }
        unsafe { Ok((take_text(self.api, oid), take_berval(self.api, data))) }
    }

    pub fn parse_reference(&self, entry: &Entry) -> Option<Vec<Vec<u8>>> {
        let mut referrals = ptr::null_mut();
        let code = unsafe {
            (self.api.ldap_parse_reference)(self.ld, entry.ptr, &mut referrals, ptr::null_mut(), 0)
        };
        (code == SUCCESS).then(|| unsafe { take_list(self.api, referrals) })
    }

    /// Has referrals ask the handler of [`with_rebind`], or no one.
    pub fn set_rebind(&self, ask: bool) {
        let proc: Option<ffi::RebindProc> = if ask { Some(rebind) } else { None };
        unsafe { (self.api.ldap_set_rebind_proc)(self.ld, proc, ptr::null_mut()) };
    }

    pub fn start_extended(
        &self,
        oid: &[u8],
        data: Option<&[u8]>,
        controls: Option<&[Control]>,
    ) -> Result<c_int, c_int> {
        let oid = c_string(oid);
        let mut given = berval(data);
        let pointer = if data.is_some() { &raw mut given } else { ptr::null_mut() };
        self.started(controls, |list, id| unsafe {
            (self.api.ldap_extended_operation)(self.ld, oid.as_ptr(), pointer, list, ptr::null_mut(), id)
        })
    }

    /// An extended operation that waits: the OID and data of the answer.
    #[allow(clippy::type_complexity)]
    pub fn extended(
        &self,
        oid: &[u8],
        data: Option<&[u8]>,
        controls: Option<&[Control]>,
    ) -> Result<(Option<Vec<u8>>, Option<Vec<u8>>), c_int> {
        let oid = c_string(oid);
        let mut given = berval(data);
        let pointer = if data.is_some() { &raw mut given } else { ptr::null_mut() };
        let mut answered = ptr::null_mut();
        let mut answer = ptr::null_mut();
        let code = control::lend(controls, |list| unsafe {
            (self.api.ldap_extended_operation_s)(
                self.ld,
                oid.as_ptr(),
                pointer,
                list,
                ptr::null_mut(),
                &mut answered,
                &mut answer,
            )
        });
        if code != SUCCESS {
            return Err(code);
        }
        unsafe { Ok((take_text(self.api, answered), take_berval(self.api, answer))) }
    }

    /// Sends a password change (RFC 3062), asking for the password policy
    /// when `policy` is set.
    pub fn start_password(
        &self,
        user: Option<&[u8]>,
        old: Option<&[u8]>,
        new: Option<&[u8]>,
        policy: bool,
    ) -> Result<c_int, c_int> {
        let (mut user, mut old_value, mut new_value) = (berval(user), berval(old), berval(new));
        let old_pointer = if old.is_some() { &raw mut old_value } else { ptr::null_mut() };
        let new_pointer = if new.is_some() { &raw mut new_value } else { ptr::null_mut() };
        let mut list = [ptr::null_mut(); 2];
        if policy {
            unsafe { (self.api.ldap_create_passwordpolicy_control)(self.ld, &mut list[0]) };
        }
        let mut id = 0;
        let code = unsafe {
            (self.api.ldap_passwd)(self.ld, &mut user, old_pointer, new_pointer, list.as_mut_ptr(), ptr::null_mut(), &mut id)
        };
        if !list[0].is_null() {
            unsafe { (self.api.ldap_control_free)(list[0]) };
        }
        if code == SUCCESS { Ok(id) } else { Err(code) }
    }

    /// The password the server made up, if it did.
    pub fn parse_password(&self, message: &Message) -> Result<Vec<u8>, c_int> {
        let mut password = berval(None);
        let code = unsafe { (self.api.ldap_parse_passwd)(self.ld, message.ptr, &mut password) };
        let copy = unsafe { bytes(&password) };
        if !password.val.is_null() {
            unsafe { (self.api.ldap_memfree)(password.val.cast()) };
        }
        if code == SUCCESS { Ok(copy) } else { Err(code) }
    }

    pub fn who_am_i(&self) -> Result<Vec<u8>, c_int> {
        let mut answer = ptr::null_mut();
        let code = unsafe { (self.api.ldap_whoami_s)(self.ld, &mut answer, ptr::null_mut(), ptr::null_mut()) };
        if code != SUCCESS {
            return Err(code);
        }
        Ok(unsafe { take_berval(self.api, answer) }.unwrap_or_default())
    }

    /// Asks for a dynamic entry to live `ttl` seconds; says how long it will.
    pub fn refresh(&self, dn: &[u8], ttl: c_int) -> Result<c_int, c_int> {
        let mut dn = berval(Some(dn));
        let mut granted = 0;
        let code = unsafe {
            (self.api.ldap_refresh_s)(self.ld, &mut dn, ttl, &mut granted, ptr::null_mut(), ptr::null_mut())
        };
        if code == SUCCESS { Ok(granted) } else { Err(code) }
    }

    /// Makes the session's TLS context anew, with the process's settings for
    /// what the session has not set itself.
    fn renew_tls(&self) -> c_int {
        let Some(global) = Connection::global() else {
            return OTHER;
        };
        for option in TLS_TEXT_OPTIONS {
            if self.get_text(option).is_none()
                && let Some(value) = global.get_text(option)
            {
                self.set_text(option, &value);
            }
        }
        for option in TLS_NUMBER_OPTIONS {
            if self.get_int(option).unwrap_or(0) <= 0
                && let Some(value) = global.get_int(option).filter(|&v| v > 0)
            {
                self.set_int(option, value);
            }
        }
        let server: c_int = 0;
        unsafe { (self.api.ldap_set_option)(self.ld, OPT_X_TLS_NEWCTX, (&raw const server).cast()) }
    }

    pub fn start_tls(&self, renew: bool) -> c_int {
        let version: c_int = 3;
        let mut code = unsafe {
            (self.api.ldap_set_option)(self.ld, OPT_PROTOCOL_VERSION, (&raw const version).cast())
        };
        if code == SUCCESS && renew {
            code = self.renew_tls();
        }
        if code == SUCCESS {
            code = unsafe { (self.api.ldap_start_tls_s)(self.ld, ptr::null_mut(), ptr::null_mut()) };
        }
        code
    }
}

/// Has the next connection over TLS build its context from the settings the
/// process has now.
pub fn renew_global_tls() -> bool {
    Connection::global().is_some_and(|global| global.set_int(OPT_X_TLS_NEWCTX, 0))
}
