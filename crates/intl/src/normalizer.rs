//! The normalisation forms.

use crate::{checked, ffi, text_of, Status};
use std::ffi::c_void;

#[derive(Clone, Copy)]
pub enum Form {
    C,
    D,
    Kc,
    Kd,
    KcCasefold,
}

#[derive(Clone, Copy)]
pub struct Normalizer(*const c_void);

impl Normalizer {
    pub fn new(form: Form) -> Result<Normalizer, Status> {
        // SAFETY: each gives an instance ICU keeps for good.
        checked(|status| unsafe {
            Normalizer(match form {
                Form::C => ffi::unorm2_getNFCInstance(status),
                Form::D => ffi::unorm2_getNFDInstance(status),
                Form::Kc => ffi::unorm2_getNFKCInstance(status),
                Form::Kd => ffi::unorm2_getNFKDInstance(status),
                Form::KcCasefold => ffi::unorm2_getNFKCCasefoldInstance(status),
            })
        })
    }

    pub fn normalize(self, text: &[u16]) -> Result<Vec<u16>, Status> {
        // SAFETY: the text's own length.
        text_of(|out, capacity, status| unsafe {
            ffi::unorm2_normalize(self.0, text.as_ptr(), text.len() as i32, out, capacity, status)
        })
    }

    pub fn is_normalized(self, text: &[u16]) -> Result<bool, Status> {
        // SAFETY: as above.
        checked(|status| unsafe { ffi::unorm2_isNormalized(self.0, text.as_ptr(), text.len() as i32, status) != 0 })
    }

    /// The decomposition mapping of one code point, `None` if it has none.
    pub fn raw_decomposition(self, code_point: u32) -> Option<Vec<u16>> {
        let mut out = [0u16; 32];
        let mut status = crate::ZERO_ERROR;
        // SAFETY: the buffer's own size.
        let length = unsafe { ffi::unorm2_getRawDecomposition(self.0, code_point as i32, out.as_mut_ptr(), 32, &mut status) };
        usize::try_from(length).ok().map(|length| out[..length.min(32)].to_vec())
    }
}
