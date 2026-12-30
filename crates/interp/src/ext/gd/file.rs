//! Reading images and fonts from files, streams and strings, and writing
//! them.
//!
//! Follows `ext/gd/gd.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::{argument_type, argument_value, image, int, said, wrap};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::file::{basedir, check_path, close_stream, open_with_context, read_whole, write_resource};
use std::io::Write;
use crate::interp::Interp;
use blitz_gd::{Font, Format, Image, Load};
use blitz_runtime::Value;
use std::rc::Rc;

pub(super) fn register(table: &mut Table) {
    table.add("imagecreatefromstring", imagecreatefromstring);
    table.add("imagecreatefrompng", |interp, args| create_from(interp, args, "PNG", |_, _| Load::Png));
    table.add("imagecreatefromjpeg", |interp, args| {
        create_from(interp, args, "JPEG", |interp, _| Load::Jpeg { ignore_warnings: interp.ini.get_bool("gd.jpeg_ignore_warning") })
    });
    table.add("imagecreatefromgif", |interp, args| create_from(interp, args, "GIF", |_, _| Load::Gif));
    table.add("imagecreatefromwebp", |interp, args| create_from(interp, args, "WEBP", |_, _| Load::Webp));
    table.add("imagecreatefromavif", |interp, args| create_from(interp, args, "AVIF", |_, _| Load::Avif));
    table.add("imagecreatefromxbm", |interp, args| create_from(interp, args, "XBM", |_, _| Load::Xbm));
    table.add("imagecreatefromwbmp", |interp, args| create_from(interp, args, "WBMP", |_, _| Load::Wbmp));
    table.add("imagecreatefromgd", |interp, args| create_from(interp, args, "GD", |_, _| Load::Gd));
    table.add("imagecreatefromgd2", |interp, args| create_from(interp, args, "GD2", |_, _| Load::Gd2));
    table.add("imagecreatefrombmp", |interp, args| create_from(interp, args, "BMP", |_, _| Load::Bmp));
    table.add("imagecreatefromtga", |interp, args| create_from(interp, args, "TGA", |_, _| Load::Tga));
    table.add("imagecreatefromgd2part", imagecreatefromgd2part);
    table.add("imagecreatefromxpm", imagecreatefromxpm);
    table.add("imagepng", imagepng);
    table.add("imagejpeg", imagejpeg);
    table.add("imagegif", imagegif);
    table.add("imagewebp", imagewebp);
    table.add("imageavif", imageavif);
    table.add("imagebmp", |interp, args| {
        let image = image(interp, args, 0)?;
        let compressed = args.len() < 3 || args.bool(2);
        output(interp, args, |_| Ok(image.save(Format::Bmp { compressed })))
    });
    table.add("imagewbmp", imagewbmp);
    table.add("imagexbm", imagexbm);
    table.add("imagegd", |interp, args| {
        let image = image(interp, args, 0)?;
        plain_file(interp, args, || image.save(Format::Gd))
    });
    table.add("imagegd2", imagegd2);
    table.add("imageloadfont", imageloadfont);
}

/// The whole of the file a function was given; `None` after a warning.
fn contents(interp: &Interp, function: &str, name: &[u8]) -> Result<Option<Vec<u8>>> {
    let Some(stream) = open_with_context(interp, function, name, b"rb", false, &Value::Null)? else {
        return Ok(None);
    };
    read_whole(interp, stream).map(Some)
}

fn create_from(interp: &Interp, args: &mut Args, kind: &str, how: fn(&Interp, &Args) -> Load) -> Result<Value> {
    let function = args.function.name.clone();
    let name = args.str(0);
    check_path(interp, &function, 1, "filename", &name)?;
    let Some(data) = contents(interp, &function, &name)? else { return Ok(Value::Bool(false)) };
    let image = Image::load(&data, how(interp, args));
    loaded(interp, args, &name, kind, image)
}

