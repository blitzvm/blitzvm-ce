//! Copying, scaling, cropping, turning and the affine transformations.
//!
//! Follows `ext/gd/gd.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{argument_type, argument_value, image, int, list, said, strict_int, wrap};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_gd::{Affine, Image, Rect};
use blitz_runtime::{Array, Key, Value};

pub(super) fn register(table: &mut Table) {
    table.add("imagecopy", |interp, args| {
        copy(interp, args, |to, from, a| to.copy(from, (a[0], a[1]), (a[2], a[3]), (a[4], a[5])))
    });
    table.add("imagecopymerge", |interp, args| {
        copy(interp, args, |to, from, a| to.copy_merge(from, (a[0], a[1]), (a[2], a[3]), (a[4], a[5]), a[6]))
    });
    table.add("imagecopymergegray", |interp, args| {
        copy(interp, args, |to, from, a| to.copy_merge_gray(from, (a[0], a[1]), (a[2], a[3]), (a[4], a[5]), a[6]))
    });
    table.add("imagecopyresampled", |interp, args| {
        copy(interp, args, |to, from, a| to.copy_resampled(from, (a[0], a[1]), (a[2], a[3]), (a[4], a[5]), (a[6], a[7])))
    });
    table.add("imagecopyresized", |interp, args| {
        for index in 6..10 {
            if int(args, index) <= 0 {
                return Err(argument_value(interp, args, index, "must be greater than 0"));
            }
        }
        copy(interp, args, |to, from, a| to.copy_resized(from, (a[0], a[1]), (a[2], a[3]), (a[4], a[5]), (a[6], a[7])))
    });
    table.add("imagerotate", imagerotate);
    table.add("imageflip", imageflip);
    table.add("imagecrop", imagecrop);
    table.add("imagecropauto", imagecropauto);
    table.add("imagescale", imagescale);
    table.add("imageaffine", imageaffine);
    table.add("imageaffinematrixget", imageaffinematrixget);
    table.add("imageaffinematrixconcat", imageaffinematrixconcat);
}

/// Copies from the second image to the first; the numbers follow them.
fn copy(interp: &Interp, args: &mut Args, how: fn(&Image, &Image, [i32; 8])) -> Result<Value> {
    let to = image(interp, args, 0)?;
    let from = image(interp, args, 1)?;
    how(&to, &from, std::array::from_fn(|i| int(args, i + 2)));
    said(interp, args)?;
    Ok(Value::Bool(true))
}

fn made(interp: &Interp, args: &Args, image: Option<Image>) -> Result<Value> {
    said(interp, args)?;
    wrap(interp, image)
}

fn imagerotate(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let degrees = args.float(1);
    let (low, high) = (i32::MIN / 100, i32::MAX / 100);
    if degrees < f64::from(low) || degrees > f64::from(high) {
        return Err(argument_value(interp, args, 1, &format!("must be between {low} and {high}")));
    }
    let turned = image.rotate(degrees as f32, int(args, 2));
    made(interp, args, turned)
}

fn imageflip(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    match args.int(1) {
        1 => image.flip_horizontal(),
        2 => image.flip_vertical(),
        3 => image.flip_both(),
        _ => {
            let message = "must be one of IMG_FLIP_VERTICAL, IMG_FLIP_HORIZONTAL, or IMG_FLIP_BOTH";
            return Err(argument_value(interp, args, 1, message));
        }
    }
    Ok(Value::Bool(true))
}

/// The `x`, `y`, `width` and `height` of a rectangle's array; `number` reads
/// one of them.
fn rectangle(
    interp: &Interp,
    args: &Args,
    index: usize,
    number: impl Fn(&str, &Value) -> Result<i32>,
) -> Result<Rect> {
    let values = args.array(index);
    let read = |name: &str| match values.get(&Key::from(name)) {
        Some(value) => number(name, &value),
        None => {
            let article = if name == "x" { "an" } else { "a" };
            Err(argument_value(interp, args, index, &format!("must have {article} \"{name}\" key")))
        }
    };
    Ok(Rect { x: read("x")?, y: read("y")?, width: read("width")?, height: read("height")? })
}

fn imagecrop(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let area = rectangle(interp, args, 1, |name, value| {
        let Some(number) = strict_int(value) else {
            let message = format!("\"{name}\" key must be of type int, {} given", value.type_name());
            return Err(argument_type(interp, args, 1, &message));
        };
        i32::try_from(number).map_err(|_| {
            let message = format!("\"{name}\" key must be between {} and {}", i32::MIN, i32::MAX);
            argument_value(interp, args, 1, &message)
        })
    })?;
    for (start, length, names) in [(area.x, area.width, "\"x\" and \"width\""), (area.y, area.height, "\"y\" and \"height\"")] {
        if start.checked_add(length).is_none() {
            let way = if length > 0 { "overflow" } else { "underflow" };
            return Err(argument_value(interp, args, 1, &format!("{way} with {names} keys")));
        }
    }
    let cropped = image.crop(area);
    made(interp, args, cropped)
}

fn imagecropauto(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let cropped = match args.int_or(1, 0) {
        mode @ 0..=4 => image.crop_auto(mode as u32),
        // IMG_CROP_THRESHOLD.
        5 => {
            let color = args.int_or(3, -1);
            if color < 0 || (!image.is_true_color() && color >= i64::from(image.colors_total())) {
                let message = "must be greater than or equal to 0 when using the threshold mode";
                return Err(argument_value(interp, args, 3, message));
            }
            let threshold = args.non_null(2).map_or(0.5, |v| blitz_runtime::convert::to_float(&v));
            image.crop_threshold(color as u32, threshold as f32)
        }
        _ => return Err(argument_value(interp, args, 1, "must be a valid mode")),
    };
    made(interp, args, cropped)
}

