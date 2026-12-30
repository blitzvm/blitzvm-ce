//! Recognising a file by what is in it: the common formats of web
//! applications, named as libmagic names them.

use super::cdf;
use super::text::{self, Encoding};

/// What a file is.
pub struct Found {
    pub mime: &'static str,
    pub description: String,
    /// The endings such a file has, "/" between them.
    pub extensions: &'static str,
    pub encoding: Encoding,
}

impl Found {
    /// The creator and type codes of an Apple file, as `FILEINFO_APPLE` says
    /// them.
    pub fn apple(&self) -> &'static str {
        match self.mime {
            "image/gif" => "8BIMGIFf",
            "image/jpeg" => "8BIMJPEG",
            "image/bmp" => "????BMPp",
            "image/x-tga" => "????TPIC",
            "application/vnd.ms-powerpoint" => "????PPT3",
            _ => "UNKNUNKN",
        }
    }
}

type Known = Option<(&'static str, String, &'static str)>;

fn known(mime: &'static str, description: impl Into<String>, extensions: &'static str) -> Known {
    Some((mime, description.into(), extensions))
}

/// `json`: the whole is a JSON object or array.
pub fn detect(data: &[u8], json: bool) -> Found {
    // Text is judged by its start (`FILE_ENCODING_MAX`).
    let start = &data[..data.len().min(64 * 1024)];
    let encoding = text::encoding(start);
    // NUL bytes at the end do not make text anything else, though they name
    // the encoding.
    let end = start.iter().rposition(|&b| b != 0).map_or(0, |at| at + 1);
    // In the wider encodings they are part of the characters.
    let trimmed = if encoding.is_wide() { start } else { &start[..end] };
    let written = text::encoding(trimmed);
    let found = match data.len() {
        0 => known("application/x-empty", "empty", "???"),
        1 => known("application/octet-stream", "very short file (no magic)", "???"),
        _ => binary(data).or_else(|| text::is_readable(trimmed, written).then(|| textual(trimmed, written, json))),
    };
    let (mime, description, extensions) =
        found.unwrap_or_else(|| ("application/octet-stream", "data".to_string(), "???"));
    // A file too short to judge has no encoding.
    let encoding = if data.len() < 2 { Encoding::Binary } else { encoding };
    Found { mime, description, extensions, encoding }
}

fn number(data: &[u8], at: usize, bytes: usize, big: bool) -> u64 {
    let Some(part) = data.get(at..at + bytes) else {
        return 0;
    };
    let add = |total: u64, &b: &u8| total << 8 | u64::from(b);
    if big { part.iter().fold(0, add) } else { part.iter().rev().fold(0, add) }
}

/// What libmagic knows without a database, before it tries one: tar, JSON, CSV
/// and compound documents.
pub fn builtin(data: &[u8], encoding: Encoding, json: bool, compound: bool) -> Option<(&'static str, String)> {
    if data.get(257..262) == Some(b"ustar") {
        return Some(("application/x-tar", "POSIX tar archive".to_string()));
    }
    if tar_header(data) {
        return Some(("application/x-tar", "tar archive".to_string()));
    }
    if json {
        return Some(("application/json", "JSON text data".to_string()));
    }
    if encoding != Encoding::Binary && text::is_csv(data) {
        let what = match encoding {
            Encoding::Ascii => "CSV ASCII text",
            _ => "CSV Unicode text, UTF-8 text",
        };
        return Some(("text/csv", what.to_string()));
    }
    cdf::describe(data).filter(|_| compound).map(|document| (document.mime, document.description))
}

