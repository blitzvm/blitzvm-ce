//! The declarations of libgd 2.3 that are used, after its `gd.h` and
//! `gdfx.h`, and the three functions of the C library that go with them.

#![allow(non_snake_case)]

use std::ffi::{c_char, c_double, c_float, c_int, c_uint, c_void};

pub const MAX_COLORS: usize = 256;

#[repr(C)]
pub struct Image {
    pub pixels: *mut *mut u8,
    pub sx: c_int,
    pub sy: c_int,
    pub colors_total: c_int,
    pub red: [c_int; MAX_COLORS],
    pub green: [c_int; MAX_COLORS],
    pub blue: [c_int; MAX_COLORS],
    pub open: [c_int; MAX_COLORS],
    pub transparent: c_int,
    pub poly_ints: *mut c_int,
    pub poly_allocated: c_int,
    pub brush: *mut Image,
    pub tile: *mut Image,
    pub brush_color_map: [c_int; MAX_COLORS],
    pub tile_color_map: [c_int; MAX_COLORS],
    pub style_length: c_int,
    pub style_pos: c_int,
    pub style: *mut c_int,
    pub interlace: c_int,
    pub thick: c_int,
    pub alpha: [c_int; MAX_COLORS],
    pub true_color: c_int,
    pub tpixels: *mut *mut c_int,
    pub alpha_blending_flag: c_int,
    pub save_alpha_flag: c_int,
    pub aa: c_int,
    pub aa_color: c_int,
    pub aa_dont_blend: c_int,
    pub cx1: c_int,
    pub cy1: c_int,
    pub cx2: c_int,
    pub cy2: c_int,
    pub res_x: c_uint,
    pub res_y: c_uint,
    pub quantization_method: c_int,
    pub quantization_speed: c_int,
    pub quantization_min_quality: c_int,
    pub quantization_max_quality: c_int,
    pub interpolation_id: c_int,
    pub interpolation: *const c_void,
}

