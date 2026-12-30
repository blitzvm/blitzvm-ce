//! Making images, and what they say about themselves.
//!
//! Follows `ext/gd/gd.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{argument_value, image, int, list, said, wrap};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_gd::Image;
use blitz_runtime::{Array, Key, Value};

pub(super) fn register(table: &mut Table) {
    table.add("gd_info", gd_info);
    table.add("imagetypes", imagetypes);
    table.add("imagecreate", |interp, args| create(interp, args, Image::new));
    table.add("imagecreatetruecolor", |interp, args| create(interp, args, Image::new_true_color));
    table.add("imagedestroy", |interp, args| {
        image(interp, args, 0)?;
        Ok(Value::Bool(true))
    });
    table.add("imagesx", |interp, args| Ok(Value::Int(image(interp, args, 0)?.width().into())));
    table.add("imagesy", |interp, args| Ok(Value::Int(image(interp, args, 0)?.height().into())));
    table.add("imageistruecolor", |interp, args| Ok(Value::Bool(image(interp, args, 0)?.is_true_color())));
    table.add("imagetruecolortopalette", imagetruecolortopalette);
    table.add("imagepalettetotruecolor", imagepalettetotruecolor);
    table.add("imageinterlace", imageinterlace);
    table.add("imageresolution", imageresolution);
    table.add("imagegetinterpolation", |interp, args| {
        Ok(Value::Int(image(interp, args, 0)?.interpolation().into()))
    });
    table.add("imagesetinterpolation", imagesetinterpolation);
    table.add("imagealphablending", |interp, args| {
        image(interp, args, 0)?.alpha_blending(args.bool(1).into());
        Ok(Value::Bool(true))
    });
    table.add("imagelayereffect", |interp, args| {
        image(interp, args, 0)?.alpha_blending(int(args, 1));
        Ok(Value::Bool(true))
    });
    table.add("imagesavealpha", |interp, args| {
        image(interp, args, 0)?.save_alpha(args.bool(1).into());
        Ok(Value::Bool(true))
    });
    table.add("imageantialias", |interp, args| {
        image(interp, args, 0)?.set_anti_alias(args.bool(1));
        Ok(Value::Bool(true))
    });
    table.add("imagesetthickness", |interp, args| {
        image(interp, args, 0)?.set_thickness(int(args, 1));
        Ok(Value::Bool(true))
    });
    table.add("imagesetclip", |interp, args| {
        image(interp, args, 0)?.set_clip(int(args, 1), int(args, 2), int(args, 3), int(args, 4));
        Ok(Value::Bool(true))
    });
    table.add("imagegetclip", |interp, args| {
        Ok(list(image(interp, args, 0)?.clip().map(|n| Value::Int(n.into()))))
    });
}

fn gd_info(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    let reads = |extension| blitz_gd::supports(extension, false);
    let writes = |extension| blitz_gd::supports(extension, true);
    let mut info = Array::new();
    info.set(Key::from("GD Version"), Value::str(blitz_gd::version()));
    let flags = [
        ("GIF Read Support", reads("gif")),
        ("GIF Create Support", writes("gif")),
        ("JPEG Support", reads("jpg")),
        ("PNG Support", reads("png")),
        ("WBMP Support", reads("wbmp")),
        ("XPM Support", reads("xpm")),
        // libgd does not list XBM, which it always has.
        ("XBM Support", true),
        ("WebP Support", reads("webp")),
        ("BMP Support", reads("bmp")),
        // As PHP, which goes by the functions being there.
        ("AVIF Support", true),
        ("TGA Read Support", reads("tga")),
        ("JIS-mapped Japanese Font Support", false),
    ];
    info.set(Key::from("FreeType Support"), Value::Bool(true));
    info.set(Key::from("FreeType Linkage"), Value::str("with freetype"));
    for (name, has) in flags {
        info.set(Key::from(name), Value::Bool(has));
    }
    Ok(Value::array(info))
}

/// The `IMG_*` bits of the formats this libgd has.
fn imagetypes(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    let optional = [(2, "jpg"), (4, "png"), (16, "xpm"), (32, "webp")];
    // AVIF with them, as in `gd_info`.
    let always = 1 | 8 | 64 | 128 | 256;
    let types = optional.iter().filter(|(_, name)| blitz_gd::supports(name, false)).fold(always, |all, (bit, _)| all | bit);
    Ok(Value::Int(types))
}

fn create(interp: &Interp, args: &mut Args, new: fn(i32, i32) -> Option<Image>) -> Result<Value> {
    for index in 0..2 {
        let size = args.int(index);
        if size <= 0 || size >= i64::from(i32::MAX) {
            return Err(argument_value(interp, args, index, "must be greater than 0"));
        }
    }
    let image = new(int(args, 0), int(args, 1));
    said(interp, args)?;
    wrap(interp, image)
}

fn imagetruecolortopalette(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let colors = args.int(2);
    if colors <= 0 || i32::try_from(colors).is_err() {
        return Err(argument_value(interp, args, 2, &format!("must be between 1 and {}", i32::MAX)));
    }
    image.use_jquant();
    let done = image.true_color_to_palette(args.bool(1).into(), colors as i32) != 0;
    said(interp, args)?;
    if !done {
        interp.warning("imagetruecolortopalette(): Couldn't convert to palette")?;
    }
    Ok(Value::Bool(done))
}

fn imagepalettetotruecolor(interp: &Interp, args: &mut Args) -> Result<Value> {
    let done = image(interp, args, 0)?.palette_to_true_color() != 0;
    said(interp, args)?;
    Ok(Value::Bool(done))
}

fn imageinterlace(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    if args.non_null(1).is_some() {
        image.set_interlace(args.bool(1).into());
    }
    Ok(Value::Bool(image.interlaced()))
}

fn imageresolution(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let given = |index: usize| args.non_null(index).map(|value| (index, blitz_runtime::convert::to_int(&value)));
    let (x, y) = (given(1), given(2));
    if x.is_none() && y.is_none() {
        let (x, y) = image.resolution();
        return Ok(list([Value::Int(x.into()), Value::Int(y.into())]));
    }
    for (index, value) in [x, y].into_iter().flatten() {
        if u32::try_from(value).is_err() {
            return Err(argument_value(interp, args, index, &format!("must be between 0 and {}", u32::MAX)));
        }
    }
    // One given resolution is that of both directions.
    let first = |one: Option<(usize, i64)>, other: Option<(usize, i64)>| one.or(other).map_or(0, |(_, value)| value as u32);
    image.set_resolution(first(x, y), first(y, x));
    Ok(Value::Bool(true))
}

fn imagesetinterpolation(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    // GD_BILINEAR_FIXED.
    let method = match args.int_or(1, 3) {
        -1 => 3,
        method => method as i32,
    };
    Ok(Value::Bool(image.set_interpolation(method) != 0))
}
