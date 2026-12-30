//! The parts of enchant.h that are used, looked up in the library as the
//! program runs.

use blitz_library::Library;
use std::ffi::{c_char, c_int, c_void};
use std::sync::OnceLock;

/// `EnchantBrokerDescribeFn`: a provider's name, description and file.
pub type ProviderCallback = unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, *mut c_void);
/// `EnchantDictDescribeFn`: a language tag and the provider's three strings.
pub type DictCallback = unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, *const c_char, *mut c_void);

macro_rules! functions {
    ($($name:ident: $type:ty,)*) => {
        pub struct Api {
            $(pub $name: $type,)*
            /// Keeps the functions above mapped.
            _library: Library,
        }

        fn open() -> Option<Api> {
            // SAFETY: opening libenchant runs only its own initialisers, and
            // each name is declared as enchant.h declares it.
            unsafe {
                let library = Library::open(b"libenchant-2.so.2").ok()?;
                $(let $name = library.get::<$type>(concat!("enchant_", stringify!($name)))?;)*
                Some(Api { $($name,)* _library: library })
            }
        }
    };
}

functions! {
    broker_init: unsafe extern "C" fn() -> *mut c_void,
    broker_free: unsafe extern "C" fn(*mut c_void),
    broker_get_error: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    broker_request_dict: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    broker_request_pwl_dict: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    broker_free_dict: unsafe extern "C" fn(*mut c_void, *mut c_void),
    broker_dict_exists: unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    broker_set_ordering: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char),
    broker_describe: unsafe extern "C" fn(*mut c_void, ProviderCallback, *mut c_void),
    broker_list_dicts: unsafe extern "C" fn(*mut c_void, DictCallback, *mut c_void),
    dict_check: unsafe extern "C" fn(*mut c_void, *const c_char, isize) -> c_int,
    dict_suggest: unsafe extern "C" fn(*mut c_void, *const c_char, isize, *mut usize) -> *mut *mut c_char,
    dict_free_string_list: unsafe extern "C" fn(*mut c_void, *mut *mut c_char),
    dict_add: unsafe extern "C" fn(*mut c_void, *const c_char, isize),
    dict_remove: unsafe extern "C" fn(*mut c_void, *const c_char, isize),
    dict_add_to_session: unsafe extern "C" fn(*mut c_void, *const c_char, isize),
    dict_remove_from_session: unsafe extern "C" fn(*mut c_void, *const c_char, isize),
    dict_is_added: unsafe extern "C" fn(*mut c_void, *const c_char, isize) -> c_int,
    dict_store_replacement: unsafe extern "C" fn(*mut c_void, *const c_char, isize, *const c_char, isize),
    dict_get_error: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    dict_describe: unsafe extern "C" fn(*mut c_void, DictCallback, *mut c_void),
    get_version: unsafe extern "C" fn() -> *const c_char,
}

/// The library, or `None` on a machine without it. It is opened once.
pub fn api() -> Option<&'static Api> {
    static API: OnceLock<Option<Api>> = OnceLock::new();
    API.get_or_init(open).as_ref()
}
