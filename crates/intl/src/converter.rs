//! `ucnv`: converters between encodings and UTF-16.

use crate::{ffi, with_status, Status, ZERO_ERROR};
use std::ffi::{c_char, c_int, c_void, CStr};

pub struct Converter(*mut c_void);

impl Drop for Converter {
    fn drop(&mut self) {
        // SAFETY: owned by this value alone.
        unsafe { ffi::ucnv_close(self.0) };
    }
}

/// Where a callback writes what takes the place of the input.
pub struct Output<'a, T> {
    target: &'a mut *mut T,
    limit: *const T,
}

impl<T: Copy> Output<'_, T> {
    pub fn room(&self) -> usize {
        // SAFETY: both point into ICU's buffer, the target not past its end.
        unsafe { self.limit.offset_from(*self.target) }.max(0) as usize
    }

    /// Appends the items; `false`, writing none, if there is no room.
    pub fn push(&mut self, items: &[T]) -> bool {
        if items.len() > self.room() {
            return false;
        }
        // SAFETY: just checked.
        unsafe {
            std::ptr::copy_nonoverlapping(items.as_ptr(), *self.target, items.len());
            *self.target = self.target.add(items.len());
        }
        true
    }
}

/// What is asked about input that cannot be converted, and told of a reset.
pub trait Callbacks {
    /// For input that is not of the source encoding: the reason, the input
    /// still unread and the bytes at fault.
    fn to_unicode(&mut self, reason: i32, source: &[u8], units: &[u8], out: Output<u16>, status: &mut Status);

    /// For characters the destination does not have: the reason, the units at
    /// fault and their code point.
    fn from_unicode(&mut self, reason: i32, units: &[u16], code: i32, out: Output<u8>, status: &mut Status);
}

type Context<'a> = &'a mut dyn Callbacks;

/// # Safety
/// `items` is null or has `length` of them.
unsafe fn borrowed<'a, T>(items: *const T, length: usize) -> &'a [T] {
    if items.is_null() {
        return &[];
    }
    // SAFETY: the caller's.
    unsafe { std::slice::from_raw_parts(items, length) }
}

unsafe extern "C" fn to_unicode(
    context: *const c_void,
    args: *mut ffi::ToUnicodeArgs,
    units: *const u8,
    length: i32,
    reason: c_int,
    status: *mut c_int,
) {
    // SAFETY: `context` is the one `with_callbacks` set, and ICU's arguments
    // describe its buffers.
    unsafe {
        let callbacks = &mut *context.cast::<Context>().cast_mut();
        let args = &mut *args;
        let unread = if args.source.is_null() { 0 } else { args.source_limit.offset_from(args.source) };
        let out = Output { target: &mut args.target, limit: args.target_limit };
        let source = borrowed(args.source, unread.max(0) as usize);
        callbacks.to_unicode(reason, source, borrowed(units, length.max(0) as usize), out, &mut *status);
    }
}

unsafe extern "C" fn from_unicode(
    context: *const c_void,
    args: *mut ffi::FromUnicodeArgs,
    units: *const u16,
    length: i32,
    code: i32,
    reason: c_int,
    status: *mut c_int,
) {
    // SAFETY: as above.
    unsafe {
        let callbacks = &mut *context.cast::<Context>().cast_mut();
        let args = &mut *args;
        let out = Output { target: &mut args.target, limit: args.target_limit };
        callbacks.from_unicode(reason, borrowed(units, length.max(0) as usize), code, out, &mut *status);
    }
}

impl Converter {
    /// The status may be a warning about the name.
    pub fn open(name: &CStr) -> (Option<Converter>, Status) {
        // SAFETY: a terminated name; the value made closes it.
        let (converter, status) = with_status(|status| unsafe { ffi::ucnv_open(name.as_ptr(), status) });
        let converter = (!converter.is_null()).then(|| Converter(converter));
        (converter.filter(|_| status <= ZERO_ERROR), status)
    }