/// Formats told apart by fixed bytes.
fn binary(data: &[u8]) -> Known {
    let at = |offset: usize, magic: &[u8]| data.get(offset..).is_some_and(|d| d.starts_with(magic));
    let is = |magic: &[u8]| data.starts_with(magic);
    let le16 = |offset| number(data, offset, 2, false);
    let le32 = |offset| number(data, offset, 4, false);
    if let Some(document) = cdf::describe(data) {
        let extensions = match document.mime {
            "application/vnd.ms-powerpoint" => "ppt/pps/pot",
            _ => "???",
        };
        return known(document.mime, document.description, extensions);
    }
    if is(b"\x89PNG\r\n\x1a\n") {
        return png(data);
    }
    if is(b"GIF87a") || is(b"GIF89a") {
        let version = String::from_utf8_lossy(&data[3..6]);
        let text = format!("GIF image data, version {version}, {} x {}", le16(6), le16(8));
        return known("image/gif", text, "gif");
    }
    if is(b"\xff\xd8\xff") {
        return jpeg(data);
    }
    if is(b"BM") && matches!(le32(14), 12 | 40 | 52 | 56 | 64 | 108 | 124) {
        return known("image/bmp", "PC bitmap", "bmp");
    }
    if is(b"RIFF") {
        return match data.get(8..12) {
            Some(b"WEBP") => known("image/webp", "RIFF (little-endian) data, Web/P image", "webp"),
            Some(b"WAVE") => known("audio/x-wav", "RIFF (little-endian) data, WAVE audio", "wav"),
            Some(b"AVI ") => known("video/x-msvideo", "RIFF (little-endian) data, AVI", "avi"),
            _ => known("application/octet-stream", "RIFF (little-endian) data", "???"),
        };
    }
    if is(b"\0\0\x01\0") && le16(4) > 0 {
        return known("image/vnd.microsoft.icon", format!("MS Windows icon resource - {} icon", le16(4)), "ico");
    }
    if is(b"II*\0") || is(b"MM\0*") {
        let order = if is(b"II") { "little" } else { "big" };
        return known("image/tiff", format!("TIFF image data, {order}-endian"), "tif/tiff");
    }
    if at(4, b"ftyp") {
        return iso_media(data.get(8..12).unwrap_or_default());
    }
    if is(b"8BPS") {
        return known("image/vnd.adobe.photoshop", "Adobe Photoshop Image", "psd");
    }
    if is(b"%PDF-") {
        let version: String = data[5..].iter().take(3).map(|&b| char::from(b)).collect();
        return known("application/pdf", format!("PDF document, version {version}"), "pdf");
    }
    if is(b"%!PS-Adobe-") {
        let level = data.get(11..14).map_or_else(Default::default, String::from_utf8_lossy);
        let text = format!("PostScript document text conforming DSC level {level}");
        return known("application/postscript", text, "ps");
    }
    if is(b"{\\rtf") {
        return known("text/rtf", "Rich Text Format data", "rtf");
    }
    if is(b"PK\x03\x04") {
        return zip(data);
    }
    if is(b"PK\x05\x06") {
        return known("application/zip", "Zip archive data (empty)", "zip");
    }
    if is(b"\x1f\x8b") {
        return known("application/gzip", "gzip compressed data", "gz/tgz");
    }
    if is(b"BZh") && data.get(3).is_some_and(u8::is_ascii_digit) {
        let text = format!("bzip2 compressed data, block size = {}00k", char::from(data[3]));
        return known("application/x-bzip2", text, "bz2");
    }
    if is(b"\xfd7zXZ\0") {
        return known("application/x-xz", "XZ compressed data", "xz");
    }
    if is(b"\x28\xb5\x2f\xfd") {
        return known("application/zstd", "Zstandard compressed data (v0.8+)", "zst");
    }
    if is(b"7z\xbc\xaf\x27\x1c") {
        return known("application/x-7z-compressed", "7-zip archive data", "7z/cb7");
    }
    if is(b"Rar!\x1a\x07") {
        return known("application/vnd.rar", "RAR archive data", "rar/cbr");
    }
    if at(257, b"ustar") {
        return known("application/x-tar", "POSIX tar archive", "tar");
    }
    if tar_header(data) {
        return known("application/x-tar", "tar archive", "tar");
    }
    if is(b"ID3") {
        let text = format!("Audio file with ID3 version 2.{}.{}", data.get(3)?, data.get(4)?);
        return known("audio/mpeg", text, "mp3");
    }
    if data.len() > 3 && data[0] == 0xff && matches!(data[1], 0xfb | 0xfa | 0xf3 | 0xf2) && data[2] >> 4 != 15 {
        return known("audio/mpeg", "MPEG ADTS, layer III", "mp3");
    }
    if is(b"OggS") {
        return known("audio/ogg", "Ogg data", "oga/ogg");
    }
    if is(b"fLaC") {
        return known("audio/flac", "FLAC audio bitstream data", "flac");
    }
    if is(b"\x1a\x45\xdf\xa3") {
        let start = &data[..data.len().min(4096)];
        return match start.windows(4).any(|w| w == b"webm") {
            true => known("video/webm", "WebM", "webm"),
            false => known("video/x-matroska", "Matroska data", "mkv"),
        };
    }
    for (magic, mime, description, extensions) in [
        (&b"wOFF"[..], "font/woff", "Web Open Font Format", "woff"),
        (b"wOF2", "font/woff2", "Web Open Font Format (Version 2)", "woff2"),
        (b"OTTO", "application/vnd.ms-opentype", "OpenType font data", "???"),
        (b"SQLite format 3\0", "application/vnd.sqlite3", "SQLite 3.x database", "sqlite/sqlite3/db/dbe"),
        (b"\0asm", "application/octet-stream", "WebAssembly (wasm) binary module", "???"),
        (b"\x7fELF", "application/x-executable", "ELF", "???"),
        (b"MZ", "application/x-dosexec", "MS-DOS executable", "exe/com"),
    ] {
        if is(magic) {
            return match mime {
                "application/x-executable" => elf(data),
                _ => known(mime, description, extensions),
            };
        }
    }
    if is(b"\0\x01\0\0") || is(b"true") || is(b"typ1") {
        return sfnt(data);
    }
    targa(data)
}