fn imagescale(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let (mut width, mut height) = (args.int(1), args.int_or(2, -1));
    // IMG_BILINEAR_FIXED.
    let method = args.int_or(3, 3);
    // From GD_DEFAULT to the last method.
    if !(0..=22).contains(&method) {
        return Err(argument_value(interp, args, 3, "must be one of the GD_* constants"));
    }
    if height < 0 && width < 0 {
        return Err(interp.value_error("Argument #2 ($width) and argument #3 ($height) cannot be both negative"));
    }
    // One given size keeps the ratio.
    let (source_width, source_height) = (i64::from(image.width()), i64::from(image.height()));
    if height < 0 || width < 0 {
        if source_width != 0 && height < 0 {
            if width > i64::MAX / source_height {
                let message = format!("must be less than or equal to {}", i64::MAX / source_height);
                return Err(argument_value(interp, args, 1, &message));
            }
            height = width * source_height / source_width;
        }
        if source_height != 0 && width < 0 {
            if height > i64::MAX / source_width {
                let message = format!("must be less than or equal to {}", i64::MAX / source_width);
                return Err(argument_value(interp, args, 2, &message));
            }
            width = height * source_width / source_height;
        }
    }
    for (index, size) in [(1, width), (2, height)] {
        if size <= 0 || i32::try_from(size).is_err() {
            return Err(argument_value(interp, args, index, &format!("must be between 1 and {}", i32::MAX)));
        }
    }
    let previous = image.interpolation();
    let scaled = (image.set_interpolation(method as i32) != 0).then(|| image.scale(width as u32, height as u32)).flatten();
    image.set_interpolation(previous);
    made(interp, args, scaled)
}

/// The six numbers of a matrix argument; those under other keys are zeros.
fn matrix(interp: &Interp, args: &Args, index: usize, bounded: bool) -> Result<[f64; 6]> {
    let values = args.array(index);
    if values.len() != 6 {
        return Err(argument_value(interp, args, index, "must have 6 elements"));
    }
    let mut matrix = [0.0; 6];
    for (at, element) in matrix.iter_mut().enumerate() {
        match values.get(&Key::Int(at as i64)) {
            None => {}
            Some(value @ (Value::Int(_) | Value::Float(_) | Value::String(_))) => {
                *element = blitz_runtime::convert::to_float(&value);
                if bounded && (*element < f64::from(i32::MIN) || *element > f64::from(i32::MAX)) {
                    let message = format!("element {at} must be between {} and {}", i32::MIN, i32::MAX);
                    return Err(argument_value(interp, args, index, &message));
                }
            }
            Some(_) => return Err(argument_type(interp, args, index, &format!("contains invalid type for element {at}"))),
        }
    }
    Ok(matrix)
}

fn numbers(matrix: [f64; 6]) -> Value {
    list(matrix.map(Value::Float))
}

fn imageaffine(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let affine = matrix(interp, args, 1, true)?;
    let area = match args.non_null(2) {
        Some(_) => Some(rectangle(interp, args, 2, |_, value| Ok(blitz_runtime::convert::to_int(value) as i32))?),
        None => None,
    };
    let transformed = image.affine(area, &affine);
    made(interp, args, transformed)
}

fn imageaffinematrixget(interp: &Interp, args: &mut Args) -> Result<Value> {
    let kind = args.int(0);
    let options: Option<std::rc::Rc<Array>> = match args.get(1) {
        Value::Array(options) => Some(options),
        Value::Int(_) | Value::Float(_) | Value::Bool(_) => None,
        Value::String(ref text) if blitz_runtime::numeric::parse(text).is_some() => None,
        other => {
            let message = format!("must be of type array|float, {} given", other.type_name());
            return Err(argument_type(interp, args, 1, &message));
        }
    };
    let matrix = match kind {
        // Translate and scale.
        0 | 1 => {
            let Some(options) = options else {
                return Err(argument_type(interp, args, 1, "must be of type array when using translate or scale"));
            };
            let read = |name: &str, article: &str| match options.get(&Key::from(name)) {
                Some(value) => Ok(blitz_runtime::convert::to_float(&value)),
                None => Err(argument_value(interp, args, 1, &format!("must have {article} \"{name}\" key"))),
            };
            let (x, y) = (read("x", "an")?, read("y", "a")?);
            blitz_gd::affine_matrix(if kind == 0 { Affine::Translate(x, y) } else { Affine::Scale(x, y) })
        }
        // Rotate and the two shears.
        2..=4 => {
            if options.is_some() {
                return Err(argument_type(interp, args, 1, "must be of type float when using rotate or shear"));
            }
            let angle = args.float(1);
            blitz_gd::affine_matrix(match kind {
                2 => Affine::Rotate(angle),
                3 => Affine::ShearHorizontal(angle),
                _ => Affine::ShearVertical(angle),
            })
        }
        _ => return Err(argument_value(interp, args, 0, "must be a valid element type")),
    };
    Ok(matrix.map_or(Value::Bool(false), numbers))
}

fn imageaffinematrixconcat(interp: &Interp, args: &mut Args) -> Result<Value> {
    for index in 0..2 {
        if args.array(index).len() != 6 {
            return Err(argument_value(interp, args, index, "must have 6 elements"));
        }
    }
    let first = matrix(interp, args, 0, false)?;
    let second = matrix(interp, args, 1, false)?;
    Ok(blitz_gd::affine_concat(&first, &second).map_or(Value::Bool(false), numbers))
}