fn loaded(interp: &Interp, args: &Args, name: &[u8], kind: &str, image: Option<Image>) -> Result<Value> {
    said(interp, args)?;
    if image.is_none() {
        let message = [args.function.name.as_bytes(), b"(): \"", name, b"\" is not a valid ", kind.as_bytes(), b" file"].concat();
        interp.warning(message)?;
    }
    wrap(interp, image)
}

fn imagecreatefromgd2part(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "imagecreatefromgd2part";
    let name = args.str(0);
    check_path(interp, function, 1, "filename", &name)?;
    for index in 3..5 {
        if args.int(index) < 1 {
            return Err(argument_value(interp, args, index, "must be greater than or equal to 1"));
        }
    }
    let part = Load::Gd2Part { x: int(args, 1), y: int(args, 2), width: int(args, 3), height: int(args, 4) };
    let Some(data) = contents(interp, function, &name)? else { return Ok(Value::Bool(false)) };
    let image = Image::load(&data, part);
    loaded(interp, args, &name, "GD2", image)
}

/// libXpm reads the file itself, by the name as it was given.
fn imagecreatefromxpm(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "imagecreatefromxpm";
    let name = args.str(0);
    check_path(interp, function, 1, "filename", &name)?;
    // The stream is opened first, for its warnings and open_basedir.
    let Some(stream) = open_with_context(interp, function, &name, b"rb", false, &Value::Null)? else {
        return Ok(Value::Bool(false));
    };
    close_stream(interp, stream)?;
    loaded(interp, args, &name, "XPM", Image::load_xpm(&name))
}

/// The format of an image in a string, by its first bytes.
fn format_of(interp: &Interp, data: &[u8]) -> Option<(&'static str, Load)> {
    // Too short to be told apart.
    if data.len() < 12 {
        return None;
    }
    Some(if data.starts_with(b"gd2") {
        ("GD2", Load::Gd2)
    } else if data.starts_with(b"\xff\xd8\xff") {
        ("JPEG", Load::Jpeg { ignore_warnings: interp.ini.get_bool("gd.jpeg_ignore_warning") })
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        ("PNG", Load::Png)
    } else if data.starts_with(b"GIF") {
        ("GIF", Load::Gif)
    } else if data.starts_with(b"BM") {
        ("BMP", Load::Bmp)
    } else if data.starts_with(b"RIFF") && &data[8..12] == b"WEBP" {
        ("WEBP", Load::Webp)
    } else if crate::ext::standard::is_avif(data) {
        ("AVIF", Load::Avif)
    } else if data[0] == 0 {
        ("WBMP", Load::Wbmp)
    } else {
        return None;
    })
}

fn imagecreatefromstring(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(0);
    if i32::try_from(data.len()).is_err() {
        return Err(argument_value(interp, args, 0, "is too long"));
    }
    let Some((kind, format)) = format_of(interp, &data) else {
        interp.warning("imagecreatefromstring(): Data is not in a recognized format")?;
        return Ok(Value::Bool(false));
    };
    // PHP reads JPEG data from a string with warnings ignored.
    let format = match format {
        Load::Jpeg { .. } => Load::Jpeg { ignore_warnings: true },
        format => format,
    };
    let image = Image::load(&data, format);
    said(interp, args)?;
    if image.is_none() {
        interp.warning(format!("imagecreatefromstring(): Passed data is not in \"{kind}\" format"))?;
        interp.warning("imagecreatefromstring(): Couldn't create GD Image Stream out of Data")?;
    }
    wrap(interp, image)
}