#[repr(C)]
pub struct Font {
    pub nchars: c_int,
    pub offset: c_int,
    pub w: c_int,
    pub h: c_int,
    pub data: *const u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Point {
    pub x: c_int,
    pub y: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Rect {
    pub x: c_int,
    pub y: c_int,
    pub width: c_int,
    pub height: c_int,
}

#[repr(C)]
pub struct TextExtra {
    pub flags: c_int,
    pub linespacing: c_double,
    pub charmap: c_int,
    pub hdpi: c_int,
    pub vdpi: c_int,
    pub xshow: *mut c_char,
    pub fontpath: *mut c_char,
}

#[repr(C)]
pub struct IoCtx {
    pub get_c: *const c_void,
    pub get_buf: *const c_void,
    pub put_c: *const c_void,
    pub put_buf: *const c_void,
    pub seek: *const c_void,
    pub tell: *const c_void,
    pub free: unsafe extern "C" fn(*mut IoCtx),
    pub data: *mut c_void,
}

pub type ErrorMethod = unsafe extern "C" fn(c_int, *const c_char, *mut c_void);

unsafe extern "C" {
    /// The C library's; `arguments` is the `va_list` libgd hands over.
    pub fn vsnprintf(out: *mut c_char, size: usize, format: *const c_char, arguments: *mut c_void) -> c_int;
    pub fn fmemopen(buffer: *mut c_void, size: usize, mode: *const c_char) -> *mut c_void;
    pub fn fclose(file: *mut c_void) -> c_int;

    pub fn gdSetErrorMethod(method: ErrorMethod);
    pub fn gdVersionString() -> *const c_char;
    pub fn gdSupportsFileType(name: *const c_char, writing: c_int) -> c_int;
    pub fn gdFree(pointer: *mut c_void);

    pub fn gdImageCreate(sx: c_int, sy: c_int) -> *mut Image;
    pub fn gdImageCreateTrueColor(sx: c_int, sy: c_int) -> *mut Image;
    pub fn gdImageDestroy(im: *mut Image);

    pub fn gdImageCreateFromPngPtr(size: c_int, data: *mut c_void) -> *mut Image;
    pub fn gdImageCreateFromJpegPtrEx(size: c_int, data: *mut c_void, ignore_warning: c_int) -> *mut Image;
    pub fn gdImageCreateFromGifPtr(size: c_int, data: *mut c_void) -> *mut Image;
    pub fn gdImageCreateFromWBMPPtr(size: c_int, data: *mut c_void) -> *mut Image;
    pub fn gdImageCreateFromGdPtr(size: c_int, data: *mut c_void) -> *mut Image;
    pub fn gdImageCreateFromGd2Ptr(size: c_int, data: *mut c_void) -> *mut Image;
    pub fn gdImageCreateFromGd2PartPtr(size: c_int, data: *mut c_void, x: c_int, y: c_int, w: c_int, h: c_int) -> *mut Image;
    pub fn gdImageCreateFromBmpPtr(size: c_int, data: *mut c_void) -> *mut Image;
    pub fn gdImageCreateFromTgaPtr(size: c_int, data: *mut c_void) -> *mut Image;
    pub fn gdImageCreateFromWebpPtr(size: c_int, data: *mut c_void) -> *mut Image;
    pub fn gdImageCreateFromAvifPtr(size: c_int, data: *mut c_void) -> *mut Image;
    pub fn gdImageCreateFromXbm(file: *mut c_void) -> *mut Image;
    pub fn gdImageCreateFromXpm(name: *const c_char) -> *mut Image;

    pub fn gdImagePngPtrEx(im: *mut Image, size: *mut c_int, level: c_int) -> *mut c_void;
    pub fn gdImageJpegPtr(im: *mut Image, size: *mut c_int, quality: c_int) -> *mut c_void;
    pub fn gdImageGifPtr(im: *mut Image, size: *mut c_int) -> *mut c_void;
    pub fn gdImageWBMPPtr(im: *mut Image, size: *mut c_int, foreground: c_int) -> *mut c_void;
    pub fn gdImageGdPtr(im: *mut Image, size: *mut c_int) -> *mut c_void;
    pub fn gdImageGd2Ptr(im: *mut Image, chunk: c_int, format: c_int, size: *mut c_int) -> *mut c_void;
    pub fn gdImageBmpPtr(im: *mut Image, size: *mut c_int, compression: c_int) -> *mut c_void;
    pub fn gdImageWebpPtrEx(im: *mut Image, size: *mut c_int, quality: c_int) -> *mut c_void;
    pub fn gdImageAvifPtrEx(im: *mut Image, size: *mut c_int, quality: c_int, speed: c_int) -> *mut c_void;
    pub fn gdNewDynamicCtx(size: c_int, data: *mut c_void) -> *mut IoCtx;
    pub fn gdDPExtractData(ctx: *mut IoCtx, size: *mut c_int) -> *mut c_void;
    pub fn gdImageXbmCtx(im: *mut Image, name: *mut c_char, foreground: c_int, ctx: *mut IoCtx);

    pub fn gdImageSetPixel(im: *mut Image, x: c_int, y: c_int, color: c_int);
    pub fn gdImageGetPixel(im: *mut Image, x: c_int, y: c_int) -> c_int;
    pub fn gdImageLine(im: *mut Image, x1: c_int, y1: c_int, x2: c_int, y2: c_int, color: c_int);
    pub fn gdImageDashedLine(im: *mut Image, x1: c_int, y1: c_int, x2: c_int, y2: c_int, color: c_int);
    pub fn gdImageRectangle(im: *mut Image, x1: c_int, y1: c_int, x2: c_int, y2: c_int, color: c_int);
    pub fn gdImageFilledRectangle(im: *mut Image, x1: c_int, y1: c_int, x2: c_int, y2: c_int, color: c_int);
    pub fn gdImageArc(im: *mut Image, cx: c_int, cy: c_int, w: c_int, h: c_int, s: c_int, e: c_int, color: c_int);
    pub fn gdImageFilledArc(im: *mut Image, cx: c_int, cy: c_int, w: c_int, h: c_int, s: c_int, e: c_int, color: c_int, style: c_int);
    pub fn gdImageEllipse(im: *mut Image, cx: c_int, cy: c_int, w: c_int, h: c_int, color: c_int);
    pub fn gdImageFilledEllipse(im: *mut Image, cx: c_int, cy: c_int, w: c_int, h: c_int, color: c_int);
    pub fn gdImageFill(im: *mut Image, x: c_int, y: c_int, color: c_int);
    pub fn gdImageFillToBorder(im: *mut Image, x: c_int, y: c_int, border: c_int, color: c_int);
    pub fn gdImagePolygon(im: *mut Image, points: *mut Point, count: c_int, color: c_int);
    pub fn gdImageOpenPolygon(im: *mut Image, points: *mut Point, count: c_int, color: c_int);
    pub fn gdImageFilledPolygon(im: *mut Image, points: *mut Point, count: c_int, color: c_int);
    pub fn gdImageSetAntiAliased(im: *mut Image, color: c_int);
    pub fn gdImageSetThickness(im: *mut Image, thickness: c_int);
    pub fn gdImageSetStyle(im: *mut Image, style: *mut c_int, count: c_int);
    pub fn gdImageSetBrush(im: *mut Image, brush: *mut Image);
    pub fn gdImageSetTile(im: *mut Image, tile: *mut Image);
    pub fn gdImageSetClip(im: *mut Image, x1: c_int, y1: c_int, x2: c_int, y2: c_int);
    pub fn gdImageGetClip(im: *mut Image, x1: *mut c_int, y1: *mut c_int, x2: *mut c_int, y2: *mut c_int);
    pub fn gdImageSetResolution(im: *mut Image, x: c_uint, y: c_uint);
    pub fn gdImageInterlace(im: *mut Image, interlace: c_int);
    pub fn gdImageAlphaBlending(im: *mut Image, mode: c_int);
    pub fn gdImageSaveAlpha(im: *mut Image, save: c_int);
    pub fn gdImageSetInterpolationMethod(im: *mut Image, method: c_int) -> c_int;
    pub fn gdImageGetInterpolationMethod(im: *mut Image) -> c_int;

    pub fn gdImageColorAllocate(im: *mut Image, r: c_int, g: c_int, b: c_int) -> c_int;
    pub fn gdImageColorAllocateAlpha(im: *mut Image, r: c_int, g: c_int, b: c_int, a: c_int) -> c_int;
    pub fn gdImageColorClosest(im: *mut Image, r: c_int, g: c_int, b: c_int) -> c_int;
    pub fn gdImageColorClosestAlpha(im: *mut Image, r: c_int, g: c_int, b: c_int, a: c_int) -> c_int;
    pub fn gdImageColorClosestHWB(im: *mut Image, r: c_int, g: c_int, b: c_int) -> c_int;
    pub fn gdImageColorExact(im: *mut Image, r: c_int, g: c_int, b: c_int) -> c_int;
    pub fn gdImageColorExactAlpha(im: *mut Image, r: c_int, g: c_int, b: c_int, a: c_int) -> c_int;
    pub fn gdImageColorResolve(im: *mut Image, r: c_int, g: c_int, b: c_int) -> c_int;
    pub fn gdImageColorResolveAlpha(im: *mut Image, r: c_int, g: c_int, b: c_int, a: c_int) -> c_int;
    pub fn gdImageColorDeallocate(im: *mut Image, color: c_int);
    pub fn gdImageColorTransparent(im: *mut Image, color: c_int);
    pub fn gdImageColorMatch(im1: *mut Image, im2: *mut Image) -> c_int;
    pub fn gdImagePaletteCopy(dst: *mut Image, src: *mut Image);
    pub fn gdImageTrueColorToPalette(im: *mut Image, dither: c_int, colors: c_int) -> c_int;
    pub fn gdImageTrueColorToPaletteSetMethod(im: *mut Image, method: c_int, speed: c_int) -> c_int;
    pub fn gdImagePaletteToTrueColor(im: *mut Image) -> c_int;

    pub fn gdImageCopy(dst: *mut Image, src: *mut Image, dx: c_int, dy: c_int, sx: c_int, sy: c_int, w: c_int, h: c_int);
    pub fn gdImageCopyMerge(dst: *mut Image, src: *mut Image, dx: c_int, dy: c_int, sx: c_int, sy: c_int, w: c_int, h: c_int, pct: c_int);
    pub fn gdImageCopyMergeGray(dst: *mut Image, src: *mut Image, dx: c_int, dy: c_int, sx: c_int, sy: c_int, w: c_int, h: c_int, pct: c_int);
    pub fn gdImageCopyResized(dst: *mut Image, src: *mut Image, dx: c_int, dy: c_int, sx: c_int, sy: c_int, dw: c_int, dh: c_int, sw: c_int, sh: c_int);
    pub fn gdImageCopyResampled(dst: *mut Image, src: *mut Image, dx: c_int, dy: c_int, sx: c_int, sy: c_int, dw: c_int, dh: c_int, sw: c_int, sh: c_int);
    pub fn gdImageClone(src: *mut Image) -> *mut Image;
    pub fn gdImageRotateInterpolated(src: *mut Image, angle: c_float, background: c_int) -> *mut Image;
    pub fn gdImageCrop(src: *mut Image, area: *const Rect) -> *mut Image;
    pub fn gdImageCropAuto(src: *mut Image, mode: c_uint) -> *mut Image;
    pub fn gdImageCropThreshold(src: *mut Image, color: c_uint, threshold: c_float) -> *mut Image;
    pub fn gdImageScale(src: *mut Image, width: c_uint, height: c_uint) -> *mut Image;
    pub fn gdTransformAffineGetImage(dst: *mut *mut Image, src: *mut Image, area: *mut Rect, affine: *const c_double) -> c_int;
    pub fn gdAffineTranslate(dst: *mut c_double, x: c_double, y: c_double) -> c_int;
    pub fn gdAffineScale(dst: *mut c_double, x: c_double, y: c_double) -> c_int;
    pub fn gdAffineRotate(dst: *mut c_double, angle: c_double) -> c_int;
    pub fn gdAffineShearHorizontal(dst: *mut c_double, angle: c_double) -> c_int;
    pub fn gdAffineShearVertical(dst: *mut c_double, angle: c_double) -> c_int;
    pub fn gdAffineConcat(dst: *mut c_double, first: *const c_double, second: *const c_double) -> c_int;
    pub fn gdImageFlipHorizontal(im: *mut Image);
    pub fn gdImageFlipVertical(im: *mut Image);
    pub fn gdImageFlipBoth(im: *mut Image);

    pub fn gdImageNegate(im: *mut Image) -> c_int;
    pub fn gdImageGrayScale(im: *mut Image) -> c_int;
    pub fn gdImageBrightness(im: *mut Image, brightness: c_int) -> c_int;
    pub fn gdImageContrast(im: *mut Image, contrast: c_double) -> c_int;
    pub fn gdImageColor(im: *mut Image, r: c_int, g: c_int, b: c_int, a: c_int) -> c_int;
    pub fn gdImageEdgeDetectQuick(im: *mut Image) -> c_int;
    pub fn gdImageEmboss(im: *mut Image) -> c_int;
    pub fn gdImageGaussianBlur(im: *mut Image) -> c_int;
    pub fn gdImageSelectiveBlur(im: *mut Image) -> c_int;
    pub fn gdImageMeanRemoval(im: *mut Image) -> c_int;
    pub fn gdImageSmooth(im: *mut Image, weight: c_float) -> c_int;
    pub fn gdImagePixelate(im: *mut Image, size: c_int, mode: c_uint) -> c_int;
    pub fn gdImageScatter(im: *mut Image, sub: c_int, plus: c_int) -> c_int;
    pub fn gdImageScatterColor(im: *mut Image, sub: c_int, plus: c_int, colors: *mut c_int, count: c_uint) -> c_int;
    pub fn gdImageConvolution(im: *mut Image, matrix: *mut [c_float; 3], divisor: c_float, offset: c_float) -> c_int;

    pub fn gdFontGetTiny() -> *const Font;
    pub fn gdFontGetSmall() -> *const Font;
    pub fn gdFontGetMediumBold() -> *const Font;
    pub fn gdFontGetLarge() -> *const Font;
    pub fn gdFontGetGiant() -> *const Font;
    pub fn gdImageChar(im: *mut Image, font: *const Font, x: c_int, y: c_int, c: c_int, color: c_int);
    pub fn gdImageCharUp(im: *mut Image, font: *const Font, x: c_int, y: c_int, c: c_int, color: c_int);
    pub fn gdImageStringFT(im: *mut Image, brect: *mut c_int, color: c_int, fonts: *const c_char, size: c_double, angle: c_double, x: c_int, y: c_int, text: *const c_char) -> *const c_char;
    pub fn gdImageStringFTEx(im: *mut Image, brect: *mut c_int, color: c_int, fonts: *const c_char, size: c_double, angle: c_double, x: c_int, y: c_int, text: *const c_char, extra: *mut TextExtra) -> *const c_char;
}
