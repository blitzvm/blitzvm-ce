//! Lines, shapes, fills and text.
//!
//! Follows `ext/gd/gd.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{argument_type, argument_value, image, int, list, said, strict_int};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_gd::{Font, Image, Point};
use blitz_runtime::{Key, Value};
use std::rc::Rc;

/// The colour libgd draws anti-aliased in.
const ANTI_ALIASED: i32 = -7;

pub(super) fn register(table: &mut Table) {
    table.add("imagesetpixel", |interp, args| {
        image(interp, args, 0)?.set_pixel(int(args, 1), int(args, 2), int(args, 3));
        Ok(Value::Bool(true))
    });
    table.add("imageline", |interp, args| {
        let image = image(interp, args, 0)?;
        let color = smooth(&image, int(args, 5));
        image.line(int(args, 1), int(args, 2), int(args, 3), int(args, 4), color);
        done(interp, args)
    });
    table.add("imagedashedline", |interp, args| {
        image(interp, args, 0)?.dashed_line(int(args, 1), int(args, 2), int(args, 3), int(args, 4), int(args, 5));
        done(interp, args)
    });
    table.add("imagerectangle", |interp, args| {
        image(interp, args, 0)?.rectangle(int(args, 1), int(args, 2), int(args, 3), int(args, 4), int(args, 5));
        done(interp, args)
    });
    table.add("imagefilledrectangle", |interp, args| {
        image(interp, args, 0)?.filled_rectangle(int(args, 1), int(args, 2), int(args, 3), int(args, 4), int(args, 5));
        done(interp, args)
    });
    table.add("imagearc", |interp, args| {
        let (start, end) = (angle(args, 5), angle(args, 6));
        image(interp, args, 0)?.arc(int(args, 1), int(args, 2), int(args, 3), int(args, 4), start, end, int(args, 7));
        done(interp, args)
    });
    table.add("imagefilledarc", |interp, args| {
        let (start, end) = (angle(args, 5), angle(args, 6));
        let image = image(interp, args, 0)?;
        image.filled_arc(int(args, 1), int(args, 2), int(args, 3), int(args, 4), start, end, int(args, 7), int(args, 8));
        done(interp, args)
    });
    table.add("imageellipse", |interp, args| {
        image(interp, args, 0)?.ellipse(int(args, 1), int(args, 2), int(args, 3), int(args, 4), int(args, 5));
        done(interp, args)
    });
    table.add("imagefilledellipse", |interp, args| {
        let width = args.int(3);
        if width < 0 || i32::try_from(width).is_err() {
            return Err(argument_value(interp, args, 3, &format!("must be between 0 and {}", i32::MAX)));
        }
        image(interp, args, 0)?.filled_ellipse(int(args, 1), int(args, 2), int(args, 3), int(args, 4), int(args, 5));
        done(interp, args)
    });
    table.add("imagefill", |interp, args| {
        image(interp, args, 0)?.fill(int(args, 1), int(args, 2), int(args, 3));
        done(interp, args)
    });
    table.add("imagefilltoborder", |interp, args| {
        image(interp, args, 0)?.fill_to_border(int(args, 1), int(args, 2), int(args, 3), int(args, 4));
        done(interp, args)
    });
    table.add("imagepolygon", |interp, args| polygon(interp, args, Image::polygon));
    table.add("imageopenpolygon", |interp, args| polygon(interp, args, Image::open_polygon));
    table.add("imagefilledpolygon", |interp, args| polygon(interp, args, Image::filled_polygon));
    table.add("imagesetstyle", imagesetstyle);
    table.add("imagesetbrush", |interp, args| {
        let brush = image(interp, args, 1)?;
        image(interp, args, 0)?.set_brush(brush);
        said(interp, args)?;
        Ok(Value::Bool(true))
    });
    table.add("imagesettile", |interp, args| {
        let tile = image(interp, args, 1)?;
        image(interp, args, 0)?.set_tile(tile);
        said(interp, args)?;
        Ok(Value::Bool(true))
    });
    table.add("imagefontwidth", |interp, args| Ok(Value::Int(font(interp, args, 0)?.width().into())));
    table.add("imagefontheight", |interp, args| Ok(Value::Int(font(interp, args, 0)?.height().into())));
    table.add("imagechar", |interp, args| {
        let (image, font, x, y, text, color) = lettering(interp, args)?;
        image.draw_char(&font, x, y, i32::from(text.first().copied().unwrap_or(0)), color);
        done(interp, args)
    });
    table.add("imagecharup", |interp, args| {
        let (image, font, x, y, text, color) = lettering(interp, args)?;
        char_up(&image, &font, (x, y), i32::from(text.first().copied().unwrap_or(0)), color);
        done(interp, args)
    });
    table.add("imagestring", |interp, args| {
        let (image, font, mut x, y, text, color) = lettering(interp, args)?;
        for &byte in text.iter().take_while(|&&byte| byte != 0) {
            image.draw_char(&font, x, y, byte.into(), color);
            x = x.wrapping_add(font.width());
        }
        done(interp, args)
    });
    table.add("imagestringup", |interp, args| {
        let (image, font, x, mut y, text, color) = lettering(interp, args)?;
        for &byte in text.iter().take_while(|&&byte| byte != 0) {
            image.draw_char_up(&font, x, y, byte.into(), color);
            y = y.wrapping_sub(font.width());
        }
        done(interp, args)
    });
    table.add("imageftbbox", |interp, args| freetype(interp, args, false));
    table.add("imagettfbbox", |interp, args| freetype(interp, args, false));
    table.add("imagefttext", |interp, args| freetype(interp, args, true));
    table.add("imagettftext", |interp, args| freetype(interp, args, true));
}