/// Writes what `encode` makes to where the second argument says: the output,
/// a file name or a stream. `encode` also checks the other arguments, which
/// PHP does once the destination is open.
fn output(interp: &Interp, args: &mut Args, encode: impl FnOnce(&Args) -> Result<Option<Vec<u8>>>) -> Result<Value> {
    let function = args.function.name.clone();
    let parameter = args.function.params.get(1).map_or("file", |p| p.name.as_str()).to_string();
    let target = args.get(1);
    let mut file = None;
    match &target {
        Value::Null | Value::Uninit => {}
        Value::Resource(resource) => {
            if resource.is_closed() {
                return Err(interp.type_error(format!("{function}(): supplied resource is not a valid stream resource")));
            }
        }
        Value::String(name) => {
            if name.contains(&0) {
                return Err(argument_type(interp, args, 1, "must not contain null bytes"));
            }
            let Some(stream) = open_with_context(interp, &function, name, b"wb", false, &Value::Null)? else {
                return Ok(Value::Bool(false));
            };
            file = Some(stream);
        }
        other => {
            let message = format!("{function}(): Argument #2 (${parameter}) must be a file name or a stream resource, {} given", other.type_name());
            return Err(interp.type_error(message));
        }
    }
    let data = encode(args);
    said(interp, args)?;
    let data = data.map(Option::unwrap_or_default);
    match (file, data) {
        (Some(mut stream), data) => {
            if let Ok(data) = &data
                && let Err(error) = stream.write(interp, data)
                && !error.to_string().is_empty()
            {
                interp.notice(format!("{function}(): {error}"))?;
            }
            close_stream(interp, stream)?;
            data?;
        }
        (None, data) => match target {
            Value::Resource(resource) => {
                write_resource(interp, &function, Some(resource), &data?)?;
            }
            _ => interp.echo(&data?)?,
        },
    }
    Ok(Value::Bool(true))
}

/// A quality or level argument within its bounds.
fn within(interp: &Interp, args: &Args, index: usize, (low, high): (i64, i64), message: &str) -> Result<i32> {
    let value = args.int_or(index, -1);
    if value < low || value > high {
        return Err(argument_value(interp, args, index, message));
    }
    Ok(value as i32)
}

fn imagepng(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    output(interp, args, |args| {
        let level = within(interp, args, 2, (-1, 9), "must be between -1 and 9")?;
        Ok(image.save(Format::Png { level }))
    })
}

fn imagejpeg(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    output(interp, args, |args| {
        let quality = within(interp, args, 2, (-1, 100), "must be at between -1 and 100")?;
        Ok(image.save(Format::Jpeg { quality }))
    })
}

fn imagegif(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    output(interp, args, |_| {
        let settings = image.quantization();
        if image.is_true_color() {
            image.use_jquant();
        }
        let data = image.save(Format::Gif);
        if image.is_true_color() {
            image.set_quantization(settings);
        }
        Ok(data)
    })
}

fn imagewebp(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    output(interp, args, |args| {
        let quality = args.int_or(2, -1);
        if quality < -1 {
            return Err(argument_value(interp, args, 2, "must be greater than or equal to -1"));
        }
        Ok(image.save(Format::Webp { quality: quality as i32 }))
    })
}

fn imageavif(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    output(interp, args, |args| {
        let quality = within(interp, args, 2, (-1, 100), "must be between -1 and 100")?;
        let speed = match within(interp, args, 3, (-1, 10), "must be between -1 and 10")? {
            -1 => 6,
            speed => speed,
        };
        Ok(image.save(Format::Avif { quality, speed }))
    })
}

/// The foreground colour of a two-colour format: the one given, else the first
/// black of the palette.
fn foreground(args: &Args, index: usize, image: &Image) -> i32 {
    match args.non_null(index) {
        Some(_) => int(args, index),
        None => {
            let total = image.colors_total();
            (0..total).find(|&color| image.components(color)[..3] == [0; 3]).unwrap_or(total)
        }
    }
}

fn imagewbmp(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    output(interp, args, |args| Ok(image.save(Format::Wbmp { foreground: foreground(args, 2, &image) })))
}

fn imagexbm(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let name = match args.non_null(1) {
        Some(_) => args.str(1),
        None => Default::default(),
    };
    check_path(interp, "imagexbm", 2, "filename", &name)?;
    let foreground = foreground(args, 2, &image);
    output(interp, args, |_| Ok(image.save(Format::Xbm { name: name.to_vec(), foreground })))
}

