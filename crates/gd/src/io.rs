//! Reading image files from memory and writing them to it.

use crate::{ffi, Image};
use std::ffi::{c_int, c_void, CString};

/// The formats that are read from memory.
pub enum Load {
    Png,
    Jpeg { ignore_warnings: bool },
    Gif,
    Wbmp,
    Gd,
    Gd2,
    Gd2Part { x: i32, y: i32, width: i32, height: i32 },
    Bmp,
    Tga,
    Webp,
    Avif,
    Xbm,
}

/// The formats that are written.
pub enum Format {
    Png { level: i32 },
    Jpeg { quality: i32 },
    Gif,
    Wbmp { foreground: i32 },
    Gd,
    Gd2 { chunk: i32, format: i32 },
    Bmp { compressed: bool },
    Webp { quality: i32 },
    Avif { quality: i32, speed: i32 },
    Xbm { name: Vec<u8>, foreground: i32 },
}

impl Image {
    pub fn load(data: &[u8], format: Load) -> Option<Image> {
        let size = c_int::try_from(data.len()).ok()?;
        // libgd asks for a pointer it may write through, and only reads.
        let mut data = data.to_vec();
        let pointer = data.as_mut_ptr().cast::<c_void>();
        // SAFETY: the buffer with its own length, alive through the call.
        let image = unsafe {
            match format {
                Load::Png => ffi::gdImageCreateFromPngPtr(size, pointer),
                Load::Jpeg { ignore_warnings } => ffi::gdImageCreateFromJpegPtrEx(size, pointer, c_int::from(ignore_warnings)),
                Load::Gif => ffi::gdImageCreateFromGifPtr(size, pointer),
                Load::Wbmp => ffi::gdImageCreateFromWBMPPtr(size, pointer),
                Load::Gd => ffi::gdImageCreateFromGdPtr(size, pointer),
                Load::Gd2 => ffi::gdImageCreateFromGd2Ptr(size, pointer),
                Load::Gd2Part { x, y, width, height } => ffi::gdImageCreateFromGd2PartPtr(size, pointer, x, y, width, height),
                Load::Bmp => ffi::gdImageCreateFromBmpPtr(size, pointer),
                Load::Tga => ffi::gdImageCreateFromTgaPtr(size, pointer),
                Load::Webp => ffi::gdImageCreateFromWebpPtr(size, pointer),
                Load::Avif => ffi::gdImageCreateFromAvifPtr(size, pointer),
                Load::Xbm => {
                    let file = ffi::fmemopen(pointer, data.len(), c"r".as_ptr());
                    if file.is_null() {
                        return None;
                    }
                    let image = ffi::gdImageCreateFromXbm(file);
                    ffi::fclose(file);
                    image
                }
            }
        };
        Image::own(image)
    }

    /// An XPM file, which libXpm opens by its name.
    pub fn load_xpm(name: &[u8]) -> Option<Image> {
        let name = CString::new(name).ok()?;
        // SAFETY: a terminated string.
        Image::own(unsafe { ffi::gdImageCreateFromXpm(name.as_ptr()) })
    }

    /// The image as a file of the format, `None` when libgd cannot write it.
    pub fn save(&self, format: Format) -> Option<Vec<u8>> {
        let im = self.ptr();
        let mut size: c_int = 0;
        let to = &mut size;
        // SAFETY: a live image; each call returns a buffer of `size` bytes or
        // null.
        let data = unsafe {
            match format {
                Format::Png { level } => ffi::gdImagePngPtrEx(im, to, level),
                Format::Jpeg { quality } => ffi::gdImageJpegPtr(im, to, quality),
                Format::Gif => ffi::gdImageGifPtr(im, to),
                Format::Wbmp { foreground } => ffi::gdImageWBMPPtr(im, to, foreground),
                Format::Gd => ffi::gdImageGdPtr(im, to),
                Format::Gd2 { chunk, format } => ffi::gdImageGd2Ptr(im, chunk, format, to),
                Format::Bmp { compressed } => ffi::gdImageBmpPtr(im, to, c_int::from(compressed)),
                Format::Webp { quality } => ffi::gdImageWebpPtrEx(im, to, quality),
                Format::Avif { quality, speed } => ffi::gdImageAvifPtrEx(im, to, quality, speed),
                Format::Xbm { name, foreground } => {
                    let name = CString::new(name).unwrap_or_default();
                    let ctx = ffi::gdNewDynamicCtx(2048, std::ptr::null_mut());
                    if ctx.is_null() {
                        return None;
                    }
                    // libgd reads the name and writes to the context only.
                    ffi::gdImageXbmCtx(im, name.as_ptr().cast_mut(), foreground, ctx);
                    let data = ffi::gdDPExtractData(ctx, to);
                    ((*ctx).free)(ctx);
                    data
                }
            }
        };
        if data.is_null() {
            return None;
        }
        // SAFETY: the buffer just returned, copied before it is freed once.
        unsafe {
            let bytes = std::slice::from_raw_parts(data.cast::<u8>(), usize::try_from(size).unwrap_or(0)).to_vec();
            ffi::gdFree(data);
            Some(bytes)
        }
    }
}
