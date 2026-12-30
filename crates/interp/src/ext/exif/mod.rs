//! The exif extension: the tags cameras and scanners put into JPEG, TIFF,
//! HEIF and WebP files, and the thumbnails kept there.
//!
//! A close port of php-src ext/exif/exif.c (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

mod ifd;
mod info;
mod scan;
mod tags;
mod text;
mod thumbnail;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::ext::standard::file::{open_with_context, read_whole, with_stream};
use crate::ext::standard::image;
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use info::*;
use std::os::unix::ffi::OsStrExt;

pub const EXTENSION: Extension = Extension {
    name: "exif",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: "",
    constants: "EXIF_USE_MBSTRING\tint\t1\n",
    ini: &[
        ("exif.encode_unicode", "ISO-8859-15"),
        ("exif.decode_unicode_motorola", "UCS-2BE"),
        ("exif.decode_unicode_intel", "UCS-2LE"),
        ("exif.encode_jis", ""),
        ("exif.decode_jis_motorola", "JIS"),
        ("exif.decode_jis_intel", "JIS"),
    ],
    owns: |name| name.starts_with("exif_"),
    start: |_| Ok(()),
    alter,
};

/// The encodings named by the settings must exist.
fn alter(interp: &Interp, name: &str, value: &[u8]) -> Result<bool> {
    if !name.starts_with("exif.") || value.is_empty() {
        return Ok(true);
    }
    let mut names = value.split(|&b| b == b',').map(<[u8]>::trim_ascii);
    let Some(unknown) = names.find(|name| !crate::ext::mbstring::is_encoding(name)) else {
        return Ok(true);
    };
    interp.warning(format!(
        "ini_set(): INI setting contains invalid encoding \"{}\"",
        String::from_utf8_lossy(unknown)
    ))?;
    interp.warning(format!("ini_set(): Illegal encoding ignored: '{}'", String::from_utf8_lossy(value)))?;
    Ok(false)
}

fn register(table: &mut Table) {
    table.add("exif_tagname", exif_tagname);
    table.add("exif_read_data", exif_read_data);
    table.add("exif_thumbnail", exif_thumbnail);
    table.add("exif_imagetype", exif_imagetype);
}

fn exif_tagname(_: &Interp, args: &mut Args) -> Result<Value> {
    let name = u32::try_from(args.int(0)).ok().and_then(|tag| tags::name("IFD", tag));
    Ok(name.map_or(Value::Bool(false), Value::str))
}

fn exif_imagetype(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0);
    let Some(stream) = open_with_context(interp, "exif_imagetype", &path, b"rb", false, &Value::Null)? else {
        return Ok(Value::Bool(false));
    };
    let data = read_whole(interp, stream)?;
    let name = String::from_utf8_lossy(&path);
    let kind = image::type_of(interp, "exif_imagetype", &name, &data)?;
    Ok(if kind == 0 { Value::Bool(false) } else { Value::Int(kind) })
}

/// The file to read: its content and what the file system knows of it.
struct Input {
    data: Vec<u8>,
    name: Option<Vec<u8>>,
    time: i64,
    size: u64,
}

impl Input {
    fn new(data: Vec<u8>, path: &[u8]) -> Input {
        let size = data.len() as u64;
        let local = path.strip_prefix(b"file://").unwrap_or(path);
        let local = crate::include::os_path(local);
        let mut input = Input { data, name: None, time: 0, size };
        if let Ok(file) = std::fs::metadata(local) {
            let modified = file.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            input.time = modified.map_or(0, |t| t.as_secs() as i64);
            input.size = file.len();
            input.name = local.file_name().map(|name| name.as_bytes().to_vec());
        }
        input
    }
}

