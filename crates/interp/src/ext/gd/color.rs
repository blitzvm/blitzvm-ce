//! Colours and palettes.
//!
//! Follows `ext/gd/gd.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{argument_value, image, int, said};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_gd::Image;
use blitz_runtime::{Array, Key, Value};

pub(super) fn register(table: &mut Table) {
    table.add("imagecolorallocate", |interp, args| {
        allocate(interp, args, |image, [r, g, b, _]| image.color_allocate(r, g, b))
    });
    table.add("imagecolorallocatealpha", |interp, args| {
        allocate(interp, args, |image, [r, g, b, a]| image.color_allocate_alpha(r, g, b, a))
    });
    table.add("imagecolorresolve", |interp, args| {
        find(interp, args, |image, [r, g, b, _]| image.color_resolve(r, g, b))
    });
    table.add("imagecolorresolvealpha", |interp, args| {
        find(interp, args, |image, [r, g, b, a]| image.color_resolve_alpha(r, g, b, a))
    });
    table.add("imagecolorclosest", |interp, args| {
        find(interp, args, |image, [r, g, b, _]| image.color_closest(r, g, b))
    });
    table.add("imagecolorclosestalpha", |interp, args| {
        find(interp, args, |image, [r, g, b, a]| image.color_closest_alpha(r, g, b, a))
    });
    table.add("imagecolorclosesthwb", |interp, args| {
        find(interp, args, |image, [r, g, b, _]| image.color_closest_hwb(r, g, b))
    });
    table.add("imagecolorexact", |interp, args| {
        find(interp, args, |image, [r, g, b, _]| image.color_exact(r, g, b))
    });
    table.add("imagecolorexactalpha", |interp, args| {
        find(interp, args, |image, [r, g, b, a]| image.color_exact_alpha(r, g, b, a))
    });
    table.add("imagecolorat", imagecolorat);
    table.add("imagecolorset", imagecolorset);
    table.add("imagecolorsforindex", imagecolorsforindex);
    table.add("imagecolordeallocate", imagecolordeallocate);
    table.add("imagecolorstotal", |interp, args| Ok(Value::Int(image(interp, args, 0)?.colors_total().into())));
    table.add("imagecolortransparent", imagecolortransparent);
    table.add("imagecolormatch", imagecolormatch);
    table.add("imagepalettecopy", |interp, args| {
        let to = image(interp, args, 0)?;
        to.palette_copy(&*image(interp, args, 1)?);
        Ok(Value::Null)
    });
    table.add("imagegammacorrect", imagegammacorrect);
}

/// Red, green, blue and (if the function takes it) alpha from the argument at
/// `first` on, each within its range.
fn components(interp: &Interp, args: &Args, first: usize) -> Result<[i32; 4]> {
    let mut components = [0; 4];
    for (offset, (component, max)) in components.iter_mut().zip([255, 255, 255, 127]).enumerate() {
        let index = first + offset;
        let value = args.int_or(index, 0);
        if value < 0 || value > max {
            return Err(argument_value(interp, args, index, &format!("must be between 0 and {max} (inclusive)")));
        }
        *component = value as i32;
    }
    Ok(components)
}

fn find(interp: &Interp, args: &mut Args, search: fn(&Image, [i32; 4]) -> i32) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let color = components(interp, args, 1)?;
    Ok(Value::Int(search(&image, color).into()))
}

/// As `find`, for those that may find no room in the palette.
fn allocate(interp: &Interp, args: &mut Args, search: fn(&Image, [i32; 4]) -> i32) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let color = search(&image, components(interp, args, 1)?);
    said(interp, args)?;
    Ok(if color < 0 { Value::Bool(false) } else { Value::Int(color.into()) })
}

fn imagecolorat(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let (x, y) = (args.int(1), args.int(2));
    match image.pixel_at(x, y) {
        Some(color) => Ok(Value::Int(color.into())),
        None => {
            interp.notice(format!("imagecolorat(): {x},{y} is out of bounds"))?;
            Ok(Value::Bool(false))
        }
    }
}

fn imagecolorset(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let color = components(interp, args, 2)?;
    Ok(if image.set_palette(int(args, 1), color) { Value::Null } else { Value::Bool(false) })
}

fn imagecolorsforindex(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let color = int(args, 1);
    if color < 0 || (!image.is_true_color() && color >= image.colors_total()) {
        return Err(argument_value(interp, args, 1, "is out of range"));
    }
    let mut out = Array::new();
    for (name, value) in ["red", "green", "blue", "alpha"].into_iter().zip(image.components(color)) {
        out.set(Key::from(name), Value::Int(value.into()));
    }
    Ok(Value::array(out))
}

fn imagecolordeallocate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    // A true colour image has nothing to give back.
    if !image.is_true_color() {
        let color = int(args, 1);
        if color < 0 || color >= image.colors_total() {
            let message = format!("must be between 0 and {}", image.colors_total());
            return Err(argument_value(interp, args, 1, &message));
        }
        image.color_deallocate(color);
    }
    Ok(Value::Bool(true))
}

fn imagecolortransparent(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    if args.non_null(1).is_some() {
        image.color_transparent(int(args, 1));
    }
    Ok(Value::Int(image.transparent().into()))
}

fn imagecolormatch(interp: &Interp, args: &mut Args) -> Result<Value> {
    let true_color = image(interp, args, 0)?;
    let palette = image(interp, args, 1)?;
    let (index, message) = match true_color.color_match(&palette) {
        -1 => (0, "must be TrueColor"),
        -2 => (1, "must be Palette"),
        -3 => (1, "must be the same size as argument #1 ($im1)"),
        -4 => (1, "must have at least one color"),
        _ => return Ok(Value::Bool(true)),
    };
    Err(argument_value(interp, args, index, message))
}

fn imagegammacorrect(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let (input, output) = (args.float(1), args.float(2));
    for (index, value) in [(1, input), (2, output)] {
        if value <= 0.0 {
            return Err(argument_value(interp, args, index, "must be greater than 0"));
        }
        if !value.is_finite() {
            return Err(argument_value(interp, args, index, "must be finite"));
        }
    }
    let gamma = input / output;
    let corrected = |value: i32| ((f64::from(value) / 255.0).powf(gamma) * 255.0 + 0.5) as i32;
    let correct = |[red, green, blue, alpha]: [i32; 4]| [corrected(red), corrected(green), corrected(blue), alpha];
    if image.is_true_color() {
        for y in 0..image.height() {
            for x in 0..image.width() {
                let [red, green, blue, alpha] = correct(image.components(image.get_pixel(x, y)));
                image.set_pixel(x, y, (alpha << 24) | (red << 16) | (green << 8) | blue);
            }
        }
    } else {
        for color in 0..image.colors_total() {
            image.set_palette(color, correct(image.components(color)));
        }
    }
    Ok(Value::Bool(true))
}
