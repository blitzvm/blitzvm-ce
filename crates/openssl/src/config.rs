//! OpenSSL configuration files, as requests and certificate signing read them.

use crate::mem::{Bio, check, positive};
use foreign_types::ForeignType;
use openssl::error::ErrorStack;
use openssl::x509::{X509, X509Req};
use std::ffi::{CStr, CString, c_char, c_int, c_long, c_void};
use std::path::Path;
use std::ptr;

#[repr(C)]
struct Value {
    section: *const c_char,
    name: *const c_char,
    value: *const c_char,
}

unsafe extern "C" {
    fn NCONF_new_ex(context: *mut c_void, method: *const c_void) -> *mut c_void;
    fn NCONF_free(conf: *mut c_void);
    fn NCONF_load_bio(conf: *mut c_void, bio: *mut c_void, error_line: *mut c_long) -> c_int;
    fn NCONF_get_string(conf: *const c_void, group: *const c_char, name: *const c_char) -> *const c_char;
    fn NCONF_get_section(conf: *const c_void, section: *const c_char) -> *mut c_void;
    fn OPENSSL_sk_num(stack: *const c_void) -> c_int;
    fn OPENSSL_sk_value(stack: *const c_void, index: c_int) -> *mut c_void;
    fn X509V3_set_ctx(
        context: *mut c_void,
        issuer: *mut c_void,
        subject: *mut c_void,
        request: *mut c_void,
        list: *mut c_void,
        flags: c_int,
    );
    fn X509V3_set_nconf(context: *mut c_void, conf: *mut c_void);
    fn X509V3_EXT_add_nconf(
        conf: *mut c_void,
        context: *mut c_void,
        section: *const c_char,
        certificate: *mut c_void,
    ) -> c_int;
    fn X509V3_EXT_REQ_add_nconf(
        conf: *mut c_void,
        context: *mut c_void,
        section: *const c_char,
        request: *mut c_void,
    ) -> c_int;
    fn ERR_set_mark() -> c_int;
    fn ERR_pop_to_mark() -> c_int;
}

const X509V3_CTX_TEST: c_int = 1;

/// Room for an `X509V3_CTX`, which is eight words.
type ExtensionContext = [usize; 32];

pub struct Config(*mut c_void);

impl Drop for Config {
    fn drop(&mut self) {
        // SAFETY: owned, freed once.
        unsafe { NCONF_free(self.0) };
    }
}

fn c_text(text: &str) -> CString {
    CString::new(text.split('\0').next().unwrap_or_default()).unwrap_or_default()
}

impl Config {
    /// The configuration of the file; `Ok(None)` if it cannot be read.
    pub fn load(path: &Path) -> Result<Option<Config>, ErrorStack> {
        let Ok(text) = std::fs::read(path) else { return Ok(None) };
        // SAFETY: no context and no method of its own.
        let conf = Config(check(unsafe { NCONF_new_ex(ptr::null_mut(), ptr::null()) })?);
        let bio = Bio::reading(&text)?;
        let mut line = 0;
        // SAFETY: both are alive; the text is read during the call only.
        positive(unsafe { NCONF_load_bio(conf.0, bio.ptr(), &mut line) })?;
        Ok(Some(conf))
    }

    /// A value; `None` is the unnamed section. A missing one leaves no error.
    pub fn string(&self, group: Option<&str>, name: &str) -> Option<String> {
        let group = group.map(c_text);
        let name = c_text(name);
        // SAFETY: the strings are NUL-terminated; the result belongs to the
        // configuration and is copied at once.
        unsafe {
            ERR_set_mark();
            let value = NCONF_get_string(self.0, group.as_ref().map_or(ptr::null(), |g| g.as_ptr()), name.as_ptr());
            let value = (!value.is_null()).then(|| CStr::from_ptr(value).to_string_lossy().into_owned());
            ERR_pop_to_mark();
            value
        }
    }

    /// The names and values of a section.
    pub fn section(&self, section: &str) -> Option<Vec<(String, String)>> {
        let section = c_text(section);
        // SAFETY: the stack and its strings belong to the configuration.
        unsafe {
            let stack = NCONF_get_section(self.0, section.as_ptr());
            if stack.is_null() {
                return None;
            }
            let text = |p: *const c_char| CStr::from_ptr(p).to_string_lossy().into_owned();
            Some(
                (0..OPENSSL_sk_num(stack))
                    .map(|i| {
                        let value = &*OPENSSL_sk_value(stack, i).cast::<Value>();
                        (text(value.name), text(value.value))
                    })
                    .collect(),
            )
        }
    }

    /// Whether the extensions of a section can be made.
    pub fn check_extensions(&self, section: &str) -> Result<(), ErrorStack> {
        let section = c_text(section);
        let mut context: ExtensionContext = [0; 32];
        let context = context.as_mut_ptr().cast::<c_void>();
        // SAFETY: the context is large enough and lives across the calls.
        positive(unsafe {
            X509V3_set_ctx(context, ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), ptr::null_mut(), X509V3_CTX_TEST);
            X509V3_set_nconf(context, self.0);
            X509V3_EXT_add_nconf(self.0, context, section.as_ptr(), ptr::null_mut())
        })
    }

    /// Adds the extensions of a section to a certificate being made from
    /// `request`; without an issuer it signs itself.
    pub fn extend_certificate(
        &self,
        section: &str,
        certificate: &mut X509,
        issuer: Option<&X509>,
        request: &X509Req,
    ) -> Result<(), ErrorStack> {
        let section = c_text(section);
        let mut context: ExtensionContext = [0; 32];
        let context = context.as_mut_ptr().cast::<c_void>();
        let subject = certificate.as_ptr().cast::<c_void>();
        let issuer = issuer.map_or(subject, |issuer| issuer.as_ptr().cast());
        // SAFETY: every object outlives the calls.
        positive(unsafe {
            X509V3_set_ctx(context, issuer, subject, request.as_ptr().cast(), ptr::null_mut(), 0);
            X509V3_set_nconf(context, self.0);
            X509V3_EXT_add_nconf(self.0, context, section.as_ptr(), subject)
        })
    }

    /// Adds the extensions of a section to a request.
    pub fn extend_request(&self, section: &str, request: &mut X509Req) -> Result<(), ErrorStack> {
        let section = c_text(section);
        let mut context: ExtensionContext = [0; 32];
        let context = context.as_mut_ptr().cast::<c_void>();
        let request = request.as_ptr().cast::<c_void>();
        // SAFETY: as above.
        positive(unsafe {
            X509V3_set_ctx(context, ptr::null_mut(), ptr::null_mut(), request, ptr::null_mut(), 0);
            X509V3_set_nconf(context, self.0);
            X509V3_EXT_REQ_add_nconf(self.0, context, section.as_ptr(), request)
        })
    }
}
