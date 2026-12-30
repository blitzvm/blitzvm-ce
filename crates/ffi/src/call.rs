//! Calling C functions, and making C function pointers that call back.
//!
//! Values go in and out as the bytes C would hold in memory.

use crate::sys::{self, FfiCif, FfiType};
use std::cell::Cell;
use std::ffi::{c_uint, c_void};
use std::ptr;

/// The shape of a value as the calling convention needs it.
#[derive(Clone, Debug, PartialEq)]
pub enum Layout {
    Void,
    Signed(usize),
    Unsigned(usize),
    Float,
    Double,
    LongDouble,
    Pointer,
    Struct(Vec<Layout>),
}

/// A function's types. `fixed` is the number of declared parameters of a
/// variadic function.
#[derive(Clone, Debug)]
pub struct Signature {
    pub result: Layout,
    pub params: Vec<Layout>,
    pub fixed: Option<usize>,
}

/// Runs a callback: which one, and the bytes of its arguments; returns the
/// bytes of its result.
pub type Handler<'a> = dyn FnMut(usize, Vec<Vec<u8>>) -> Vec<u8> + 'a;

thread_local! {
    /// What callbacks reach while a call into C runs.
    static HANDLER: Cell<Option<*mut Handler<'static>>> = const { Cell::new(None) };
}

/// A signature in libffi's terms. The boxes keep the addresses that the
/// interface refers to.
struct Prepared {
    cif: Box<FfiCif>,
    _params: Vec<*mut FfiType>,
    // Each struct type and its list of elements.
    _structs: Vec<(Box<FfiType>, Vec<*mut FfiType>)>,
}

fn scalar(layout: &Layout) -> *mut FfiType {
    use Layout::*;
    match layout {
        Void => &raw mut sys::ffi_type_void,
        Signed(1) => &raw mut sys::ffi_type_sint8,
        Signed(2) => &raw mut sys::ffi_type_sint16,
        Signed(4) => &raw mut sys::ffi_type_sint32,
        Signed(_) => &raw mut sys::ffi_type_sint64,
        Unsigned(1) => &raw mut sys::ffi_type_uint8,
        Unsigned(2) => &raw mut sys::ffi_type_uint16,
        Unsigned(4) => &raw mut sys::ffi_type_uint32,
        Unsigned(_) => &raw mut sys::ffi_type_uint64,
        Float => &raw mut sys::ffi_type_float,
        Double => &raw mut sys::ffi_type_double,
        LongDouble => &raw mut sys::ffi_type_longdouble,
        Pointer | Struct(_) => &raw mut sys::ffi_type_pointer,
    }
}

fn ffi_type(layout: &Layout, structs: &mut Vec<(Box<FfiType>, Vec<*mut FfiType>)>) -> *mut FfiType {
    let Layout::Struct(fields) = layout else {
        return scalar(layout);
    };
    let mut elements: Vec<*mut FfiType> = fields.iter().map(|field| ffi_type(field, structs)).collect();
    elements.push(ptr::null_mut());
    let mut made = Box::new(FfiType { size: 0, alignment: 0, kind: sys::FFI_TYPE_STRUCT, elements: elements.as_mut_ptr() });
    let pointer: *mut FfiType = &mut *made;
    structs.push((made, elements));
    pointer
}

/// Whether libffi accepts the signature; an empty struct, for one, it does not.
pub fn preparable(signature: &Signature) -> bool {
    prepare(signature).is_some()
}

fn prepare(signature: &Signature) -> Option<Prepared> {
    let mut structs = Vec::new();
    let result = ffi_type(&signature.result, &mut structs);
    let mut params: Vec<*mut FfiType> = signature.params.iter().map(|p| ffi_type(p, &mut structs)).collect();
    let mut cif: Box<FfiCif> = Box::new(unsafe { std::mem::zeroed() });
    let total = params.len() as c_uint;
    let status = unsafe {
        match signature.fixed {
            Some(fixed) => {
                sys::ffi_prep_cif_var(&mut *cif, sys::FFI_DEFAULT_ABI, fixed as c_uint, total, result, params.as_mut_ptr())
            }
            None => sys::ffi_prep_cif(&mut *cif, sys::FFI_DEFAULT_ABI, total, result, params.as_mut_ptr()),
        }
    };
    (status == sys::FFI_OK).then_some(Prepared { cif, _params: params, _structs: structs })
}

