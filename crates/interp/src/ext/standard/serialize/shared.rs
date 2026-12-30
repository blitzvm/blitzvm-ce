//! The numbering of values is shared between a call of `serialize` (or
//! `unserialize`) and the calls made by `Serializable` methods inside it, so
//! that `r:` and `R:` can point across them. Every other user method starts a
//! numbering of its own.
//!
//! Follows `ext/standard/var.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use std::cell::RefCell;
use std::rc::Rc;

/// Where the numbering of the running call is offered to a nested call. Kept
/// with the interpreter, one for reading and one for writing.
pub struct Offered<T>(RefCell<Option<Rc<RefCell<T>>>>);

impl<T> Default for Offered<T> {
    fn default() -> Offered<T> {
        Offered(RefCell::new(None))
    }
}

/// Runs `action` (a call of a `Serializable` method) with `data` offered.
pub fn offering<T, R>(slot: &Offered<T>, data: &Rc<RefCell<T>>, action: impl FnOnce() -> R) -> R {
    let old = slot.0.replace(Some(data.clone()));
    let result = action();
    slot.0.replace(old);
    result
}

/// Runs `action` (any other user code) with nothing offered.
pub fn hidden<T, R>(slot: &Offered<T>, action: impl FnOnce() -> R) -> R {
    let old = slot.0.take();
    let result = action();
    slot.0.replace(old);
    result
}

/// The numbering to use: the offered one, or a new one (then `true`).
pub fn current<T: Default>(slot: &Offered<T>) -> (Rc<RefCell<T>>, bool) {
    let offered = slot.0.borrow().clone();
    match offered {
        Some(data) => (data, false),
        None => (Rc::default(), true),
    }
}