fn elf(data: &[u8]) -> Known {
    let class = if data.get(4) == Some(&2) { "64-bit" } else { "32-bit" };
    let big = data.get(5) == Some(&2);
    let order = if big { "MSB" } else { "LSB" };
    let (mime, kind) = match number(data, 16, 2, big) {
        1 => ("application/x-object", "relocatable"),
        3 => ("application/x-sharedlib", "shared object"),
        4 => ("application/x-coredump", "core file"),
        _ => ("application/x-executable", "executable"),
    };
    known(mime, format!("ELF {class} {order} {kind}"), "???")
}

fn png(data: &[u8]) -> Known {
    let mut text = "PNG image data".to_string();
    if data.get(12..16) == Some(b"IHDR") && data.len() >= 29 {
        let (width, height, depth) = (number(data, 16, 4, true), number(data, 20, 4, true), data[24]);
        let color = match data[25] {
            0 => "grayscale",
            2 => "/color RGB",
            3 => " colormap",
            4 => " gray+alpha",
            6 => "/color RGBA",
            _ => "",
        };
        let color = if data[25] == 0 { format!("{depth}-bit grayscale") } else { format!("{depth}-bit{color}") };
        let interlace = if data[28] == 0 { "non-interlaced" } else { "interlaced" };
        text = format!("PNG image data, {width} x {height}, {color}, {interlace}");
    }
    known("image/png", text, "png")
}