/// Reads the first argument, a path or an open stream; `None` after a warning.
fn input(interp: &Interp, args: &mut Args) -> Result<Option<Input>> {
    let function = args.function.name.clone();
    if let Value::Resource(_) = args.get(0) {
        let resource = args.resource(0);
        let (data, path, seekable) = with_stream(interp, &function, "file", resource, |stream| {
            let old = stream.position as i64;
            let seekable = stream.seek(interp, 0, 2);
            if seekable {
                stream.seek(interp, 0, 0);
            }
            let mut data = Vec::new();
            while let Ok(more) = stream.read(interp, 8192)
                && !more.is_empty()
            {
                data.extend(more);
            }
            if seekable {
                stream.seek(interp, old, 0);
            }
            (data, stream.uri.clone(), seekable)
        })?;
        let mut input = Input::new(data, &path);
        // What cannot be sought in has no size.
        if !seekable && input.name.is_none() {
            input.size = 0;
        }
        return Ok(Some(input));
    }
    let path = args.str(0);
    if path.is_empty() {
        return Err(interp.value_error(&format!("{function}(): Argument #1 ($file) must not be empty")));
    }
    if path.contains(&0) {
        return Err(interp.value_error(&format!("{function}(): Argument #1 ($file) must not contain any null bytes")));
    }
    // Of why it could not be opened only `open_basedir` is told.
    let local = !path.windows(3).any(|part| part == b"://");
    if local && !basedir::allowed(interp, &function, &path)? {
        interp.warning(format!("{function}(): Unable to open file"))?;
        return Ok(None);
    }
    let mut opened = None;
    interp.silenced(|| {
        opened = open_with_context(interp, &function, &path, b"rb", false, &Value::Null)?;
        Ok(())
    })?;
    let Some(stream) = opened else {
        interp.warning(format!("{function}(): Unable to open file"))?;
        return Ok(None);
    };
    let data = read_whole(interp, stream)?;
    if std::fs::metadata(crate::include::os_path(&path)).is_ok_and(|found| !found.is_file()) {
        interp.warning(format!("{function}(): Not a file"))?;
        return Ok(None);
    }
    Ok(Some(Input::new(data, &path)))
}

fn encodings(interp: &Interp) -> Encodings {
    let get = |name| interp.ini.get(name).unwrap_or_default();
    Encodings {
        unicode: get("exif.encode_unicode"),
        unicode_motorola: get("exif.decode_unicode_motorola"),
        unicode_intel: get("exif.decode_unicode_intel"),
        jis: get("exif.encode_jis"),
        jis_motorola: get("exif.decode_jis_motorola"),
        jis_intel: get("exif.decode_jis_intel"),
    }
}

/// Reads the whole of an image; false if it is none that can be read.
fn scan_input(info: &mut Info, input: &Input, thumbnail: bool) -> Result<bool> {
    info.read_thumbnail = thumbnail;
    info.encodings = encodings(info.interp);
    let read = scan::file(info);
    std::mem::replace(&mut info.thrown, Ok(()))?;
    Ok(read && input.data.len() >= 2)
}

fn exif_read_data(interp: &Interp, args: &mut Args) -> Result<Value> {
    let needed = match args.non_null(1) {
        Some(_) => required(&args.str(1)),
        None => 0,
    };
    let nested = args.len() > 2 && args.bool(2);
    let read_thumbnail = args.len() > 3 && args.bool(3);
    let Some(input) = input(interp, args)? else {
        return Ok(Value::Bool(false));
    };
    let mut info = Info::new(interp, "exif_read_data", &input.data, input.size);
    let read = scan_input(&mut info, &input, read_thumbnail)?;
    let found: Vec<&str> = (0..SECTIONS.len()).filter(|i| info.found & 1 << i != 0).map(|i| SECTIONS[i]).collect();
    info.found |= 1 << COMPUTED | 1 << FILE;
    if !read || (needed != 0 && needed & info.found == 0) {
        return Ok(Value::Bool(false));
    }

    if let Some(name) = &input.name {
        info.add_text(FILE, "FileName", name);
    }
    info.add_int(FILE, "FileDateTime", input.time);
    info.add_int(FILE, "FileSize", input.size as i64);
    info.add_int(FILE, "FileType", info.file_type);
    info.add_text(FILE, "MimeType", image::mime_type(info.file_type).as_bytes());
    let found = if found.is_empty() { String::new() } else { found.join(", ") };
    info.add_text(FILE, "SectionsFound", found.as_bytes());
    computed(&mut info, read_thumbnail);

    let mut out = Array::new();
    let order = [FILE, COMPUTED, ANY_TAG, IFD0, THUMBNAIL, COMMENT, EXIF, GPS, INTEROP, APP12, WINXP, MAKERNOTE];
    for section in order {
        let own = nested || matches!(section, COMPUTED | THUMBNAIL | COMMENT);
        info.section_to(&mut out, section, own);
    }
    std::mem::replace(&mut info.thrown, Ok(()))?;
    Ok(Value::array(out))
}

/// The sections a comma or space separated list names, one bit each.
fn required(list: &[u8]) -> u32 {
    list.split(|&b| b == b',' || b == b' ')
        .filter_map(|name| SECTIONS.iter().position(|section| section.as_bytes() == name))
        .fold(0, |bits, i| bits | 1 << i)
}

