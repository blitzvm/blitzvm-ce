//! Safe access to the system's libgd.
//!
//! Why the calls are sound:
//! - An [`Image`] owns a pointer libgd gave, never null, and destroys it once.
//! - libgd checks coordinates and sizes itself; the palette is only indexed
//!   here after a range check.
//! - libgd keeps a bare pointer to a brush and a tile, so the image holds
//!   them for as long as it lives.
//! - Buffers libgd reads are passed with their own length, and those it
//!   returns are copied and given back with `gdFree`.
//! - libgd writes through no pointer it is given to read from.
//! - An `Image` cannot leave its thread.

mod draw;
mod ffi;
mod font;
mod io;

pub use draw::{affine_concat, affine_matrix, Affine};
pub use ffi::{Point, Rect};
pub use font::{text, Font};
pub use io::{Format, Load};

use std::cell::RefCell;
use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr::NonNull;
use std::rc::Rc;

/// What libgd had to say: the syslog level and the text.
pub type Message = (i32, Vec<u8>);

thread_local! {
    static MESSAGES: RefCell<Vec<Message>> = const { RefCell::new(Vec::new()) };
}

unsafe extern "C" fn keep(level: c_int, format: *const c_char, arguments: *mut c_void) {
    // SAFETY: a terminated string from libgd.
    let format = unsafe { CStr::from_ptr(format) };
    // PHP words two of libpng's failures as its own copy of libgd did.
    let format = if format.to_bytes() == b"gd-png: fatal libpng error: %s\n" {
        c"gd-png:  fatal libpng error: %s"
    } else if format.to_bytes().starts_with(b"gd-png error: setjmp returns error condition") {
        c"gd-png error: setjmp returns error condition"
    } else {
        format
    };
    let mut text = [0u8; 1024];
    // SAFETY: the buffer's own size; the arguments are those of this format,
    // of which the replacements take no more than the original.
    unsafe { ffi::vsnprintf(text.as_mut_ptr().cast(), text.len(), format.as_ptr(), arguments) };
    let length = text.iter().position(|&b| b == 0).unwrap_or(0);
    MESSAGES.with_borrow_mut(|messages| messages.push((level, text[..length].to_vec())));
}

/// Has libgd's messages kept for [`messages`] instead of printed. The setting
/// is the process's.
pub fn init() {
    // SAFETY: the function stays.
    unsafe { ffi::gdSetErrorMethod(keep) };
}

/// The messages this thread's calls have left.
pub fn messages() -> Vec<Message> {
    MESSAGES.take()
}

pub fn version() -> String {
    // SAFETY: a static terminated string.
    unsafe { CStr::from_ptr(ffi::gdVersionString()) }.to_string_lossy().into_owned()
}

/// Whether this build of libgd reads (or writes) files of the extension.
pub fn supports(extension: &str, writing: bool) -> bool {
    let name = std::ffi::CString::new(format!("image.{extension}")).unwrap_or_default();
    // SAFETY: a terminated string that lives through the call.
    unsafe { ffi::gdSupportsFileType(name.as_ptr(), c_int::from(writing)) != 0 }
}

pub struct Image {
    raw: NonNull<ffi::Image>,
    brush: RefCell<Option<Rc<Image>>>,
    tile: RefCell<Option<Rc<Image>>>,
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: owned, and destroyed only here.
        unsafe { ffi::gdImageDestroy(self.raw.as_ptr()) };
    }
}

impl Image {
    fn own(raw: *mut ffi::Image) -> Option<Image> {
        NonNull::new(raw).map(|raw| Image { raw, brush: RefCell::default(), tile: RefCell::default() })
    }

    /// An image with a palette.
    pub fn new(width: i32, height: i32) -> Option<Image> {
        // SAFETY: libgd refuses sizes it cannot hold.
        Image::own(unsafe { ffi::gdImageCreate(width, height) })
    }