fn jpeg(data: &[u8]) -> Known {
    let mut text = "JPEG image data".to_string();
    let mut offset = 2;
    while let Some(&[0xff, marker]) = data.get(offset..offset + 2) {
        let length = number(data, offset + 2, 2, true) as usize;
        let body = offset + 4;
        match marker {
            0xe0 if data.get(body..body + 5) == Some(b"JFIF\0") && data.len() >= body + 12 => {
                let units = match data[body + 7] {
                    0 => "aspect ratio",
                    1 => "resolution (DPI)",
                    _ => "resolution (DPCM)",
                };
                let (x, y) = (number(data, body + 8, 2, true), number(data, body + 10, 2, true));
                text.push_str(&format!(
                    ", JFIF standard {}.{:02}, {units}, density {x}x{y}, segment length {length}",
                    data[body + 5],
                    data[body + 6]
                ));
            }
            0xc0..=0xc2 if data.len() >= body + 6 => {
                let process = ["baseline", "extended sequential", "progressive"][usize::from(marker - 0xc0)];
                let (height, width) = (number(data, body + 1, 2, true), number(data, body + 3, 2, true));
                text.push_str(&format!(
                    ", {process}, precision {}, {width}x{height}, components {}",
                    data[body],
                    data[body + 5]
                ));
                break;
            }
            0xfe => {
                let end = data.len().min(offset + 2 + length);
                let comment = data.get(body..end).unwrap_or_default();
                text.push_str(&format!(", comment: \"{}\"", printable(comment)));
            }
            0xd9 | 0xda => break,
            _ => {}
        }
        offset += 2 + length;
    }
    known("image/jpeg", text, "jpeg/jpg/jpe/jfif")
}

/// TrueType and its relatives: the number of tables and the name of the
/// first (`sfnt-font` of libmagic's `fonts`).
fn sfnt(data: &[u8]) -> Known {
    let tables = number(data, 4, 2, true);
    let tag = data.get(12..16)?;
    let named = tag == b"FK  "
        || tag[..2].iter().all(u8::is_ascii_alphabetic)
            && (tag[2].is_ascii_alphabetic() || tag[2] == b'/')
            && (tag[3].is_ascii_alphanumeric() || tag[3] == b' ');
    if tables >= 47 || !named {
        return None;
    }
    let fontkit = if tag == b"FK  " { " (FontKit)" } else { "" };
    let mut text = format!("TrueType{fontkit} Font data");
    let directory = &data[12..data.len().min(12 + 432)];
    if directory.windows(4).any(|w| w == b"DSIG") {
        text.push_str(", digitally signed");
    }
    text.push_str(&format!(", {tables} tables"));
    if fontkit.is_empty() {
        text.push_str(&format!(", 1st \"{}\"", String::from_utf8_lossy(tag)));
    }
    known("font/ttf", text, "ttf/tte")
}

/// A Targa picture without a colour map: it has no magic number, so all of
/// the header must make sense.
fn targa(data: &[u8]) -> Known {
    let header = data.get(..18)?;
    let (width, height) = (number(header, 12, 2, false), number(header, 14, 2, false));
    let kind = match (header[2], header[16]) {
        (2, 15 | 16 | 24 | 32) => "RGB",
        (3, 8) => "Mono",
        (10, 15 | 16 | 24 | 32) => "RGB - RLE",
        (11, 8) => "Mono - RLE",
        _ => return None,
    };
    if header[1] != 0 || header[3..8] != [0; 5] || width == 0 || height == 0 {
        return None;
    }
    let text = format!("Targa image data - {kind} {width} x {height} x {}", header[16]);
    known("image/x-tga", text, "tga/tpic/icb/vda/vst")
}

/// A string as libmagic shows it: up to a NUL or the end of the line, what
/// does not print in octal.
fn printable(data: &[u8]) -> String {
    let mut text = String::new();
    for &byte in data.iter().take(127).take_while(|&&b| !matches!(b, 0 | b'\n' | b'\r')) {
        match byte {
            0x20..=0x7e => text.push(char::from(byte)),
            _ => text.push_str(&format!("\\{byte:03o}")),
        }
    }
    text
}