/// The section of what is worked out from the tags.
fn computed(info: &mut Info, with_thumbnail: bool) {
    let add = |info: &mut Info, name: &str, value: String| info.add_text(COMPUTED, name, value.as_bytes());
    if info.width > 0 && info.height > 0 {
        add(info, "html", format!("width=\"{}\" height=\"{}\"", info.width, info.height));
        info.add_int(COMPUTED, "Height", i64::from(info.height));
        info.add_int(COMPUTED, "Width", i64::from(info.width));
    }
    info.add_int(COMPUTED, "IsColor", i64::from(info.is_color));
    if let Some(motorola) = info.motorola {
        info.add_int(COMPUTED, "ByteOrderMotorola", i64::from(motorola));
    }
    if info.ccd_width != 0.0 {
        add(info, "CCDWidth", format!("{}mm", info.ccd_width as i32));
    }
    if info.exposure > 0.0 {
        let reciprocal = 0.5 + 1.0 / info.exposure;
        let seconds = f64::from(info.exposure);
        if info.exposure <= 0.5 && reciprocal < i32::MAX as f32 {
            add(info, "ExposureTime", format!("{seconds:.3} s (1/{})", reciprocal as i32));
        } else {
            add(info, "ExposureTime", format!("{seconds:.3} s"));
        }
    }
    if info.aperture != 0.0 {
        add(info, "ApertureFNumber", format!("f/{:.1}", info.aperture));
    }
    if info.distance < 0.0 {
        add(info, "FocusDistance", "Infinite".to_string());
    } else if info.distance != 0.0 {
        add(info, "FocusDistance", format!("{:.2}m", info.distance));
    }
    if let Some((comment, encoding)) = info.user_comment.take() {
        info.add_buffer(COMPUTED, "UserComment", comment);
        if let Some(encoding) = encoding.filter(|e| !e.is_empty()) {
            info.add_text(COMPUTED, "UserCommentEncoding", &encoding);
        }
    }
    let copyright = [
        ("Copyright", info.copyright.take()),
        ("Copyright.Photographer", info.photographer.take()),
        ("Copyright.Editor", info.editor.take()),
    ];
    for (name, value) in copyright {
        if let Some(value) = value {
            info.add_text(COMPUTED, name, &value);
        }
    }
    for (tag, value) in std::mem::take(&mut info.windows) {
        info.add_text(WINXP, tags::name("IFD", tag).unwrap_or("UndefinedTag"), &value);
    }
    if info.thumbnail.size != 0 {
        if with_thumbnail {
            // Without the picture the entry is null.
            let data = info.thumbnail.data.clone().unwrap_or_default();
            info.add_buffer(THUMBNAIL, "THUMBNAIL", data);
        }
        if info.thumbnail.width == 0 || info.thumbnail.height == 0 {
            thumbnail::measure(info);
        }
        info.add_int(COMPUTED, "Thumbnail.FileType", info.thumbnail.filetype);
        info.add_text(COMPUTED, "Thumbnail.MimeType", image::mime_type(info.thumbnail.filetype).as_bytes());
    }
    if info.thumbnail.width != 0 && info.thumbnail.height != 0 {
        info.add_int(COMPUTED, "Thumbnail.Height", info.thumbnail.height as i64);
        info.add_int(COMPUTED, "Thumbnail.Width", info.thumbnail.width as i64);
    }
}

fn exif_thumbnail(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(input) = input(interp, args)? else {
        return Ok(Value::Bool(false));
    };
    let mut info = Info::new(interp, "exif_thumbnail", &input.data, input.size);
    if !scan_input(&mut info, &input, true)? || info.thumbnail.data.as_ref().is_none_or(Vec::is_empty) {
        return Ok(Value::Bool(false));
    }
    if args.len() > 1 && (info.thumbnail.width == 0 || info.thumbnail.height == 0) && !thumbnail::measure(&mut info) {
        (info.thumbnail.width, info.thumbnail.height) = (0, 0);
    }
    std::mem::replace(&mut info.thrown, Ok(()))?;
    let facts = [info.thumbnail.width as i64, info.thumbnail.height as i64, info.thumbnail.filetype];
    for (index, fact) in (1..args.len().min(4)).zip(facts) {
        let old = args.cell(index).replace(Value::Int(fact));
        drop(old);
    }
    Ok(Value::str(info.thumbnail.data.take().unwrap_or_default()))
}
