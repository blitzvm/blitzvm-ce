//! Names of errors, algorithms, curves and objects.

use openssl::cipher::CipherRef;
use openssl::nid::Nid;
use foreign_types::ForeignTypeRef;
use std::ffi::{CStr, CString, c_char, c_int, c_ulong, c_void};
use std::ptr;

#[repr(C)]
struct ObjName {
    kind: c_int,
    alias: c_int,
    name: *const c_char,
    data: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct BuiltinCurve {
    nid: c_int,
    comment: *const c_char,
}

type NameVisitor = unsafe extern "C" fn(*const c_char, *mut c_void);

unsafe extern "C" {
    fn ERR_error_string_n(error: c_ulong, buffer: *mut c_char, length: usize);
    fn OBJ_NAME_do_all_sorted(
        kind: c_int,
        visit: unsafe extern "C" fn(*const ObjName, *mut c_void),
        argument: *mut c_void,
    );
    fn EVP_CIPHER_do_all_provided(
        context: *mut c_void,
        visit: unsafe extern "C" fn(*mut c_void, *mut c_void),
        argument: *mut c_void,
    );
    fn EVP_CIPHER_get0_name(cipher: *const c_void) -> *const c_char;
    fn EVP_CIPHER_names_do_all(cipher: *const c_void, visit: NameVisitor, argument: *mut c_void) -> c_int;
    fn EVP_CIPHER_get_mode(cipher: *const c_void) -> c_int;
    fn EVP_CIPHER_get_nid(cipher: *const c_void) -> c_int;
    fn EC_get_builtin_curves(curves: *mut BuiltinCurve, count: usize) -> usize;
    fn OBJ_nid2obj(nid: c_int) -> *const c_void;
    fn OBJ_obj2txt(buffer: *mut c_char, length: c_int, object: *const c_void, no_name: c_int) -> c_int;
    fn OBJ_txt2nid(text: *const c_char) -> c_int;
    fn OBJ_create(oid: *const c_char, short: *const c_char, long: *const c_char) -> c_int;
}

/// The text of an error code, as `openssl_error_string` gives it.
pub fn error_text(code: u64) -> String {
    let mut buffer = [0 as c_char; 256];
    // SAFETY: the function writes a NUL-terminated string within the length.
    unsafe {
        ERR_error_string_n(code as c_ulong, buffer.as_mut_ptr(), buffer.len());
        CStr::from_ptr(buffer.as_ptr()).to_string_lossy().into_owned()
    }
}

/// The names of the digests, sorted, with their aliases if asked for.
pub fn digests(aliases: bool) -> Vec<Vec<u8>> {
    struct Found(bool, Vec<Vec<u8>>);
    unsafe extern "C" fn visit(entry: *const ObjName, argument: *mut c_void) {
        // SAFETY: the library passes a valid entry, and `argument` is the
        // `Found` given below.
        unsafe {
            let found = &mut *argument.cast::<Found>();
            if found.0 || (*entry).alias == 0 {
                found.1.push(CStr::from_ptr((*entry).name).to_bytes().to_vec());
            }
        }
    }
    const OBJ_NAME_TYPE_MD_METH: c_int = 1;
    // Fills the table of legacy names.
    openssl::init();
    let mut found = Found(aliases, Vec::new());
    // SAFETY: `found` outlives the call.
    unsafe { OBJ_NAME_do_all_sorted(OBJ_NAME_TYPE_MD_METH, visit, (&raw mut found).cast()) };
    found.1
}

/// The names of the ciphers of the loaded providers, in lower case and sorted.
pub fn ciphers(aliases: bool) -> Vec<Vec<u8>> {
    struct Found(bool, Vec<Vec<u8>>);
    unsafe extern "C" fn name(name: *const c_char, argument: *mut c_void) {
        // SAFETY: a NUL-terminated name, and the `Found` given below.
        unsafe {
            let found = &mut *argument.cast::<Found>();
            found.1.push(CStr::from_ptr(name).to_bytes().to_ascii_lowercase());
        }
    }
    unsafe extern "C" fn visit(cipher: *mut c_void, argument: *mut c_void) {
        // SAFETY: the library passes a valid cipher, and `argument` is the
        // `Found` given below.
        unsafe {
            if (*argument.cast::<Found>()).0 {
                EVP_CIPHER_names_do_all(cipher, name, argument);
            } else {
                name(EVP_CIPHER_get0_name(cipher), argument);
            }
        }
    }
    openssl::init();
    let mut found = Found(aliases, Vec::new());
    // SAFETY: `found` outlives the call.
    unsafe { EVP_CIPHER_do_all_provided(ptr::null_mut(), visit, (&raw mut found).cast()) };
    found.1.sort();
    found.1
}

/// The mode of a cipher, as the `EVP_CIPH_*_MODE` numbers.
pub fn cipher_mode(cipher: &CipherRef) -> i32 {
    // SAFETY: the cipher is alive.
    unsafe { EVP_CIPHER_get_mode(cipher.as_ptr().cast()) }
}

pub fn cipher_nid(cipher: &CipherRef) -> Nid {
    // SAFETY: the cipher is alive.
    Nid::from_raw(unsafe { EVP_CIPHER_get_nid(cipher.as_ptr().cast()) })
}

/// The names of the built-in elliptic curves.
pub fn curves() -> Vec<&'static str> {
    // SAFETY: the first call only counts; the second writes at most that many.
    let list = unsafe {
        let count = EC_get_builtin_curves(ptr::null_mut(), 0);
        let mut list = vec![BuiltinCurve { nid: 0, comment: ptr::null() }; count];
        EC_get_builtin_curves(list.as_mut_ptr(), count);
        list
    };
    list.iter().filter_map(|curve| Nid::from_raw(curve.nid).short_name().ok()).collect()
}

/// The dotted number of an object identifier.
pub fn oid_text(nid: Nid) -> String {
    let mut buffer = [0 as c_char; 80];
    // SAFETY: the object is static or null, and the text is NUL-terminated
    // within the length.
    unsafe {
        let object = OBJ_nid2obj(nid.as_raw());
        if object.is_null() || OBJ_obj2txt(buffer.as_mut_ptr(), buffer.len() as c_int, object, 1) <= 0 {
            return String::new();
        }
        CStr::from_ptr(buffer.as_ptr()).to_string_lossy().into_owned()
    }
}

/// The number of a name or dotted identifier.
pub fn nid_of(text: &[u8]) -> Option<Nid> {
    let text = CString::new(text).ok()?;
    // SAFETY: a NUL-terminated string.
    let nid = unsafe { OBJ_txt2nid(text.as_ptr()) };
    (nid != 0).then(|| Nid::from_raw(nid))
}

/// Adds an object identifier of a configuration file.
pub fn create_object(oid: &str, name: &str) -> bool {
    let (Ok(oid), Ok(name)) = (CString::new(oid), CString::new(name)) else {
        return false;
    };
    // SAFETY: NUL-terminated strings, which the library copies.
    unsafe { OBJ_create(oid.as_ptr(), name.as_ptr(), name.as_ptr()) != 0 }
}
