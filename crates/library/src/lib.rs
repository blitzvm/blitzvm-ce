//! Shared libraries loaded while the program runs, and their symbols.

use std::ffi::{CStr, CString, c_void};

/// An opened library, or what is already loaded into the program. It is never
/// closed: pointers into it may outlive every handle.
#[derive(Clone, Copy)]
pub struct Library(*mut c_void);

// SAFETY: a handle of `dlopen` is good on every thread, and the functions that
// take one are thread-safe.
unsafe impl Send for Library {}
unsafe impl Sync for Library {}

fn last_error() -> String {
    let text = unsafe { libc::dlerror() };
    if text.is_null() {
        return "Unknown reason".to_string();
    }
    unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
}

impl Library {
    /// The symbols of the program and the libraries it has loaded.
    pub fn loaded() -> Library {
        Library(libc::RTLD_DEFAULT)
    }

    pub fn open(name: &[u8]) -> Result<Library, String> {
        let name = CString::new(name).map_err(|_| "Unknown reason".to_string())?;
        let handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_LAZY) };
        if handle.is_null() {
            return Err(last_error());
        }
        Ok(Library(handle))
    }

    /// The address of a symbol.
    pub fn symbol(&self, name: &str) -> Option<usize> {
        let name = CString::new(name).ok()?;
        let address = unsafe { libc::dlsym(self.0, name.as_ptr()) };
        (!address.is_null()).then_some(address as usize)
    }

    /// A symbol as a function pointer of type `T`.
    ///
    /// # Safety
    /// `T` must be the type of what the library exports under this name.
    pub unsafe fn get<T: Copy>(&self, name: &str) -> Option<T> {
        const { assert!(size_of::<T>() == size_of::<*const c_void>()) };
        let address = self.symbol(name)? as *const c_void;
        // SAFETY: `T` is a pointer of the size checked above, and by the
        // caller's word of this symbol's type.
        Some(unsafe { std::mem::transmute_copy(&address) })
    }
}
