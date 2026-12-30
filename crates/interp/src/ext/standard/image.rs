//! `getimagesize()` and the `image_type_to_*` functions.
//!
//! A close port of `ext/standard/image.c` of php-src 8.6, Copyright (c) The PHP
//! Group and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
//! Authors: Rasmus Lerdorf, Marcus Boerger. The reading of AVIF and HEIF boxes
//! is our own.

mod avif;
mod iptc;
#[cfg(feature = "gd")]
pub(crate) use avif::is_avif;

use super::file::{open_with_context, read_whole};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_libxml::{Attribute, Number, Reader, Request, Resource, Text};
use blitz_runtime::{Array, Key, Value};
use std::io::Read;

const GIF: i64 = 1;
const JPEG: i64 = 2;
const PNG: i64 = 3;
const SWF: i64 = 4;
const PSD: i64 = 5;
const BMP: i64 = 6;
const TIFF_II: i64 = 7;
const TIFF_MM: i64 = 8;
const JPC: i64 = 9;
const JP2: i64 = 10;
const JPX: i64 = 11;
const JB2: i64 = 12;
const SWC: i64 = 13;
const IFF: i64 = 14;
const WBMP: i64 = 15;
const XBM: i64 = 16;
const ICO: i64 = 17;
const WEBP: i64 = 18;
const AVIF: i64 = 19;
const HEIF: i64 = 20;
/// The first type an extension adds: ext/libxml's (`image_svg.c`).
const SVG: i64 = 21;

pub(super) fn register(table: &mut Table) {
    table.add("getimagesize", getimagesize);
    table.add("getimagesizefromstring", getimagesizefromstring);
    table.add("image_type_to_mime_type", image_type_to_mime_type);
    table.add("image_type_to_extension", image_type_to_extension);
    iptc::register(table);
}

pub(crate) fn mime_type(image_type: i64) -> &'static str {
    match image_type {
        GIF => "image/gif",
        JPEG => "image/jpeg",
        PNG => "image/png",
        SWF | SWC => "application/x-shockwave-flash",
        PSD => "image/psd",
        BMP => "image/bmp",
        TIFF_II | TIFF_MM => "image/tiff",
        IFF => "image/iff",
        WBMP => "image/vnd.wap.wbmp",
        JP2 => "image/jp2",
        XBM => "image/xbm",
        ICO => "image/vnd.microsoft.icon",
        WEBP => "image/webp",
        AVIF => "image/avif",
        HEIF => "image/heif",
        SVG => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

fn image_type_to_mime_type(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(mime_type(args.int(0))))
}

fn image_type_to_extension(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let extension = match args.int(0) {
        GIF => ".gif",
        JPEG => ".jpeg",
        PNG => ".png",
        SWF | SWC => ".swf",
        PSD => ".psd",
        BMP | WBMP => ".bmp",
        TIFF_II | TIFF_MM => ".tiff",
        IFF => ".iff",
        JPC => ".jpc",
        JP2 => ".jp2",
        JPX => ".jpx",
        JB2 => ".jb2",
        XBM => ".xbm",
        ICO => ".ico",
        WEBP => ".webp",
        AVIF => ".avif",
        HEIF => ".heif",
        SVG => ".svg",
        _ => return Ok(Value::Bool(false)),
    };
    let with_dot = args.len() < 2 || args.bool(1);
    Ok(Value::str(&extension[usize::from(!with_dot)..]))
}

/// The image, read from where the last read ended.
struct Source<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Source<'a> {
    fn new(data: &'a [u8]) -> Self {
        Source { data, at: 0 }
    }

    /// As many of `length` bytes as there are.
    fn up_to(&mut self, length: usize) -> &'a [u8] {
        let from = self.at.min(self.data.len());
        let to = from.saturating_add(length).min(self.data.len());
        self.at = self.at.max(to);
        &self.data[from..to]
    }

    fn exactly<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.up_to(N).try_into().ok()
    }

    fn byte(&mut self) -> Option<u8> {
        self.exactly::<1>().map(|b| b[0])
    }

    /// Past the end is a place too; before the start is not.
    fn skip(&mut self, by: i64) -> Option<()> {
        self.at = usize::try_from(i64::try_from(self.at).ok()?.checked_add(by)?).ok()?;
        Some(())
    }

    /// A big-endian number, 0 at the end of the data.
    fn number(&mut self, bytes: usize) -> u32 {
        let read = self.up_to(bytes);
        if read.len() < bytes { 0 } else { big(read) }
    }
}

