//! Spell checking by libenchant-2: brokers, and the dictionaries they give
//! out. Text handed to the library ends at its first NUL.

mod ffi;

use ffi::{Api, api};
use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr::NonNull;
use std::rc::Rc;

/// Whether the library is on this machine.
pub fn available() -> bool {
    api().is_some()
}

/// The library's version, if it is there.
pub fn version() -> Option<Vec<u8>> {
    // SAFETY: the answer is a string of the library's own.
    api().and_then(|api| unsafe { copy((api.get_version)()) })
}

fn text(bytes: &[u8]) -> CString {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    CString::new(&bytes[..end]).unwrap_or_default()
}

/// A copy of a C string, unless there is none.
///
/// # Safety
/// `found` is null or ends in a NUL.
unsafe fn copy(found: *const c_char) -> Option<Vec<u8>> {
    // SAFETY: as the caller promises.
    (!found.is_null()).then(|| unsafe { CStr::from_ptr(found) }.to_bytes().to_vec())
}

/// A provider of dictionaries.
pub struct Provider {
    pub name: Vec<u8>,
    pub description: Vec<u8>,
    pub file: Vec<u8>,
}

/// A dictionary of one language, as its provider describes it.
pub struct Description {
    pub language: Vec<u8>,
    pub provider: Provider,
}

/// # Safety
/// The strings end in a NUL or are null.
unsafe fn provider(name: *const c_char, description: *const c_char, file: *const c_char) -> Provider {
    // SAFETY: as the caller promises.
    unsafe {
        Provider {
            name: copy(name).unwrap_or_default(),
            description: copy(description).unwrap_or_default(),
            file: copy(file).unwrap_or_default(),
        }
    }
}

unsafe extern "C" fn add_provider(name: *const c_char, description: *const c_char, file: *const c_char, list: *mut c_void) {
    // SAFETY: `list` is the vector passed with this function, and the
    // strings are the library's for the length of the call.
    unsafe {
        let list = &mut *list.cast::<Vec<Provider>>();
        list.push(provider(name, description, file));
    }
}

unsafe extern "C" fn add_description(
    language: *const c_char,
    name: *const c_char,
    description: *const c_char,
    file: *const c_char,
    list: *mut c_void,
) {
    // SAFETY: as in `add_provider`.
    unsafe {
        let list = &mut *list.cast::<Vec<Description>>();
        let language = copy(language).unwrap_or_default();
        list.push(Description { language, provider: provider(name, description, file) });
    }
}

/// An `EnchantBroker`, freed when dropped. Its dictionaries share it, so it
/// outlives them.
pub struct Broker {
    api: &'static Api,
    raw: NonNull<c_void>,
}

impl Broker {
    /// `None` if the library is missing or gives no broker.
    pub fn new() -> Option<Broker> {
        let api = api()?;
        // SAFETY: takes nothing.
        let raw = NonNull::new(unsafe { (api.broker_init)() })?;
        Some(Broker { api, raw })
    }

    pub fn error(&self) -> Option<Vec<u8>> {
        // SAFETY: a live broker; the answer is copied at once.
        unsafe { copy((self.api.broker_get_error)(self.raw.as_ptr())) }
    }

    pub fn dictionary_exists(&self, tag: &[u8]) -> bool {
        let tag = text(tag);
        // SAFETY: a live broker and a terminated tag.
        unsafe { (self.api.broker_dict_exists)(self.raw.as_ptr(), tag.as_ptr()) != 0 }
    }

    pub fn set_ordering(&self, tag: &[u8], ordering: &[u8]) {
        let (tag, ordering) = (text(tag), text(ordering));
        // SAFETY: a live broker and terminated strings.
        unsafe { (self.api.broker_set_ordering)(self.raw.as_ptr(), tag.as_ptr(), ordering.as_ptr()) }
    }

    pub fn providers(&self) -> Vec<Provider> {
        let mut list: Vec<Provider> = Vec::new();
        // SAFETY: the callback gets the vector, which lives during the call.
        unsafe { (self.api.broker_describe)(self.raw.as_ptr(), add_provider, (&raw mut list).cast()) }
        list
    }

    pub fn dictionaries(&self) -> Vec<Description> {
        let mut list: Vec<Description> = Vec::new();
        // SAFETY: as in `providers`.
        unsafe { (self.api.broker_list_dicts)(self.raw.as_ptr(), add_description, (&raw mut list).cast()) }
        list
    }

    /// The dictionary of a language.
    pub fn dictionary(self: &Rc<Self>, tag: &[u8]) -> Option<Dictionary> {
        let tag = text(tag);
        // SAFETY: a live broker and a terminated tag.
        let raw = unsafe { (self.api.broker_request_dict)(self.raw.as_ptr(), tag.as_ptr()) };
        NonNull::new(raw).map(|raw| Dictionary { broker: self.clone(), raw })
    }