fn done(interp: &Interp, args: &Args) -> Result<Value> {
    said(interp, args)?;
    Ok(Value::Bool(true))
}

/// The colour to draw lines in: anti-aliased where the image asks for it.
fn smooth(image: &Image, color: i32) -> i32 {
    if image.anti_aliased() {
        image.set_anti_aliased_color(color);
        ANTI_ALIASED
    } else {
        color
    }
}

fn angle(args: &Args, index: usize) -> i32 {
    let degrees = args.int(index) as i32;
    if degrees < 0 { degrees % 360 } else { degrees }
}

fn polygon(interp: &Interp, args: &mut Args, draw: fn(&Image, &[Point], i32)) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let values = args.array(1);
    // With four arguments the third is the deprecated count of points.
    let counted = args.non_null(3).is_some();
    let (count, color) = if counted {
        interp.deprecated(format!("{}(): Using the $num_points parameter is deprecated", args.function.name))?;
        (args.int(2), int(args, 3))
    } else {
        if values.len() % 2 != 0 {
            return Err(argument_value(interp, args, 1, "must have an even number of elements"));
        }
        ((values.len() / 2) as i64, int(args, 2))
    };
    let count = i64::from(count as i32);
    if count < 3 {
        return Err(if counted {
            argument_value(interp, args, 2, "must be greater than or equal to 3")
        } else {
            argument_value(interp, args, 1, "must have at least 3 points")
        });
    }
    if (values.len() as i64) < count * 2 {
        let message = format!("Trying to use {count} points in array with only {} points", values.len() / 2);
        return Err(interp.value_error(message));
    }
    // PHP leaves a missing coordinate as it finds the memory; here it is 0.
    let coordinate = |at: i64| values.get(&Key::Int(at)).map_or(0, |v| blitz_runtime::convert::to_int(&v) as i32);
    let points: Vec<Point> = (0..count).map(|i| Point { x: coordinate(i * 2), y: coordinate(i * 2 + 1) }).collect();
    let color = smooth(&image, color);
    draw(&image, &points, color);
    done(interp, args)
}