fn big(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |sum, &b| sum << 8 | u32::from(b))
}

fn little(bytes: &[u8]) -> u32 {
    bytes.iter().rev().fold(0, |sum, &b| sum << 8 | u32::from(b))
}

#[derive(Default)]
struct Size {
    width: u32,
    height: u32,
    bits: u32,
    channels: u32,
}

impl Size {
    fn of(width: u32, height: u32) -> Size {
        Size { width, height, ..Size::default() }
    }
}

fn gif(source: &mut Source) -> Option<Size> {
    source.skip(3)?;
    let dim = source.exactly::<5>()?;
    let bits = if dim[4] & 0x80 != 0 { u32::from(dim[4] & 7) + 1 } else { 0 };
    Some(Size { width: little(&dim[0..2]), height: little(&dim[2..4]), bits, channels: 3 })
}

fn psd(source: &mut Source) -> Option<Size> {
    source.skip(11)?;
    let dim = source.exactly::<8>()?;
    Some(Size::of(big(&dim[4..8]), big(&dim[0..4])))
}

fn bmp(source: &mut Source) -> Option<Size> {
    source.skip(11)?;
    let dim = source.exactly::<16>()?;
    match little(&dim[0..4]) {
        12 => Some(Size { bits: u32::from(dim[11]), ..Size::of(little(&dim[4..6]), little(&dim[6..8])) }),
        size if size > 12 && (size <= 64 || size == 108 || size == 124) => {
            let height = (little(&dim[8..12]) as i32).unsigned_abs();
            Some(Size { bits: little(&dim[14..16]), ..Size::of(little(&dim[4..8]), height) })
        }
        _ => None,
    }
}

/// The frame rectangle of a movie, in twentieths of a pixel.
fn swf_frame(bytes: &[u8]) -> Size {
    let number = |from: usize, count: usize| {
        (from..from + count).fold(0i64, |sum, bit| {
            sum << 1 | i64::from(bytes.get(bit / 8).copied().unwrap_or(0) >> (7 - bit % 8) & 1)
        })
    };
    let bits = number(0, 5) as usize;
    let side = |first: usize| (number(5 + (first + 1) * bits, bits) - number(5 + first * bits, bits)) / 20;
    Size::of(side(0) as u32, side(2) as u32)
}

fn swf(source: &mut Source) -> Option<Size> {
    source.skip(5)?;
    Some(swf_frame(&source.exactly::<32>()?))
}

fn swc(source: &mut Source) -> Option<Size> {
    source.skip(5)?;
    source.exactly::<64>()?;
    let mut inflated = Vec::new();
    let packed = source.data.get(8..)?;
    // The frame is at the start; a file that is cut off still tells.
    let mut decoder = flate2::read::ZlibDecoder::new(packed).take(64);
    decoder.read_to_end(&mut inflated).ok()?;
    Some(swf_frame(&inflated))
}

fn png(source: &mut Source) -> Option<Size> {
    source.skip(8)?;
    let dim = source.exactly::<9>()?;
    Some(Size { bits: u32::from(dim[8]), ..Size::of(big(&dim[0..4]), big(&dim[4..8])) })
}

/// Reads the next JPEG marker; `None` at the end of the data.
fn jpeg_marker(interp: &Interp, function: &str, source: &mut Source) -> Result<Option<u8>> {
    let mut extraneous = 0;
    loop {
        match source.byte() {
            None => return Ok(None),
            Some(0xff) => break,
            Some(_) => extraneous += 1,
        }
    }
    if extraneous > 0 {
        interp.warning(format!("{function}(): Corrupt JPEG data: {extraneous} extraneous bytes before marker"))?;
    }
    loop {
        match source.byte() {
            None => return Ok(None),
            Some(0xff) => {}
            Some(marker) => return Ok(Some(marker)),
        }
    }
}

fn jpeg_skip(source: &mut Source) -> Option<()> {
    let length = source.number(2);
    if length < 2 {
        return None;
    }
    source.skip(i64::from(length - 2))
}