    pub fn duplicate(&self) -> Option<Converter> {
        // SAFETY: a live converter.
        let (copy, status) = with_status(|status| unsafe { ffi::ucnv_clone(self.0, status) });
        let copy = (!copy.is_null()).then(|| Converter(copy));
        copy.filter(|_| status <= ZERO_ERROR)
    }

    pub fn name(&self) -> Result<Vec<u8>, Status> {
        // SAFETY: a live converter.
        let (name, status) = with_status(|status| unsafe { ffi::ucnv_getName(self.0, status) });
        if status > ZERO_ERROR || name.is_null() {
            return Err(status);
        }
        // SAFETY: a string ICU keeps.
        Ok(unsafe { CStr::from_ptr(name) }.to_bytes().to_vec())
    }

    pub fn kind(&self) -> i32 {
        // SAFETY: as above.
        unsafe { ffi::ucnv_getType(self.0) }
    }

    /// What stands for a character the encoding does not have.
    pub fn set_substitute(&self, chars: &[u8]) -> Result<(), Status> {
        let Ok(length) = i8::try_from(chars.len()) else {
            return Err(crate::ILLEGAL_ARGUMENT_ERROR);
        };
        // SAFETY: the bytes with their length.
        let ((), status) =
            with_status(|status| unsafe { ffi::ucnv_setSubstChars(self.0, chars.as_ptr(), length, status) });
        if status > ZERO_ERROR { Err(status) } else { Ok(()) }
    }

    pub fn substitute(&self) -> Result<Vec<u8>, Status> {
        let mut chars = [0u8; 127];
        let mut length = chars.len() as i8;
        // SAFETY: a buffer of the length told.
        let ((), status) = with_status(|status| unsafe {
            ffi::ucnv_getSubstChars(self.0, chars.as_mut_ptr(), &mut length, status);
        });
        if status > ZERO_ERROR {
            return Err(status);
        }
        Ok(chars[..length.max(0) as usize].to_vec())
    }

    /// `ucnv_toUChars`; with no buffer it tells the length.
    fn decode(&self, text: &[u8], out: &mut [u16], status: &mut Status) -> i32 {
        let buffer = if out.is_empty() { std::ptr::null_mut() } else { out.as_mut_ptr() };
        // SAFETY: the buffers with their lengths.
        unsafe {
            ffi::ucnv_toUChars(self.0, buffer, out.len() as i32, text.as_ptr(), text.len() as i32, status)
        }
    }

    fn encode(&self, text: &[u16], out: &mut [u8], status: &mut Status) -> i32 {
        let buffer = if out.is_empty() { std::ptr::null_mut() } else { out.as_mut_ptr() };
        // SAFETY: as above.
        unsafe {
            ffi::ucnv_fromUChars(self.0, buffer, out.len() as i32, text.as_ptr(), text.len() as i32, status)
        }
    }
}

/// The text of `source`'s encoding in `destination`'s. The text is shorter
/// than 2 GiB.
pub fn convert(destination: &Converter, source: &Converter, text: &[u8]) -> Result<Vec<u8>, Status> {
    let mut status = ZERO_ERROR;
    let length = source.decode(text, &mut [], &mut status);
    if status > ZERO_ERROR && status != crate::BUFFER_OVERFLOW_ERROR {
        return Err(status);
    }
    let mut units = vec![0u16; 1 + usize::try_from(length).unwrap_or(0)];
    status = ZERO_ERROR;
    let length = source.decode(text, &mut units, &mut status);
    if status > ZERO_ERROR {
        return Err(status);
    }
    units.truncate(usize::try_from(length).unwrap_or(0));
    let length = destination.encode(&units, &mut [], &mut status);
    if status > ZERO_ERROR && status != crate::BUFFER_OVERFLOW_ERROR {
        return Err(status);
    }
    let mut out = vec![0u8; 1 + usize::try_from(length).unwrap_or(0)];
    status = ZERO_ERROR;
    let length = destination.encode(&units, &mut out, &mut status);
    if status > ZERO_ERROR {
        return Err(status);
    }
    out.truncate(usize::try_from(length).unwrap_or(0));
    Ok(out)
}