/// The brand of an ISO media file says what is in it.
fn iso_media(brand: &[u8]) -> Known {
    match brand {
        b"avif" | b"avis" => known("image/avif", "ISO Media, AVIF Image", "avif"),
        b"heic" | b"heix" => {
            known("image/heic", "ISO Media, HEIF Image HEVC Main or Main Still Picture Profile", "heic")
        }
        b"mif1" => known("image/heif", "ISO Media, HEIF Image", "heif"),
        b"qt  " => known("video/quicktime", "ISO Media, Apple QuickTime movie, Apple QuickTime (.MOV/QT)", "mov"),
        b"mp41" | b"mp42" => known("video/mp4", "ISO Media, MP4 v2 [ISO 14496-14]", "mp4"),
        b"isom" => known("video/mp4", "ISO Media, MP4 Base Media v1 [ISO 14496-12:2003]", "mp4"),
        b"M4A " => known("audio/x-m4a", "ISO Media, Apple iTunes ALAC/AAC-LC (.M4A) Audio", "m4a"),
        b"M4V " => known("video/x-m4v", "ISO Media, Apple iTunes Video (.M4V) Video", "m4v"),
        brand if brand.starts_with(b"3g") => known("video/3gpp", "ISO Media, MPEG v4 system, 3GPP", "3gp"),
        _ => known("video/mp4", "ISO Media", "mp4"),
    }
}