/// The frame of a JPEG file and, if asked for, its `APPn` segments.
fn jpeg(interp: &Interp, function: &str, source: &mut Source, mut info: Option<&mut Array>) -> Result<Option<Size>> {
    let mut result: Option<Size> = None;
    // The first marker's 0xFF was part of the signature.
    source.at = 2;
    loop {
        let Some(marker) = jpeg_marker(interp, function, source)? else {
            return Ok(result);
        };
        match marker {
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf if result.is_none() => {
                let length = source.number(2);
                let bits = u32::from(source.byte().unwrap_or(0));
                let height = source.number(2);
                let width = source.number(2);
                let channels = u32::from(source.byte().unwrap_or(0));
                result = Some(Size { width, height, bits, channels });
                if info.is_none() || length < 8 || source.skip(i64::from(length) - 8).is_none() {
                    return Ok(result);
                }
            }
            0xe0..=0xef if info.is_some() => {
                let length = source.number(2);
                if length < 2 {
                    return Ok(result);
                }
                let wanted = length as usize - 2;
                let segment = source.up_to(wanted);
                if segment.len() < wanted {
                    return Ok(result);
                }
                if let Some(info) = info.as_deref_mut() {
                    let key = Key::from_bytes(format!("APP{}", marker - 0xe0).as_bytes());
                    // Only the first segment of a kind is kept.
                    if info.get(&key).is_none() {
                        info.set(key, Value::str(segment));
                    }
                }
            }
            // The image data, or its end.
            0xda | 0xd9 => return Ok(result),
            _ => {
                if jpeg_skip(source).is_none() {
                    return Ok(result);
                }
            }
        }
    }
}

/// A JPEG 2000 codestream, from the byte after its first two markers' prefix.
fn jpc(interp: &Interp, function: &str, source: &mut Source) -> Result<Option<Size>> {
    if source.byte() != Some(0x51) {
        interp.warning(format!("{function}(): JPEG2000 codestream corrupt(Expected SIZ marker not found after SOC)"))?;
        return Ok(None);
    }
    source.number(2);
    source.number(2);
    let width = source.number(4);
    let height = source.number(4);
    if source.skip(24).is_none() {
        return Ok(None);
    }
    let channels = source.number(2);
    if (channels == 0 && source.at >= source.data.len()) || channels > 256 {
        return Ok(None);
    }
    let mut bits = 0;
    for _ in 0..channels {
        bits = bits.max(source.byte().map_or(0, |depth| u32::from(depth) + 1));
        source.byte();
        source.byte();
    }
    Ok(Some(Size { width, height, bits, channels }))
}

fn jp2(interp: &Interp, function: &str, source: &mut Source) -> Result<Option<Size>> {
    let mut result = None;
    loop {
        let length = source.number(4);
        let Some(kind) = source.exactly::<4>() else {
            break;
        };
        // Boxes with a 64-bit length are not handled.
        if length == 1 {
            return Ok(None);
        }
        if &kind == b"jp2c" {
            source.skip(3);
            result = jpc(interp, function, source)?;
            break;
        }
        if length as i32 <= 0 || source.skip(i64::from(length) - 8).is_none() {
            break;
        }
    }
    if result.is_none() {
        interp.warning(format!("{function}(): JP2 file has no codestreams at root level"))?;
    }
    Ok(result)
}

fn tiff(source: &mut Source, motorola: bool) -> Option<Size> {
    let number = |bytes: &[u8]| if motorola { big(bytes) } else { little(bytes) };
    let directory = number(&source.exactly::<4>()?);
    source.skip(i64::from(directory) - 8)?;
    let count = number(&source.exactly::<2>()?) as usize;
    let length = count * 12 + 4;
    let entries = source.up_to(length);
    if entries.len() < length {
        return None;
    }
    let (mut width, mut height) = (0, 0);
    for entry in entries.chunks_exact(12).take(count) {
        let value = match number(&entry[2..4]) {
            1 | 6 => u32::from(entry[8]),
            3 => number(&entry[8..10]),
            8 => number(&entry[8..10]) as u16 as i16 as u32,
            4 | 9 => number(&entry[8..12]),
            _ => continue,
        };
        match number(&entry[0..2]) {
            0x0100 | 0xa002 => width = value,
            0x0101 | 0xa003 => height = value,
            _ => {}
        }
    }
    (width != 0 && height != 0).then(|| Size::of(width, height))
}

fn iff(source: &mut Source) -> Option<Size> {
    let head = source.exactly::<8>()?;
    if &head[4..8] != b"ILBM" && &head[4..8] != b"PBM " {
        return None;
    }
    loop {
        let chunk = source.exactly::<8>()?;
        let size = i32::try_from(big(&chunk[4..8])).ok()?;
        let size = if size & 1 == 1 { size.checked_add(1)? } else { size };
        if &chunk[0..4] == b"BMHD" {
            if size < 9 {
                return None;
            }
            let header = source.exactly::<9>()?;
            let width = big(&header[0..2]) as u16 as i16;
            let height = big(&header[2..4]) as u16 as i16;
            let bits = u32::from(header[8]);
            if width > 0 && height > 0 && bits > 0 && bits < 33 {
                return Some(Size { bits, ..Size::of(width as u32, height as u32) });
            }
        } else {
            source.skip(i64::from(size))?;
        }
    }
}

