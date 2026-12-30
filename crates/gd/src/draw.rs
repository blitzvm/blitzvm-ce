//! Drawing, colours, copies, transforms and filters.

use crate::{ffi, Image, Point, Rect};
use std::ffi::c_int;

/// A call on one image with plain numbers.
macro_rules! calls {
    ($($name:ident = $function:ident($($argument:ident: $type:ty),*) $(-> $result:ty)?;)*) => {
        impl Image {
            $(pub fn $name(&self, $($argument: $type),*) $(-> $result)? {
                // SAFETY: a live image, and libgd checks the numbers.
                unsafe { ffi::$function(self.ptr(), $($argument),*) }
            })*
        }
    };
}

calls! {
    set_pixel = gdImageSetPixel(x: i32, y: i32, color: i32);
    get_pixel = gdImageGetPixel(x: i32, y: i32) -> i32;
    line = gdImageLine(x1: i32, y1: i32, x2: i32, y2: i32, color: i32);
    dashed_line = gdImageDashedLine(x1: i32, y1: i32, x2: i32, y2: i32, color: i32);
    rectangle = gdImageRectangle(x1: i32, y1: i32, x2: i32, y2: i32, color: i32);
    filled_rectangle = gdImageFilledRectangle(x1: i32, y1: i32, x2: i32, y2: i32, color: i32);
    arc = gdImageArc(cx: i32, cy: i32, w: i32, h: i32, start: i32, end: i32, color: i32);
    filled_arc = gdImageFilledArc(cx: i32, cy: i32, w: i32, h: i32, start: i32, end: i32, color: i32, style: i32);
    ellipse = gdImageEllipse(cx: i32, cy: i32, w: i32, h: i32, color: i32);
    filled_ellipse = gdImageFilledEllipse(cx: i32, cy: i32, w: i32, h: i32, color: i32);
    fill = gdImageFill(x: i32, y: i32, color: i32);
    fill_to_border = gdImageFillToBorder(x: i32, y: i32, border: i32, color: i32);
    set_anti_aliased_color = gdImageSetAntiAliased(color: i32);
    set_thickness = gdImageSetThickness(thickness: i32);
    set_clip = gdImageSetClip(x1: i32, y1: i32, x2: i32, y2: i32);
    set_resolution = gdImageSetResolution(x: u32, y: u32);
    set_interlace = gdImageInterlace(on: i32);
    alpha_blending = gdImageAlphaBlending(mode: i32);
    save_alpha = gdImageSaveAlpha(save: i32);
    set_interpolation = gdImageSetInterpolationMethod(method: i32) -> i32;
    interpolation = gdImageGetInterpolationMethod() -> i32;
    color_allocate = gdImageColorAllocate(r: i32, g: i32, b: i32) -> i32;
    color_allocate_alpha = gdImageColorAllocateAlpha(r: i32, g: i32, b: i32, a: i32) -> i32;
    color_closest = gdImageColorClosest(r: i32, g: i32, b: i32) -> i32;
    color_closest_alpha = gdImageColorClosestAlpha(r: i32, g: i32, b: i32, a: i32) -> i32;
    color_closest_hwb = gdImageColorClosestHWB(r: i32, g: i32, b: i32) -> i32;
    color_exact = gdImageColorExact(r: i32, g: i32, b: i32) -> i32;
    color_exact_alpha = gdImageColorExactAlpha(r: i32, g: i32, b: i32, a: i32) -> i32;
    color_resolve = gdImageColorResolve(r: i32, g: i32, b: i32) -> i32;
    color_resolve_alpha = gdImageColorResolveAlpha(r: i32, g: i32, b: i32, a: i32) -> i32;
    color_transparent = gdImageColorTransparent(color: i32);
    true_color_to_palette = gdImageTrueColorToPalette(dither: i32, colors: i32) -> i32;
    palette_to_true_color = gdImagePaletteToTrueColor() -> i32;
    flip_horizontal = gdImageFlipHorizontal();
    flip_vertical = gdImageFlipVertical();
    flip_both = gdImageFlipBoth();
    negate = gdImageNegate() -> i32;
    gray_scale = gdImageGrayScale() -> i32;
    brightness = gdImageBrightness(brightness: i32) -> i32;
    contrast = gdImageContrast(contrast: f64) -> i32;
    colorize = gdImageColor(r: i32, g: i32, b: i32, a: i32) -> i32;
    edge_detect = gdImageEdgeDetectQuick() -> i32;
    emboss = gdImageEmboss() -> i32;
    gaussian_blur = gdImageGaussianBlur() -> i32;
    selective_blur = gdImageSelectiveBlur() -> i32;
    mean_removal = gdImageMeanRemoval() -> i32;
    smooth = gdImageSmooth(weight: f32) -> i32;
    pixelate = gdImagePixelate(size: i32, mode: u32) -> i32;
    scatter = gdImageScatter(sub: i32, plus: i32) -> i32;
}