    pub fn new_true_color(width: i32, height: i32) -> Option<Image> {
        // SAFETY: as above.
        Image::own(unsafe { ffi::gdImageCreateTrueColor(width, height) })
    }

    fn ptr(&self) -> *mut ffi::Image {
        self.raw.as_ptr()
    }

    /// The fields, read one at a time: libgd changes them in its calls.
    fn read<T>(&self, field: impl FnOnce(&ffi::Image) -> T) -> T {
        // SAFETY: the image is alive, and the reference ends with the call.
        field(unsafe { self.raw.as_ref() })
    }

    pub fn width(&self) -> i32 {
        self.read(|im| im.sx)
    }

    pub fn height(&self) -> i32 {
        self.read(|im| im.sy)
    }

    pub fn is_true_color(&self) -> bool {
        self.read(|im| im.true_color != 0)
    }

    pub fn colors_total(&self) -> i32 {
        self.read(|im| im.colors_total)
    }

    pub fn transparent(&self) -> i32 {
        self.read(|im| im.transparent)
    }

    pub fn interlaced(&self) -> bool {
        self.read(|im| im.interlace != 0)
    }

    pub fn resolution(&self) -> (u32, u32) {
        self.read(|im| (im.res_x, im.res_y))
    }

    pub fn anti_aliased(&self) -> bool {
        self.read(|im| im.aa != 0)
    }

    /// Only true colour images are drawn anti-aliased.
    pub fn set_anti_alias(&self, on: bool) {
        if self.is_true_color() {
            // SAFETY: a plain field of a live image.
            unsafe { (*self.ptr()).aa = c_int::from(on) };
        }
    }

    /// Red, green, blue and alpha of a colour: of the number itself in a true
    /// colour image, else of the palette's entry, zeros past its end.
    pub fn components(&self, color: i32) -> [i32; 4] {
        if self.is_true_color() {
            return [(color & 0xff0000) >> 16, (color & 0x00ff00) >> 8, color & 0xff, (color & 0x7f00_0000) >> 24];
        }
        match usize::try_from(color).ok().filter(|&at| at < ffi::MAX_COLORS) {
            Some(at) => self.read(|im| [im.red[at], im.green[at], im.blue[at], im.alpha[at]]),
            None => [0; 4],
        }
    }

    /// Changes an entry of the palette that is in use.
    pub fn set_palette(&self, color: i32, [red, green, blue, alpha]: [i32; 4]) -> bool {
        if color < 0 || color >= self.colors_total().min(ffi::MAX_COLORS as i32) {
            return false;
        }
        let at = color as usize;
        // SAFETY: a live image, and the index was checked.
        unsafe {
            let im = &mut *self.ptr();
            im.red[at] = red;
            im.green[at] = green;
            im.blue[at] = blue;
            im.alpha[at] = alpha;
        }
        true
    }

    /// The pixel's value, `None` outside the image.
    pub fn pixel_at(&self, x: i64, y: i64) -> Option<i32> {
        let inside = self.read(|im| {
            x >= i64::from(im.cx1) && x <= i64::from(im.cx2) && y >= i64::from(im.cy1) && y <= i64::from(im.cy2)
        });
        // SAFETY: a point inside the clipping area, which is inside the image.
        inside.then(|| unsafe {
            let im = &*self.ptr();
            if im.true_color != 0 {
                *(*im.tpixels.add(y as usize)).add(x as usize)
            } else {
                i32::from(*(*im.pixels.add(y as usize)).add(x as usize))
            }
        })
    }

    pub fn set_brush(&self, brush: Rc<Image>) {
        // SAFETY: both are alive, and the brush is kept.
        unsafe { ffi::gdImageSetBrush(self.ptr(), brush.ptr()) };
        *self.brush.borrow_mut() = Some(brush);
    }

    pub fn set_tile(&self, tile: Rc<Image>) {
        // SAFETY: both are alive, and the tile is kept.
        unsafe { ffi::gdImageSetTile(self.ptr(), tile.ptr()) };
        *self.tile.borrow_mut() = Some(tile);
    }
}