fn wbmp(data: &[u8]) -> Option<Size> {
    let mut source = Source::new(data);
    if source.byte()? != 0 {
        return None;
    }
    while source.byte()? & 0x80 != 0 {}
    let mut side = || {
        let mut value = 0;
        loop {
            let byte = source.byte()?;
            value = value << 7 | u32::from(byte & 0x7f);
            if value > 2048 {
                return None;
            }
            if byte & 0x80 == 0 {
                return Some(value);
            }
        }
    };
    let (width, height) = (side()?, side()?);
    (width != 0 && height != 0).then(|| Size::of(width, height))
}

/// An X bitmap says its size in `#define name_width 1` lines.
fn xbm(data: &[u8]) -> Option<Size> {
    let (mut width, mut height) = (0, 0);
    for line in data.split(|&b| b == b'\n') {
        let Some(rest) = line.strip_prefix(b"#define") else {
            continue;
        };
        let mut words = rest.split(|b| b.is_ascii_whitespace()).filter(|w| !w.is_empty());
        let (Some(name), Some(value)) = (words.next(), words.next()) else {
            continue;
        };
        let value = value.strip_prefix(b"+").unwrap_or(value);
        let digits = value.iter().take_while(|b| b.is_ascii_digit()).count();
        let number = std::str::from_utf8(&value[..digits]).ok().and_then(|d| d.parse::<i32>().ok());
        let Some(number) = number.filter(|&n| n > 0) else {
            continue;
        };
        match name.rsplit(|&b| b == b'_').next() {
            Some(b"width") => width = number as u32,
            Some(b"height") => height = number as u32,
            _ => {}
        }
        if width != 0 && height != 0 {
            return Some(Size::of(width, height));
        }
    }
    None
}

fn ico(source: &mut Source) -> Option<Size> {
    let count = little(&source.exactly::<2>()?);
    if !(1..=255).contains(&count) {
        return None;
    }
    let mut size = Size::default();
    for _ in 0..count {
        let Some(entry) = source.exactly::<16>() else {
            break;
        };
        let bits = little(&entry[6..8]);
        if bits >= size.bits {
            size = Size { bits, ..Size::of(u32::from(entry[0]), u32::from(entry[1])) };
        }
    }
    size.width = if size.width == 0 { 256 } else { size.width };
    size.height = if size.height == 0 { 256 } else { size.height };
    Some(size)
}

fn webp(source: &mut Source) -> Option<Size> {
    let b = source.exactly::<18>()?;
    if &b[0..3] != b"VP8" {
        return None;
    }
    let (width, height) = match b[3] {
        b' ' => (little(&b[14..16]) & 0x3fff, little(&b[16..18]) & 0x3fff),
        b'L' => (
            (little(&b[9..11]) & 0x3fff) + 1,
            (u32::from(b[10] >> 6) + (u32::from(b[11]) << 2) + (u32::from(b[12] & 0xf) << 10)) + 1,
        ),
        b'X' => (little(&b[12..15]) + 1, little(&b[15..18]) + 1),
        _ => return None,
    };
    Some(Size { bits: 8, ..Size::of(width, height) })
}

/// The `IMAGETYPE_*` of a file's content, 0 if it is none of them.
#[cfg(feature = "exif")]
pub(crate) fn type_of(interp: &Interp, function: &str, name: &str, data: &[u8]) -> Result<i64> {
    image_type(interp, function, name, &mut Source::new(data))
}