impl Image {
    /// Removes a colour of the palette that is in use.
    pub fn color_deallocate(&self, color: i32) {
        if color >= 0 && color < self.colors_total() {
            // SAFETY: an index of the palette.
            unsafe { ffi::gdImageColorDeallocate(self.ptr(), color) };
        }
    }

    pub fn color_match(&self, palette: &Image) -> i32 {
        // SAFETY: two live images.
        unsafe { ffi::gdImageColorMatch(self.ptr(), palette.ptr()) }
    }

    pub fn palette_copy(&self, from: &Image) {
        // SAFETY: two live images.
        unsafe { ffi::gdImagePaletteCopy(self.ptr(), from.ptr()) };
    }

    /// Has the next reduction to a palette made as PHP makes it.
    pub fn use_jquant(&self) {
        // SAFETY: a live image; method 1 is GD_QUANT_JQUANT.
        unsafe { ffi::gdImageTrueColorToPaletteSetMethod(self.ptr(), 1, 0) };
    }

    /// The reduction settings, to put back with [`Image::set_quantization`].
    pub fn quantization(&self) -> (i32, i32) {
        self.read(|im| (im.quantization_method, im.quantization_speed))
    }

    pub fn set_quantization(&self, (method, speed): (i32, i32)) {
        // SAFETY: a live image.
        unsafe { ffi::gdImageTrueColorToPaletteSetMethod(self.ptr(), method, speed) };
    }

    pub fn clip(&self) -> [i32; 4] {
        let mut out: [c_int; 4] = [0; 4];
        let [x1, y1, x2, y2] = &mut out;
        // SAFETY: four places to write to.
        unsafe { ffi::gdImageGetClip(self.ptr(), x1, y1, x2, y2) };
        out
    }

    pub fn set_style(&self, style: &[i32]) {
        let mut style = style.to_vec();
        // SAFETY: the list's own length; libgd copies it.
        unsafe { ffi::gdImageSetStyle(self.ptr(), style.as_mut_ptr(), style.len() as c_int) };
    }

    pub fn polygon(&self, points: &[Point], color: i32) {
        let mut points = points.to_vec();
        // SAFETY: the list's own length.
        unsafe { ffi::gdImagePolygon(self.ptr(), points.as_mut_ptr(), points.len() as c_int, color) };
    }

    pub fn open_polygon(&self, points: &[Point], color: i32) {
        let mut points = points.to_vec();
        // SAFETY: the list's own length.
        unsafe { ffi::gdImageOpenPolygon(self.ptr(), points.as_mut_ptr(), points.len() as c_int, color) };
    }

    pub fn filled_polygon(&self, points: &[Point], color: i32) {
        let mut points = points.to_vec();
        // SAFETY: the list's own length.
        unsafe { ffi::gdImageFilledPolygon(self.ptr(), points.as_mut_ptr(), points.len() as c_int, color) };
    }

    pub fn copy(&self, from: &Image, to: (i32, i32), at: (i32, i32), size: (i32, i32)) {
        // SAFETY: two live images; libgd clips.
        unsafe { ffi::gdImageCopy(self.ptr(), from.ptr(), to.0, to.1, at.0, at.1, size.0, size.1) };
    }

    pub fn copy_merge(&self, from: &Image, to: (i32, i32), at: (i32, i32), size: (i32, i32), percent: i32) {
        // SAFETY: as above.
        unsafe { ffi::gdImageCopyMerge(self.ptr(), from.ptr(), to.0, to.1, at.0, at.1, size.0, size.1, percent) };
    }

    pub fn copy_merge_gray(&self, from: &Image, to: (i32, i32), at: (i32, i32), size: (i32, i32), percent: i32) {
        // SAFETY: as above.
        unsafe { ffi::gdImageCopyMergeGray(self.ptr(), from.ptr(), to.0, to.1, at.0, at.1, size.0, size.1, percent) };
    }

    pub fn copy_resized(&self, from: &Image, to: (i32, i32), at: (i32, i32), size: (i32, i32), of: (i32, i32)) {
        // SAFETY: as above.
        unsafe { ffi::gdImageCopyResized(self.ptr(), from.ptr(), to.0, to.1, at.0, at.1, size.0, size.1, of.0, of.1) };
    }

    pub fn copy_resampled(&self, from: &Image, to: (i32, i32), at: (i32, i32), size: (i32, i32), of: (i32, i32)) {
        // SAFETY: as above.
        unsafe { ffi::gdImageCopyResampled(self.ptr(), from.ptr(), to.0, to.1, at.0, at.1, size.0, size.1, of.0, of.1) };
    }

