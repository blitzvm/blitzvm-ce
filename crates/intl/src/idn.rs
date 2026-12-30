//! `uidna`: domain names by UTS #46.

use crate::{ffi, with_status, Status, ZERO_ERROR};

/// What became of a name.
pub struct Converted {
    pub name: Vec<u8>,
    pub transitional_different: bool,
    /// `UIDNA_ERROR_*` bits.
    pub errors: u32,
}

/// The name in ASCII or in Unicode. `Err` tells the status and whether it was
/// the opening that failed; a result longer than a domain name may be has no
/// status of its own.
pub fn convert(name: &[u8], options: u32, to_ascii: bool) -> Result<(Converted, Status), (Status, bool)> {
    // SAFETY: the result is closed below.
    let (idna, status) = with_status(|status| unsafe { ffi::uidna_openUTS46(options, status) });
    if status > ZERO_ERROR {
        return Err((status, true));
    }
    let mut out = vec![0u8; if to_ascii { 255 } else { 252 * 4 }];
    let mut info =
        ffi::IdnaInfo { size: 16, transitional_different: 0, reserved_b3: 0, errors: 0, reserved_i2: 0, reserved_i3: 0 };
    let function = if to_ascii { ffi::uidna_nameToASCII_UTF8 } else { ffi::uidna_nameToUnicodeUTF8 };
    // SAFETY: the name and the buffer with their lengths, the structure with
    // its size.
    let (length, status) = with_status(|status| unsafe {
        let (name, given) = (name.as_ptr(), name.len() as i32);
        function(idna, name, given, out.as_mut_ptr(), out.len() as i32, &mut info, status)
    });
    // SAFETY: opened above.
    unsafe { ffi::uidna_close(idna) };
    let length = usize::try_from(length).unwrap_or(usize::MAX);
    if length >= out.len() {
        return Err((ZERO_ERROR, false));
    }
    if status > ZERO_ERROR {
        return Err((status, false));
    }
    out.truncate(length);
    let transitional_different = info.transitional_different != 0;
    Ok((Converted { name: out, transitional_different, errors: info.errors }, status))
}