/// The type the first bytes give away, leaving `source` after what told.
fn image_type(interp: &Interp, function: &str, name: &str, source: &mut Source) -> Result<i64> {
    let unreadable = |interp: &Interp| -> Result<i64> {
        interp.notice(format!("{function}(): Error reading from {name}!"))?;
        Ok(0)
    };
    let data = source.data;
    let Some(start) = source.exactly::<3>() else {
        return unreadable(interp);
    };
    match &start {
        b"GIF" => return Ok(GIF),
        [0xff, 0xd8, 0xff] => return Ok(JPEG),
        [0x89, b'P', b'N'] => {
            let Some(rest) = source.exactly::<5>() else {
                return unreadable(interp);
            };
            if &rest == b"G\r\n\x1a\n" {
                return Ok(PNG);
            }
            interp.warning(format!("{function}(): PNG file corrupted by ASCII conversion"))?;
            return Ok(0);
        }
        b"FWS" => return Ok(SWF),
        b"CWS" => return Ok(SWC),
        b"8BP" => return Ok(PSD),
        [b'B', b'M', _] => return Ok(BMP),
        [0xff, 0x4f, 0xff] => return Ok(JPC),
        b"RIF" => {
            let Some(rest) = source.exactly::<9>() else {
                return unreadable(interp);
            };
            return Ok(if &rest[5..9] == b"WEBP" { WEBP } else { 0 });
        }
        _ => {}
    }
    if source.byte().is_none() {
        return unreadable(interp);
    }
    match &data[..4] {
        b"II*\0" => return Ok(TIFF_II),
        b"MM\0*" => return Ok(TIFF_MM),
        b"FORM" => return Ok(IFF),
        b"\0\0\x01\0" => return Ok(ICO),
        _ => {}
    }
    let twelve = source.exactly::<8>().is_some();
    if twelve && data.starts_with(b"\0\0\0\x0cjP  \r\n\x87\n") {
        return Ok(JP2);
    }
    if avif::is_avif(data) {
        return Ok(AVIF);
    }
    if twelve && &data[4..8] == b"ftyp" && matches!(&data[8..12], b"mif1" | b"heic" | b"heix") {
        return Ok(HEIF);
    }
    if wbmp(data).is_some() {
        return Ok(WBMP);
    }
    if !twelve {
        return unreadable(interp);
    }
    // The X bitmap probe reads a line and copies it.
    let line = data.iter().position(|&byte| byte == b'\n').unwrap_or(data.len());
    interp.check_allocation(line)?;
    if xbm(data).is_some() {
        return Ok(XBM);
    }
    Ok(if svg(data).is_some() { SVG } else { 0 })
}

/// What the root element of an SVG document says of its size.
struct Svg {
    width: (i64, Vec<u8>),
    height: (i64, Vec<u8>),
}

/// A number with an optional unit of letters (`php_libxml_parse_dimension`).
fn dimension(text: &[u8]) -> Option<(i64, Vec<u8>)> {
    let digits = text.iter().take_while(|b| b.is_ascii_digit()).count();
    let (number, unit) = text.split_at(digits);
    if number.is_empty() || !unit.iter().all(u8::is_ascii_alphabetic) {
        return None;
    }
    let number = number.iter().fold(0i64, |n, &b| n.saturating_mul(10).saturating_add(i64::from(b - b'0')));
    Some((number, unit.to_vec()))
}

/// `php_libxml_svg_image_handle` of ext/libxml.
fn svg(data: &[u8]) -> Option<Svg> {
    /// `XML_PARSE_NOERROR | XML_PARSE_NOWARNING | XML_PARSE_NONET`
    const OPTIONS: i32 = 32 | 64 | 2048;
    const ELEMENT: i32 = 1;
    if !data.starts_with(b"<") {
        return None;
    }
    let mut refuse = |_: Request<'_>| Resource::Refuse;
    let mut reader = Reader::from_text(data.to_vec(), None, None, OPTIONS, &mut refuse)?;
    let mut nothing = |_: &mut [u8]| Some(0);
    while reader.read(&mut nothing, &mut refuse) == 1 {
        if reader.number(Number::NodeType) != ELEMENT {
            continue;
        }
        if !reader.text(Text::LocalName).eq_ignore_ascii_case(b"svg") {
            return None;
        }
        let size = |name: &[u8]| dimension(&reader.attribute(Attribute::Name(name))?);
        return Some(Svg { width: size(b"width")?, height: size(b"height")? });
    }
    None
}

/// The array of an SVG image: the units are the document's, and the HTML
/// attributes are only there for pixels.
fn svg_answer(image: Svg) -> Value {
    let pixels = |unit: &[u8]| unit.is_empty() || unit == b"px";
    let mut out = Array::new();
    out.set(Key::Int(0), Value::Int(image.width.0));
    out.set(Key::Int(1), Value::Int(image.height.0));
    out.set(Key::Int(2), Value::Int(SVG));
    if pixels(&image.width.1) && pixels(&image.height.1) {
        let attributes = format!("width=\"{}\" height=\"{}\"", image.width.0, image.height.0);
        out.set(Key::Int(3), Value::str(attributes));
    }
    out.set(Key::from("mime"), Value::str(mime_type(SVG)));
    for (key, unit) in [("width_unit", image.width.1), ("height_unit", image.height.1)] {
        let unit = if unit.is_empty() { b"px".to_vec() } else { unit };
        out.set(Key::from(key), Value::str(unit));
    }
    Value::array(out)
}

