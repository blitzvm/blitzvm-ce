//! Bitmap fonts (libgd's five and loaded ones) and FreeType text.

use crate::{ffi, Image};
use std::ffi::{c_int, CStr, CString};

pub enum Font {
    /// 1 (tiny) to 5 (giant).
    BuiltIn(i32),
    Loaded { count: i32, offset: i32, width: i32, height: i32, pixels: Vec<u8> },
}

impl Font {
    /// A loaded font: `pixels` holds a byte for every pixel of every character.
    pub fn loaded(count: i32, offset: i32, width: i32, height: i32, pixels: Vec<u8>) -> Option<Font> {
        let size = i64::from(count).checked_mul(i64::from(width))?.checked_mul(i64::from(height))?;
        (count > 0 && width > 0 && height > 0 && size == pixels.len() as i64)
            .then_some(Font::Loaded { count, offset, width, height, pixels })
    }

    fn raw(&self) -> ffi::Font {
        match self {
            Font::BuiltIn(number) => {
                // SAFETY: each gives a pointer to a static font.
                let font = unsafe {
                    &*match number {
                        ..=1 => ffi::gdFontGetTiny(),
                        2 => ffi::gdFontGetSmall(),
                        3 => ffi::gdFontGetMediumBold(),
                        4 => ffi::gdFontGetLarge(),
                        _ => ffi::gdFontGetGiant(),
                    }
                };
                ffi::Font { ..*font }
            }
            Font::Loaded { count, offset, width, height, pixels } => {
                ffi::Font { nchars: *count, offset: *offset, w: *width, h: *height, data: pixels.as_ptr() }
            }
        }
    }

    pub fn width(&self) -> i32 {
        self.raw().w
    }

    pub fn height(&self) -> i32 {
        self.raw().h
    }

    /// Whether the pixel of a character is set; `None` for a character the
    /// font lacks.
    pub fn glyph(&self, character: i32) -> Option<&[u8]> {
        let font = self.raw();
        let index = character.checked_sub(font.offset).filter(|&i| i >= 0 && i < font.nchars)?;
        let size = font.w as usize * font.h as usize;
        // SAFETY: the data holds `nchars` characters of this size, and lives
        // as long as the font.
        Some(unsafe { std::slice::from_raw_parts(font.data.add(index as usize * size), size) })
    }
}

impl Image {
    pub fn draw_char(&self, font: &Font, x: i32, y: i32, character: i32, color: i32) {
        let font = font.raw();
        // SAFETY: the font's data outlives the call.
        unsafe { ffi::gdImageChar(self.ptr(), &font, x, y, character, color) };
    }

    pub fn draw_char_up(&self, font: &Font, x: i32, y: i32, character: i32, color: i32) {
        let font = font.raw();
        // SAFETY: as above.
        unsafe { ffi::gdImageCharUp(self.ptr(), &font, x, y, character, color) };
    }
}

/// Draws (or only measures) text with a FreeType font: the corners of its box,
/// or libgd's words for the failure.
#[allow(clippy::too_many_arguments)]
pub fn text(
    image: Option<&Image>,
    color: i32,
    font: &[u8],
    size: f64,
    angle: f64,
    (x, y): (i32, i32),
    text: &[u8],
    line_spacing: Option<Option<f64>>,
) -> Result<[i32; 8], Vec<u8>> {
    let terminated = |bytes: &[u8]| {
        let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
        CString::new(&bytes[..end]).unwrap_or_default()
    };
    let font = terminated(font);
    let text = terminated(text);
    let image = image.map_or(std::ptr::null_mut(), Image::ptr);
    let mut corners: [c_int; 8] = [0; 8];
    let box_ = corners.as_mut_ptr();
    // SAFETY: a null or live image, terminated strings, room for eight numbers
    // and an extra structure that is zero but for what is set.
    let error = unsafe {
        match line_spacing {
            None => ffi::gdImageStringFT(image, box_, color, font.as_ptr(), size, angle, x, y, text.as_ptr()),
            Some(spacing) => {
                let mut extra = ffi::TextExtra {
                    flags: c_int::from(spacing.is_some()),
                    linespacing: spacing.unwrap_or(0.0),
                    charmap: 0,
                    hdpi: 0,
                    vdpi: 0,
                    xshow: std::ptr::null_mut(),
                    fontpath: std::ptr::null_mut(),
                };
                ffi::gdImageStringFTEx(image, box_, color, font.as_ptr(), size, angle, x, y, text.as_ptr(), &mut extra)
            }
        }
    };
    if error.is_null() {
        Ok(corners)
    } else {
        // SAFETY: a static terminated string.
        Err(unsafe { CStr::from_ptr(error) }.to_bytes().to_vec())
    }
}