fn zip(data: &[u8]) -> Known {
    let name = number(data, 26, 2, false) as usize;
    let extra = number(data, 28, 2, false) as usize;
    let first = data.get(30..30 + name).unwrap_or_default();
    if first == b"mimetype" {
        let size = number(data, 18, 4, false) as usize;
        let start = 30 + name + extra;
        let kinds: [(&[u8], &'static str, &str, &'static str); 5] = [
            (b"application/hwp+zip", "application/x-hwp+zip", "Hancom HWP (Hangul Word Processor) file, HWPX", "hwpx"),
            (b"application/epub+zip", "application/epub+zip", "EPUB document", "epub"),
            (b"application/vnd.oasis.opendocument.text", "application/vnd.oasis.opendocument.text", "OpenDocument Text", "odt"),
            (b"application/vnd.oasis.opendocument.spreadsheet", "application/vnd.oasis.opendocument.spreadsheet", "OpenDocument Spreadsheet", "ods"),
            (b"application/vnd.oasis.opendocument.presentation", "application/vnd.oasis.opendocument.presentation", "OpenDocument Presentation", "odp"),
        ];
        let stored = data.get(start..start + size).unwrap_or_default();
        if let Some(&(_, mime, description, extensions)) = kinds.iter().find(|k| k.0 == stored) {
            return known(mime, description, extensions);
        }
    }
    if zip_names(data).take(4).any(|name| name.ends_with(b".nuspec")) {
        return known("application/vnd.nuget.package", "Microsoft NuGet Package", "nupkg");
    }
    // The Office formats are known by the folder of one of their first parts.
    let start = &data[..data.len().min(64 * 1024)];
    let has = |part: &[u8]| start.windows(part.len()).any(|w| w == part);
    if first == b"[Content_Types].xml" || first.starts_with(b"_rels/") || first.starts_with(b"docProps/") {
        for (folder, mime, description, extensions) in [
            (&b"word/"[..], "application/vnd.openxmlformats-officedocument.wordprocessingml.document", "Microsoft Word 2007+", "docx"),
            (b"xl/", "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "Microsoft Excel 2007+", "xlsx"),
            (b"ppt/", "application/vnd.openxmlformats-officedocument.presentationml.presentation", "Microsoft PowerPoint 2007+", "pptx"),
        ] {
            if has(folder) {
                return known(mime, description, extensions);
            }
        }
    }
    known("application/zip", "Zip archive data", "zip")
}

/// The names of the files at the start of a zip archive.
fn zip_names(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = 0;
    std::iter::from_fn(move || {
        if !data.get(at..)?.starts_with(b"PK\x03\x04") {
            return None;
        }
        let (size, length) = (number(data, at + 18, 4, false), number(data, at + 26, 2, false));
        let extra = number(data, at + 28, 2, false);
        let name = data.get(at + 30..at + 30 + length as usize)?;
        at += (30 + length + extra + size) as usize;
        Some(name)
    })
}

/// An old tar header, whose checksum holds.
fn tar_header(data: &[u8]) -> bool {
    let Some(header) = data.get(..512) else {
        return false;
    };
    let digits = header[148..156].iter().filter(|b| b.is_ascii_digit());
    let written = digits.fold(0u64, |total, &d| total * 8 + u64::from(d - b'0'));
    let sum = header.iter().enumerate().map(|(i, &b)| if (148..156).contains(&i) { 32 } else { u64::from(b) });
    header[0] != 0 && written == sum.sum::<u64>()
}

/// What kind of text it is.
fn textual(data: &[u8], encoding: Encoding, json: bool) -> (&'static str, String, &'static str) {
    let plain = |executable| text::describe(data, encoding, executable);
    if json {
        return ("application/json", "JSON text data".to_string(), "json");
    }
    if let Some((mime, what, extensions)) = script(data) {
        return (mime, format!("{what}, {}", plain(true)), extensions);
    }
    // The rules for text look at it as UTF-8.
    let decoded = text::utf8(data, encoding);
    let body = decoded.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&decoded);
    let start = body.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(0);
    let head = body[start..body.len().min(start + 4096)].to_ascii_lowercase();
    let begins = |word: &[u8]| head.starts_with(word);
    // XML says what it is in its first bytes.
    let opens = |word: &[u8]| start == 0 && head.starts_with(word);
    let holds = |word: &[u8]| head.windows(word.len()).any(|w| w == word);
    if body.starts_with(b"# Magic") {
        return ("text/x-file", format!("magic text file for file(1) cmd, {}", plain(false)), "???");
    }
    let awk = body[start..].strip_prefix(b"BEGIN").is_some_and(|rest| rest.trim_ascii_start().starts_with(b"{"));
    if awk {
        return ("text/plain", format!("awk or perl script, {}", plain(false)), "???");
    }
    if begins(b"<?php") {
        return ("text/x-php", format!("PHP script, {}", plain(false)), "php");
    }
    if opens(b"<svg") || (opens(b"<?xml") && holds(b"<svg")) {
        return ("image/svg+xml", "SVG Scalable Vector Graphics image".to_string(), "svg");
    }
    if opens(b"<?xml") {
        let version = if holds(b"version=\"1.1\"") { "1.1" } else { "1.0" };
        return ("text/xml", format!("XML {version} document, {}", plain(false)), "xml");
    }
    let tags: [&[u8]; 6] = [b"<!doctype html", b"<html", b"<head", b"<body", b"<title", b"<script"];
    if tags.iter().any(|tag| begins(tag)) {
        return ("text/html", format!("HTML document, {}", plain(false)), "html/htm");
    }
    if text::is_csv(data) {
        let what = match encoding {
            Encoding::Ascii => "CSV ASCII text",
            _ => "CSV Unicode text, UTF-8 text",
        };
        return ("text/csv", what.to_string(), "csv");
    }
    ("text/plain", plain(false), "???")
}

/// A script that says which program runs it.
fn script(data: &[u8]) -> Option<(&'static str, String, &'static str)> {
    let line = data.strip_prefix(b"#!")?.split(|&b| b == b'\n').next()?;
    let line = String::from_utf8_lossy(line);
    let mut words = line.split_whitespace();
    let mut program = words.next()?.rsplit('/').next()?;
    if program == "env" {
        program = words.find(|w| !w.starts_with('-'))?;
    }
    let (mime, what, extensions) = match program {
        "sh" | "dash" => ("text/x-shellscript", "POSIX shell script", "sh"),
        "bash" => ("text/x-shellscript", "Bourne-Again shell script", "sh/bash"),
        "php" => ("text/x-php", "PHP script", "php"),
        "node" => ("application/javascript", "Node.js script executable", "js"),
        _ if program.starts_with("python") => ("text/x-script.python", "Python script", "py"),
        _ if program.starts_with("perl") => ("text/x-perl", "Perl script text", "pl"),
        _ if program.starts_with("ruby") => ("text/x-ruby", "Ruby script", "rb"),
        _ => return None,
    };
    Some((mime, what.to_string(), extensions))
}