fn imagesetstyle(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let values = args.array(1);
    if values.is_empty() {
        return Err(argument_value(interp, args, 1, "must not be empty"));
    }
    let mut style = Vec::with_capacity(values.len());
    for value in values.values() {
        let Some(number) = strict_int(&value) else {
            let message = format!("must only have elements of type int, {} given", value.type_name());
            return Err(argument_type(interp, args, 1, &message));
        };
        let Ok(number) = i32::try_from(number) else {
            let message = format!("elements must be between {} and {}", i32::MIN, i32::MAX);
            return Err(argument_value(interp, args, 1, &message));
        };
        style.push(number);
    }
    image.set_style(&style);
    done(interp, args)
}

/// The font an argument names: one loaded, or the number of a built-in one.
fn font(interp: &Interp, args: &Args, index: usize) -> Result<Rc<Font>> {
    match args.get(index) {
        Value::Object(object) => match object.internal::<Font>() {
            Some(font) => Ok(font),
            None => Err(argument_type(interp, args, index, "must be of type GdFont|int")),
        },
        value => {
            let number = blitz_runtime::convert::to_int(&value).clamp(1, 5);
            Ok(Rc::new(Font::BuiltIn(number as i32)))
        }
    }
}

/// The arguments of `imagestring` and its kin.
type Lettering = (Rc<Image>, Rc<Font>, i32, i32, blitz_runtime::Str, i32);

fn lettering(interp: &Interp, args: &Args) -> Result<Lettering> {
    let image = image(interp, args, 0)?;
    let font = font(interp, args, 1)?;
    Ok((image, font, int(args, 2), int(args, 3), args.str(4), int(args, 5)))
}

/// PHP's own drawing of a character turned a quarter, a pixel at a time.
fn char_up(image: &Image, font: &Font, (x, y): (i32, i32), character: i32, color: i32) {
    let Some(glyph) = font.glyph(character) else { return };
    let width = font.width() as usize;
    for (column, px) in (0..font.width()).zip(0..) {
        for (row, set) in (0..font.height()).zip(glyph.iter().skip(column as usize).step_by(width)) {
            if *set != 0 {
                image.set_pixel(x.wrapping_add(row), y.wrapping_sub(px), color);
            }
        }
    }
}

/// `imagettftext` and `imagettfbbox` with their `ft` names.
fn freetype(interp: &Interp, args: &mut Args, drawing: bool) -> Result<Value> {
    // The box is asked for with the size, angle, font and text alone.
    let (size_at, font_at) = if drawing { (1, 6) } else { (0, 2) };
    let image = if drawing { Some(image(interp, args, 0)?) } else { None };
    let size = args.float(size_at);
    if size < i64::MIN as f64 / 64.0 || size >= i64::MAX as f64 / 64.0 {
        let message = format!("must be between {} and {}", i64::MIN / 64, i64::MAX / 64);
        return Err(argument_value(interp, args, size_at, &message));
    }
    if !size.is_finite() {
        return Err(argument_value(interp, args, size_at, "must be finite"));
    }
    let angle = args.float(size_at + 1) * (std::f64::consts::PI / 180.0);
    let (x, y, color) = if drawing { (int(args, 3), int(args, 4), int(args, 5)) } else { (0, 0, -1) };
    let path = args.str(font_at);
    let text = args.str(font_at + 1);
    let line_spacing = (args.len() > font_at + 2).then(|| {
        args.array(font_at + 2).get(&Key::from("linespacing")).map(|v| blitz_runtime::convert::to_float(&v))
    });
    let corners = blitz_gd::text(image.as_deref(), color, &path, size, angle, (x, y), &text, line_spacing);
    said(interp, args)?;
    match corners {
        Ok(corners) => Ok(list(corners.map(|n| Value::Int(n.into())))),
        Err(error) => {
            let message = [args.function.name.as_bytes(), b"(): ", &error].concat();
            interp.warning(message)?;
            Ok(Value::Bool(false))
        }
    }
}