/// Runs `work` with the callbacks set on both converters, and restores what
/// they had.
pub fn with_callbacks<T>(
    first: &Converter,
    second: &Converter,
    callbacks: &mut dyn Callbacks,
    work: impl FnOnce() -> T,
) -> T {
    let mut context: Context = callbacks;
    let context: *const c_void = std::ptr::from_mut(&mut context).cast_const().cast();
    let restores: Vec<_> = [first, second].iter().map(|converter| set_callbacks(converter, context)).collect();
    let result = work();
    for (converter, old) in [first, second].iter().zip(restores).rev() {
        // SAFETY: what the converter had before.
        unsafe {
            let mut status = ZERO_ERROR;
            let (to, from) = (std::ptr::null_mut(), std::ptr::null_mut());
            ffi::ucnv_setToUCallBack(converter.0, old.to, old.to_context, to, from, &mut status);
            let (to, from) = (std::ptr::null_mut(), std::ptr::null_mut());
            ffi::ucnv_setFromUCallBack(converter.0, old.from, old.from_context, to, from, &mut status);
        }
    }
    result
}

struct Previous {
    to: ffi::ToUnicodeAction,
    to_context: *const c_void,
    from: ffi::FromUnicodeAction,
    from_context: *const c_void,
}

fn set_callbacks(converter: &Converter, context: *const c_void) -> Previous {
    let mut old =
        Previous { to: None, to_context: std::ptr::null(), from: None, from_context: std::ptr::null() };
    let mut status = ZERO_ERROR;
    // SAFETY: the context outlives the callbacks, which `with_callbacks` takes
    // away before it returns.
    unsafe {
        let to = Some(to_unicode as unsafe extern "C" fn(_, _, _, _, _, _));
        ffi::ucnv_setToUCallBack(converter.0, to, context, &mut old.to, &mut old.to_context, &mut status);
        let from = Some(from_unicode as unsafe extern "C" fn(_, _, _, _, _, _, _));
        ffi::ucnv_setFromUCallBack(converter.0, from, context, &mut old.from, &mut old.from_context, &mut status);
    }
    old
}

/// The strings ICU keeps that `get` gives for the indices below `count`.
fn kept(count: u16, get: impl Fn(u16, *mut c_int) -> *const c_char) -> Result<Vec<Vec<u8>>, Status> {
    (0..count)
        .map(|index| {
            let (name, status) = with_status(|status| get(index, status));
            if status > ZERO_ERROR || name.is_null() {
                return Err(status);
            }
            // SAFETY: a string ICU keeps.
            Ok(unsafe { CStr::from_ptr(name) }.to_bytes().to_vec())
        })
        .collect()
}

pub fn available() -> Vec<Vec<u8>> {
    // SAFETY: indices below the count; the names are ICU's.
    unsafe {
        (0..ffi::ucnv_countAvailable())
            .map(|index| CStr::from_ptr(ffi::ucnv_getAvailableName(index)).to_bytes().to_vec())
            .collect()
    }
}

pub fn aliases(name: &CStr) -> Result<Vec<Vec<u8>>, Status> {
    // SAFETY: a terminated name.
    let (count, status) = with_status(|status| unsafe { ffi::ucnv_countAliases(name.as_ptr(), status) });
    if status > ZERO_ERROR {
        return Err(status);
    }
    // SAFETY: as above.
    kept(count, |index, status| unsafe { ffi::ucnv_getAlias(name.as_ptr(), index, status) })
}

pub fn standards() -> Result<Vec<Vec<u8>>, Status> {
    // SAFETY: no arguments, and indices below the count.
    kept(unsafe { ffi::ucnv_countStandards() }, |index, status| unsafe { ffi::ucnv_getStandard(index, status) })
}
