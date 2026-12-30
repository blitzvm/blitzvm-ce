//! `imagefilter` and `imageconvolution`.
//!
//! Follows `ext/gd/gd.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{argument_type, argument_value, image, int, said, strict_int};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_gd::Image;
use blitz_runtime::{Key, Value};

pub(super) fn register(table: &mut Table) {
    table.add("imagefilter", imagefilter);
    table.add("imageconvolution", imageconvolution);
}

fn imagefilter(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let filter = args.int(1);
    // The arguments each filter takes, the image and the filter included.
    let (least, most) = match filter {
        0 | 1 | 5..=9 => (2, 2),
        2 | 3 | 10 => (3, 3),
        4 => (5, 6),
        11 => (3, 4),
        12 => (4, 5),
        _ => return Err(argument_value(interp, args, 1, "must be one of the IMG_FILTER_* filter constants")),
    };
    // Two of them insist on their count only through the parser, which wants
    // exactly the image for those without options.
    if args.len() < least || args.len() > most {
        let (bound, count) = match (args.len() < least, least == most) {
            (_, true) => ("exactly", least),
            (true, false) => ("at least", least),
            (false, false) => ("at most", most),
        };
        let plural = if count == 1 { "" } else { "s" };
        let message = format!("imagefilter() expects {bound} {count} argument{plural}, {} given", args.len());
        return Err(interp.throw_new("ArgumentCountError", message));
    }
    let done = match filter {
        0 => image.negate() == 1,
        1 => image.gray_scale() == 1,
        2 => image.brightness(int(args, 2)) == 1,
        3 => image.contrast(f64::from(int(args, 2))) == 1,
        4 => image.colorize(int(args, 2), int(args, 3), int(args, 4), int(args, 5)) == 1,
        5 => image.edge_detect() == 1,
        6 => image.emboss() == 1,
        7 => image.gaussian_blur() == 1,
        8 => image.selective_blur() == 1,
        9 => image.mean_removal() == 1,
        10 => image.smooth(args.float(2) as f32) == 1,
        11 => image.pixelate(int(args, 2), args.bool(3).into()) != 0,
        _ => scatter(interp, args, &image)?,
    };
    said(interp, args)?;
    Ok(Value::Bool(done))
}

fn scatter(interp: &Interp, args: &Args, image: &Image) -> Result<bool> {
    for index in 2..4 {
        if i32::try_from(args.int(index)).map_or(true, |n| n < 0) {
            return Err(argument_value(interp, args, index, &format!("must be between 0 and {}", i32::MAX)));
        }
    }
    let (sub, plus) = (int(args, 2), int(args, 3));
    let mut colors = Vec::new();
    for value in args.array(4).values() {
        let Some(number) = strict_int(&value) else {
            return Err(argument_type(interp, args, 4, &format!("must be of type int, {} given", value.type_name())));
        };
        let Some(color) = i32::try_from(number).ok().filter(|&n| n >= 0) else {
            return Err(argument_value(interp, args, 4, &format!("value must be between 0 and {}", i32::MAX)));
        };
        colors.push(color);
    }
    Ok(if colors.is_empty() { image.scatter(sub, plus) != 0 } else { image.scatter_color(sub, plus, &colors) != 0 })
}

fn imageconvolution(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let rows = args.array(1);
    if rows.len() != 3 {
        return Err(argument_value(interp, args, 1, "must be a 3x3 array"));
    }
    let mut matrix = [[0.0f32; 3]; 3];
    for (i, row) in matrix.iter_mut().enumerate() {
        let Some(Value::Array(values)) = rows.get(&Key::Int(i as i64)) else { continue };
        if values.len() != 3 {
            let message = format!("must be a 3x3 array, matrix[{i}] only has {} elements", values.len());
            return Err(argument_value(interp, args, 1, &message));
        }
        for (j, element) in row.iter_mut().enumerate() {
            let Some(value) = values.get(&Key::Int(j as i64)) else {
                let message = format!("must be a 3x3 array, matrix[{i}][{j}] cannot be found (missing integer key)");
                return Err(argument_value(interp, args, 1, &message));
            };
            *element = blitz_runtime::convert::to_float(&value) as f32;
        }
    }
    let (divisor, offset) = (args.float(2), args.float(3));
    if !divisor.is_finite() {
        return Err(argument_value(interp, args, 2, "must be finite"));
    }
    if divisor as f32 == 0.0 {
        return Err(argument_value(interp, args, 2, "must not be 0"));
    }
    if !offset.is_finite() {
        return Err(argument_value(interp, args, 3, "must be finite"));
    }
    let done = image.convolution(matrix, divisor as f32, offset as f32) != 0;
    said(interp, args)?;
    Ok(Value::Bool(done))
}