/// `imagegd` and `imagegd2` write to a local file only.
fn plain_file(interp: &Interp, args: &Args, encode: impl FnOnce() -> Option<Vec<u8>>) -> Result<Value> {
    let function = args.function.name.clone();
    let name = match args.non_null(1) {
        Some(_) => args.str(1),
        None => Default::default(),
    };
    check_path(interp, &function, 2, "file", &name)?;
    let data = encode().unwrap_or_default();
    said(interp, args)?;
    if name.is_empty() {
        interp.echo(&data)?;
    } else {
        let Some(full) = basedir::checked(interp, &function, &name)? else {
            interp.warning(format!("{function}(): Invalid filename"))?;
            return Ok(Value::Bool(false));
        };
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true);
        let written = basedir::open(interp, &full, &mut options, true).and_then(|mut file| file.write_all(&data));
        if written.is_err() {
            let message = [function.as_bytes(), b"(): Unable to open \"", &name, b"\" for writing"].concat();
            interp.warning(message)?;
            return Ok(Value::Bool(false));
        }
    }
    Ok(Value::Bool(true))
}

fn imagegd2(interp: &Interp, args: &mut Args) -> Result<Value> {
    let image = image(interp, args, 0)?;
    let chunk = match args.int_or(2, 128) {
        -1 => 128,
        chunk => chunk,
    };
    let Ok(chunk) = i32::try_from(chunk) else {
        let message = format!("imagegd2(): Argument #3 ($chunk_size) must be between {} and {}", i32::MIN, i32::MAX);
        interp.warning(message)?;
        return Ok(Value::Bool(false));
    };
    let format = args.int_or(3, 1) as i32;
    plain_file(interp, args, || image.save(Format::Gd2 { chunk, format }))
}

/// A bitmap font file: four `int`s (characters, first character, width and
/// height), then a byte for every pixel. Either byte order is read.
fn imageloadfont(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "imageloadfont";
    let name = args.str(0);
    check_path(interp, function, 1, "filename", &name)?;
    let Some(data) = contents(interp, function, &name)? else { return Ok(Value::Bool(false)) };
    let failed = |message: &str| {
        interp.warning(format!("imageloadfont(): {message}"))?;
        Ok(Value::Bool(false))
    };
    let Some((header, pixels)) = data.split_first_chunk::<16>() else {
        return failed("End of file while reading header");
    };
    let mut fields: [i32; 4] = std::array::from_fn(|i| i32::from_ne_bytes([0, 1, 2, 3].map(|j| header[i * 4 + j])));
    // PHP's `overflow2` of the two multiplications, with its words.
    let size = |[count, _, width, height]: [i32; 4]| {
        let product = |a: i32, b: i32| {
            if a <= 0 || b <= 0 {
                return Err("One parameter to a memory allocation multiplication is negative or zero");
            }
            a.checked_mul(b).ok_or("Product of memory allocation multiplication would exceed INT_MAX")
        };
        product(count, height).and_then(|area| product(area, width)).map(|size| size as usize)
    };
    let invalid = |why: &str| {
        interp.warning(format!("imageloadfont(): {why}, failing operation gracefully\n"))?;
        failed("Error reading font, invalid font header")
    };
    let mut expected = match size(fields) {
        Ok(size) => size,
        Err(why) => return invalid(why),
    };
    if expected != pixels.len() {
        let [count, first, width, height] = fields;
        fields = [count.swap_bytes(), first, width.swap_bytes(), height.swap_bytes()];
        expected = match size(fields) {
            Ok(size) => size,
            Err(why) => return invalid(why),
        };
    }
    let [count, first, width, height] = fields;
    let font = (expected == pixels.len()).then(|| Font::loaded(count, first, width, height, pixels.to_vec())).flatten();
    let Some(font) = font else { return failed("Error reading font") };
    let class = interp.require_class(b"GdFont")?;
    let object = interp.instantiate(&class)?;
    object.set_internal(Rc::new(font));
    Ok(Value::Object(object))
}