    /// The dictionary made of a personal word list, one word a line.
    pub fn word_list(self: &Rc<Self>, file: &[u8]) -> Option<Dictionary> {
        let file = text(file);
        // SAFETY: a live broker and a terminated file name.
        let raw = unsafe { (self.api.broker_request_pwl_dict)(self.raw.as_ptr(), file.as_ptr()) };
        NonNull::new(raw).map(|raw| Dictionary { broker: self.clone(), raw })
    }
}

impl Drop for Broker {
    fn drop(&mut self) {
        // SAFETY: the last holder; every dictionary has been given back.
        unsafe { (self.api.broker_free)(self.raw.as_ptr()) }
    }
}

/// An `EnchantDict`, given back to its broker when dropped.
pub struct Dictionary {
    broker: Rc<Broker>,
    raw: NonNull<c_void>,
}

impl Dictionary {
    /// A word, as the functions below pass it: terminated, with its length.
    fn word<T>(&self, word: &[u8], call: impl FnOnce(&Api, *mut c_void, *const c_char, isize) -> T) -> T {
        let word = text(word);
        call(self.broker.api, self.raw.as_ptr(), word.as_ptr(), word.as_bytes().len() as isize)
    }

    /// 0 for a word spelled rightly, more for a wrong one, less on an error.
    pub fn check(&self, word: &[u8]) -> i32 {
        // SAFETY: a live dictionary and a word of the given length.
        self.word(word, |api, dict, word, length| unsafe { (api.dict_check)(dict, word, length) })
    }

    pub fn suggest(&self, word: &[u8]) -> Vec<Vec<u8>> {
        self.word(word, |api, dict, word, length| {
            let mut count = 0;
            // SAFETY: as in `check`. The list holds `count` strings and is
            // freed once they are copied.
            unsafe {
                let list = (api.dict_suggest)(dict, word, length, &mut count);
                if list.is_null() {
                    return Vec::new();
                }
                let found = (0..count).filter_map(|i| copy(*list.add(i))).collect();
                (api.dict_free_string_list)(dict, list);
                found
            }
        })
    }

    /// Adds a word to the personal word list.
    pub fn add(&self, word: &[u8]) {
        // SAFETY: as in `check`.
        self.word(word, |api, dict, word, length| unsafe { (api.dict_add)(dict, word, length) })
    }

    pub fn remove(&self, word: &[u8]) {
        // SAFETY: as in `check`.
        self.word(word, |api, dict, word, length| unsafe { (api.dict_remove)(dict, word, length) })
    }

    pub fn add_to_session(&self, word: &[u8]) {
        // SAFETY: as in `check`.
        self.word(word, |api, dict, word, length| unsafe { (api.dict_add_to_session)(dict, word, length) })
    }

    pub fn remove_from_session(&self, word: &[u8]) {
        // SAFETY: as in `check`.
        self.word(word, |api, dict, word, length| unsafe { (api.dict_remove_from_session)(dict, word, length) })
    }

    pub fn is_added(&self, word: &[u8]) -> bool {
        // SAFETY: as in `check`.
        self.word(word, |api, dict, word, length| unsafe { (api.dict_is_added)(dict, word, length) != 0 })
    }

    pub fn store_replacement(&self, misspelled: &[u8], correct: &[u8]) {
        let correct = text(correct);
        let correct_length = correct.as_bytes().len() as isize;
        self.word(misspelled, |api, dict, word, length| {
            // SAFETY: two words of the given lengths.
            unsafe { (api.dict_store_replacement)(dict, word, length, correct.as_ptr(), correct_length) }
        })
    }

    pub fn error(&self) -> Option<Vec<u8>> {
        // SAFETY: a live dictionary; the answer is copied at once.
        unsafe { copy((self.broker.api.dict_get_error)(self.raw.as_ptr())) }
    }

    pub fn describe(&self) -> Option<Description> {
        let mut list: Vec<Description> = Vec::new();
        // SAFETY: the callback gets the vector, which lives during the call.
        unsafe { (self.broker.api.dict_describe)(self.raw.as_ptr(), add_description, (&raw mut list).cast()) }
        list.pop()
    }
}

impl Drop for Dictionary {
    fn drop(&mut self) {
        // SAFETY: the broker that gave it out is alive, and this is the one
        // time this handle is given back.
        unsafe { (self.broker.api.broker_free_dict)(self.broker.raw.as_ptr(), self.raw.as_ptr()) }
    }
}