    /// libgd 2.3.3 reads a palette image as a true colour one in places (the
    /// nearest neighbour method and half turns), so a copy in true colour is
    /// turned instead, as PHP's own copy of libgd does.
    pub fn rotate(&self, degrees: f32, background: i32) -> Option<Image> {
        if self.is_true_color() {
            return self.rotate_true_color(degrees, background);
        }
        // SAFETY: a live image; the result is a new one or null.
        let copy = Image::own(unsafe { ffi::gdImageClone(self.ptr()) })?;
        if copy.palette_to_true_color() == 0 {
            return None;
        }
        copy.set_interpolation(self.interpolation());
        let background = match background {
            0..=255 => {
                let [red, green, blue, alpha] = self.components(background);
                (alpha << 24) | (red << 16) | (green << 8) | blue
            }
            other => other,
        };
        copy.rotate_true_color(degrees, background)
    }

    fn rotate_true_color(&self, degrees: f32, background: i32) -> Option<Image> {
        // SAFETY: a live image; the result is a new one or null.
        Image::own(unsafe { ffi::gdImageRotateInterpolated(self.ptr(), degrees, background) })
    }

    pub fn crop(&self, area: Rect) -> Option<Image> {
        // SAFETY: as above.
        Image::own(unsafe { ffi::gdImageCrop(self.ptr(), &area) })
    }

    pub fn crop_auto(&self, mode: u32) -> Option<Image> {
        // SAFETY: as above.
        Image::own(unsafe { ffi::gdImageCropAuto(self.ptr(), mode) })
    }

    /// `color` is one of the image's: an index of its palette, or any number
    /// for a true colour image.
    pub fn crop_threshold(&self, color: u32, threshold: f32) -> Option<Image> {
        // SAFETY: as above, with the colour checked by the caller as PHP does.
        Image::own(unsafe { ffi::gdImageCropThreshold(self.ptr(), color, threshold) })
    }

    pub fn scale(&self, width: u32, height: u32) -> Option<Image> {
        // SAFETY: as above.
        Image::own(unsafe { ffi::gdImageScale(self.ptr(), width, height) })
    }

    pub fn affine(&self, mut area: Option<Rect>, affine: &[f64; 6]) -> Option<Image> {
        let mut out = std::ptr::null_mut();
        let area = area.as_mut().map_or(std::ptr::null_mut(), |area| area as *mut Rect);
        // SAFETY: the area is null or lives through the call; six numbers.
        let done = unsafe { ffi::gdTransformAffineGetImage(&mut out, self.ptr(), area, affine.as_ptr()) };
        let image = Image::own(out);
        image.filter(|_| done == 1)
    }

    pub fn scatter_color(&self, sub: i32, plus: i32, colors: &[i32]) -> i32 {
        let mut colors = colors.to_vec();
        // SAFETY: the list's own length.
        unsafe { ffi::gdImageScatterColor(self.ptr(), sub, plus, colors.as_mut_ptr(), colors.len() as u32) }
    }

    pub fn convolution(&self, mut matrix: [[f32; 3]; 3], divisor: f32, offset: f32) -> i32 {
        // SAFETY: three rows of three.
        unsafe { ffi::gdImageConvolution(self.ptr(), matrix.as_mut_ptr(), divisor, offset) }
    }
}

/// A standard matrix, as `gdAffineStandardMatrix` numbers them.
pub enum Affine {
    Translate(f64, f64),
    Scale(f64, f64),
    Rotate(f64),
    ShearHorizontal(f64),
    ShearVertical(f64),
}

pub fn affine_matrix(kind: Affine) -> Option<[f64; 6]> {
    let mut out = [0.0; 6];
    let to = out.as_mut_ptr();
    // SAFETY: room for six numbers.
    let done = unsafe {
        match kind {
            Affine::Translate(x, y) => ffi::gdAffineTranslate(to, x, y),
            Affine::Scale(x, y) => ffi::gdAffineScale(to, x, y),
            Affine::Rotate(angle) => ffi::gdAffineRotate(to, angle),
            Affine::ShearHorizontal(angle) => ffi::gdAffineShearHorizontal(to, angle),
            Affine::ShearVertical(angle) => ffi::gdAffineShearVertical(to, angle),
        }
    };
    (done != 0).then_some(out)
}

pub fn affine_concat(first: &[f64; 6], second: &[f64; 6]) -> Option<[f64; 6]> {
    let mut out = [0.0; 6];
    // SAFETY: six numbers each.
    let done = unsafe { ffi::gdAffineConcat(out.as_mut_ptr(), first.as_ptr(), second.as_ptr()) };
    (done == 1).then_some(out)
}