/// The size of a value, structs laid out as C lays them.
pub fn size_of(layout: &Layout) -> usize {
    fn measure(layout: &Layout) -> (usize, usize) {
        match layout {
            Layout::Void => (0, 1),
            Layout::Signed(n) | Layout::Unsigned(n) => (*n, *n),
            Layout::Float => (4, 4),
            Layout::Double => (8, 8),
            Layout::LongDouble => (16, 16),
            Layout::Pointer => (std::mem::size_of::<usize>(), std::mem::size_of::<usize>()),
            Layout::Struct(fields) => {
                let (mut size, mut alignment) = (0usize, 1usize);
                for field in fields {
                    let (s, a) = measure(field);
                    size = size.next_multiple_of(a) + s;
                    alignment = alignment.max(a);
                }
                (size.next_multiple_of(alignment), alignment)
            }
        }
    }
    measure(layout).0
}

/// A buffer aligned for any C value.
fn aligned(bytes: &[u8], at_least: usize) -> Vec<u128> {
    let mut buffer = vec![0u128; bytes.len().max(at_least).div_ceil(16).max(1)];
    unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), buffer.as_mut_ptr().cast::<u8>(), bytes.len()) }
    buffer
}

/// Calls the function at `address`. `None` if libffi refuses the signature or
/// an argument has not the size of its type.
pub fn call(address: usize, signature: &Signature, args: &[Vec<u8>], handler: &mut Handler<'_>) -> Option<Vec<u8>> {
    if address == 0
        || args.len() != signature.params.len()
        || args.iter().zip(&signature.params).any(|(bytes, layout)| bytes.len() != size_of(layout))
    {
        return None;
    }
    let mut prepared = prepare(signature)?;
    let mut buffers: Vec<Vec<u128>> = args.iter().map(|bytes| aligned(bytes, 8)).collect();
    let mut values: Vec<*mut c_void> = buffers.iter_mut().map(|b| b.as_mut_ptr().cast()).collect();
    let length = size_of(&signature.result);
    // A small integer comes back as a whole register.
    let mut result = aligned(&[], length.max(16));
    // The lifetime is forgotten only until the call returns.
    let handler: *mut Handler<'static> =
        unsafe { std::mem::transmute::<*mut Handler<'_>, *mut Handler<'static>>(handler) };
    let before = HANDLER.replace(Some(handler));
    unsafe {
        sys::ffi_call(&mut *prepared.cif, address as *const c_void, result.as_mut_ptr().cast(), values.as_mut_ptr());
    }
    HANDLER.set(before);
    Some(crate::memory::read(result.as_ptr() as usize, length))
}

/// What a closure's trampoline needs.
struct Target {
    id: usize,
    signature: Signature,
}

/// A C function pointer that runs the [`Handler`] of the call in progress.
pub struct Closure {
    writable: *mut c_void,
    code: *mut c_void,
    _prepared: Prepared,
    _target: Box<Target>,
}

unsafe extern "C" fn trampoline(_: *mut FfiCif, result: *mut c_void, args: *mut *mut c_void, data: *mut c_void) {
    let target = unsafe { &*data.cast::<Target>() };
    let values = target
        .signature
        .params
        .iter()
        .enumerate()
        .map(|(i, layout)| crate::memory::read(unsafe { *args.add(i) } as usize, size_of(layout)))
        .collect();
    let mut bytes = match HANDLER.take() {
        // The handler is out of reach while it runs, so it is never entered a
        // second time; a call it makes into C puts its own in place.
        Some(handler) => {
            let bytes = unsafe { (*handler)(target.id, values) };
            HANDLER.set(Some(handler));
            bytes
        }
        None => Vec::new(),
    };
    let layout = &target.signature.result;
    let length = size_of(layout);
    bytes.resize(length, 0);
    // A small integer is returned as a whole register.
    if let Layout::Signed(n) | Layout::Unsigned(n) = layout
        && *n < 8
    {
        let negative = matches!(layout, Layout::Signed(_)) && bytes[n - 1] & 0x80 != 0;
        bytes.resize(8, if negative { 0xff } else { 0 });
    }
    crate::memory::write(result as usize, &bytes);
}

impl Closure {
    pub fn new(id: usize, signature: Signature) -> Option<Closure> {
        let mut prepared = prepare(&signature)?;
        let mut target = Box::new(Target { id, signature });
        let mut code = ptr::null_mut();
        let writable = unsafe { sys::ffi_closure_alloc(sys::CLOSURE_SIZE, &mut code) };
        if writable.is_null() {
            return None;
        }
        let data: *mut Target = &mut *target;
        let status =
            unsafe { sys::ffi_prep_closure_loc(writable, &mut *prepared.cif, trampoline, data.cast(), code) };
        if status != sys::FFI_OK {
            unsafe { sys::ffi_closure_free(writable) };
            return None;
        }
        Some(Closure { writable, code, _prepared: prepared, _target: target })
    }

    /// The function pointer to give to C.
    pub fn address(&self) -> usize {
        self.code as usize
    }
}

impl Drop for Closure {
    fn drop(&mut self) {
        unsafe { sys::ffi_closure_free(self.writable) }
    }
}