/// `php_handle_swc` inflates the whole file into one buffer when its start
/// does not inflate alone.
fn check_inflated_size(interp: &Interp, data: &[u8]) -> Result<()> {
    let Ok(limit) = u64::try_from(interp.ini.get_int("memory_limit")) else {
        return Ok(());
    };
    let packed = data.get(8..).unwrap_or_default();
    let mut decoder = flate2::read::ZlibDecoder::new(packed).take(limit.saturating_add(1));
    let size = std::io::copy(&mut decoder, &mut std::io::sink()).unwrap_or(0);
    interp.check_allocation(usize::try_from(size).unwrap_or(usize::MAX))
}

/// The array `getimagesize()` answers, or `false`.
fn measure(interp: &Interp, function: &str, name: &str, data: &[u8], info: Option<&mut Array>) -> Result<Value> {
    let mut source = Source::new(data);
    let source = &mut source;
    let kind = image_type(interp, function, name, source)?;
    if kind == SVG {
        return Ok(svg(data).map_or(Value::Bool(false), svg_answer));
    }
    if kind == SWC {
        check_inflated_size(interp, data)?;
    }
    let size = match kind {
        GIF => gif(source),
        JPEG => jpeg(interp, function, source, info)?,
        PNG => png(source),
        SWF => swf(source),
        SWC => swc(source),
        PSD => psd(source),
        BMP => bmp(source),
        TIFF_II => tiff(source, false),
        TIFF_MM => tiff(source, true),
        JPC => jpc(interp, function, source)?,
        JP2 => jp2(interp, function, source)?,
        IFF => iff(source),
        WBMP => wbmp(data),
        XBM => xbm(data),
        ICO => ico(source),
        WEBP => webp(source),
        AVIF | HEIF => avif::size(data),
        _ => None,
    };
    let Some(size) = size else {
        return Ok(Value::Bool(false));
    };
    let mut out = Array::new();
    out.set(Key::Int(0), Value::Int(i64::from(size.width)));
    out.set(Key::Int(1), Value::Int(i64::from(size.height)));
    out.set(Key::Int(2), Value::Int(kind));
    let attributes = format!("width=\"{}\" height=\"{}\"", size.width as i32, size.height as i32);
    out.set(Key::Int(3), Value::str(attributes));
    if size.bits != 0 {
        out.set(Key::from("bits"), Value::Int(i64::from(size.bits)));
    }
    if size.channels != 0 {
        out.set(Key::from("channels"), Value::Int(i64::from(size.channels)));
    }
    out.set(Key::from("mime"), Value::str(mime_type(kind)));
    out.set(Key::from("width_unit"), Value::str("px"));
    out.set(Key::from("height_unit"), Value::str("px"));
    Ok(Value::array(out))
}

/// Runs `measure`, filling `$image_info` if it was passed.
fn answer(interp: &Interp, args: &mut Args, name: &str, data: &[u8]) -> Result<Value> {
    let function = String::from_utf8_lossy(args.function.name.as_bytes()).into_owned();
    if args.len() < 2 {
        return measure(interp, &function, name, data, None);
    }
    let cell = args.cell(1);
    cell.replace(Value::array(Array::new()));
    let mut info = Array::new();
    let result = measure(interp, &function, name, data, Some(&mut info));
    cell.replace(Value::array(info));
    result
}

fn getimagesize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0);
    if path.contains(&0) {
        return Err(interp.value_error("getimagesize(): Argument #1 ($filename) must not contain any null bytes"));
    }
    if path.is_empty() {
        return Err(interp.value_error("Path must not be empty"));
    }
    let Some(stream) = open_with_context(interp, "getimagesize", &path, b"rb", true, &Value::Null)? else {
        return Ok(Value::Bool(false));
    };
    let data = read_whole(interp, stream)?;
    answer(interp, args, &String::from_utf8_lossy(&path), &data)
}

fn getimagesizefromstring(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(0);
    answer(interp, args, &String::from_utf8_lossy(&data), &data)
}
