//! What has been read from one image: the values by section and the facts that
//! the computed section is worked out from.
//!
//! Follows `ext/exif/exif.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};

pub const FILE: usize = 0;
pub const COMPUTED: usize = 1;
pub const ANY_TAG: usize = 2;
pub const IFD0: usize = 3;
pub const THUMBNAIL: usize = 4;
pub const COMMENT: usize = 5;
pub const EXIF: usize = 7;
pub const GPS: usize = 9;
pub const INTEROP: usize = 10;
pub const APP12: usize = 11;
pub const WINXP: usize = 12;
pub const MAKERNOTE: usize = 13;
pub const SECTIONS: [&str; 14] = [
    "FILE", "COMPUTED", "ANY_TAG", "IFD0", "THUMBNAIL", "COMMENT", "APP0", "EXIF", "FPIX", "GPS", "INTEROP", "APP12",
    "WINXP", "MAKERNOTE",
];

pub const BYTE: u16 = 1;
pub const STRING: u16 = 2;
pub const USHORT: u16 = 3;
pub const ULONG: u16 = 4;
pub const URATIONAL: u16 = 5;
pub const SBYTE: u16 = 6;
pub const UNDEFINED: u16 = 7;
pub const SSHORT: u16 = 8;
pub const SLONG: u16 = 9;
pub const SRATIONAL: u16 = 10;
pub const SINGLE: u16 = 11;
pub const DOUBLE: u16 = 12;
pub const IFD: u16 = 13;
const BYTES_PER_FORMAT: [usize; 14] = [0, 1, 1, 2, 4, 8, 1, 1, 2, 4, 8, 4, 8, 1];

/// The number of bytes of one value of a format.
pub fn width(format: u16) -> usize {
    BYTES_PER_FORMAT.get(usize::from(format)).copied().unwrap_or(0)
}

/// The tag of values that did not come from a directory.
pub const NO_TAG: u32 = 0xffff_ffff;

pub const UNKNOWN_TYPE: i64 = 0;
pub const JPEG: i64 = 2;
pub const TIFF_II: i64 = 7;
pub const TIFF_MM: i64 = 8;
pub const WEBP: i64 = 18;
pub const HEIF: i64 = 20;

#[derive(Clone)]
pub enum Data {
    /// A text, or bytes that are shown as one.
    Bytes(Vec<u8>),
    /// Numbers as pairs; the second is the denominator of a rational.
    Numbers(Vec<(u32, u32)>),
    Floats(Vec<f64>),
}

pub struct Entry {
    pub name: Vec<u8>,
    pub tag: u32,
    pub format: u16,
    pub length: usize,
    pub data: Data,
}

#[derive(Default)]
pub struct Thumbnail {
    pub filetype: i64,
    pub width: u64,
    pub height: u64,
    pub size: u64,
    pub offset: u64,
    pub data: Option<Vec<u8>>,
}

/// The settings that say how texts are converted.
#[derive(Default)]
pub struct Encodings {
    pub unicode: Vec<u8>,
    pub unicode_motorola: Vec<u8>,
    pub unicode_intel: Vec<u8>,
    pub jis: Vec<u8>,
    pub jis_motorola: Vec<u8>,
    pub jis_intel: Vec<u8>,
}

pub struct Info<'a> {
    pub interp: &'a Interp,
    pub function: &'a str,
    /// The whole file.
    pub file: &'a [u8],
    /// The size the file system gives, or that of the stream.
    pub size: u64,
    pub file_type: i64,
    pub motorola: Option<bool>,
    pub width: i32,
    pub height: i32,
    pub is_color: i32,
    pub make: Option<Vec<u8>>,
    pub model: Option<Vec<u8>>,
    pub aperture: f32,
    pub exposure: f32,
    pub focalplane_units: f64,
    pub focalplane_x_res: f64,
    pub ccd_width: f32,
    pub image_width: u64,
    pub distance: f32,
    /// The comment and the name of its encoding.
    pub user_comment: Option<(Vec<u8>, Option<Vec<u8>>)>,
    pub copyright: Option<Vec<u8>>,
    pub photographer: Option<Vec<u8>>,
    pub editor: Option<Vec<u8>>,
    pub windows: Vec<(u32, Vec<u8>)>,
    pub thumbnail: Thumbnail,
    pub found: u32,
    pub sections: [Vec<Entry>; 14],
    pub read_thumbnail: bool,
    pub nesting: usize,
    pub tags: usize,
    errors: usize,
    pub encodings: Encodings,
    /// What the error handler threw at a warning, which ends the reading.
    pub thrown: Result<()>,
}

/// The bytes before the first zero.
pub fn text(bytes: &[u8]) -> &[u8] {
    bytes.split(|&b| b == 0).next().unwrap_or_default()
}

impl<'a> Info<'a> {
    pub fn new(interp: &'a Interp, function: &'a str, file: &'a [u8], size: u64) -> Self {
        Info {
            interp,
            function,
            file,
            size,
            file_type: UNKNOWN_TYPE,
            motorola: None,
            width: 0,
            height: 0,
            is_color: 0,
            make: None,
            model: None,
            aperture: 0.0,
            exposure: 0.0,
            focalplane_units: 0.0,
            focalplane_x_res: 0.0,
            ccd_width: 0.0,
            image_width: 0,
            distance: 0.0,
            user_comment: None,
            copyright: None,
            photographer: None,
            editor: None,
            windows: Vec::new(),
            thumbnail: Thumbnail::default(),
            found: 0,
            sections: Default::default(),
            read_thumbnail: false,
            nesting: 0,
            tags: 0,
            errors: 0,
            encodings: Encodings::default(),
            thrown: Ok(()),
        }
    }

    /// Raises a warning or a notice, the first ten of them.
    fn report(&mut self, message: &str, notice: bool) {
        self.errors += 1;
        let message = match self.errors {
            ..=10 => message,
            11 => "Further exif parsing errors have been suppressed",
            _ => return,
        };
        let message = format!("{}(): {message}", self.function);
        let raised = if notice { self.interp.notice(message) } else { self.interp.warning(message) };
        if self.thrown.is_ok() {
            self.thrown = raised;
        }
    }

    pub fn warning(&mut self, message: impl AsRef<str>) {
        self.report(message.as_ref(), false);
    }

    pub fn notice(&mut self, message: impl AsRef<str>) {
        self.report(message.as_ref(), true);
    }

    /// The byte at a place in the file; zero past the end.
    pub fn byte(&self, at: usize) -> u8 {
        self.file.get(at).copied().unwrap_or(0)
    }

    pub fn number(&self, at: usize, bytes: usize, motorola: bool) -> u64 {
        let mut value = 0;
        for i in 0..bytes {
            let place = if motorola { i } else { bytes - 1 - i };
            value = value << 8 | u64::from(self.byte(at.saturating_add(place)));
        }
        value
    }

    pub fn u16(&self, at: usize) -> u16 {
        self.number(at, 2, self.motorola == Some(true)) as u16
    }

    pub fn u32(&self, at: usize) -> u32 {
        self.number(at, 4, self.motorola == Some(true)) as u32
    }

    fn push(&mut self, section: usize, entry: Entry) {
        self.sections[section].push(entry);
        self.found |= 1 << section;
    }

    /// Adds the value of a directory entry: `length` values of the format,
    /// which are the `bytes`.
    pub fn add_tag(&mut self, section: usize, name: &[u8], tag: u32, format: u16, mut length: usize, bytes: &[u8]) {
        let mut tag = tag;
        let motorola = self.motorola == Some(true);
        let number = |at: usize, count: usize| {
            let part = bytes.get(at..at + count).unwrap_or_default();
            let fold = |sum: u64, &b: &u8| sum << 8 | u64::from(b);
            if motorola { part.iter().fold(0, fold) } else { part.iter().rev().fold(0, fold) }
        };
        let data = match format {
            STRING => {
                let value = bytes.get(..length.min(bytes.len())).map(text).unwrap_or_default();
                length = value.len();
                Data::Bytes(value.to_vec())
            }
            USHORT | ULONG | URATIONAL | SSHORT | SLONG | SRATIONAL => {
                let size = width(format);
                let rational = matches!(format, URATIONAL | SRATIONAL);
                Data::Numbers(
                    (0..length.min(bytes.len() / size))
                        .map(|i| match format {
                            USHORT => (number(i * size, 2) as u32, 0),
                            SSHORT => (i32::from(number(i * size, 2) as u16 as i16) as u32, 0),
                            _ if rational => (number(i * size, 4) as u32, number(i * size + 4, 4) as u32),
                            _ => (number(i * size, 4) as u32, 0),
                        })
                        .collect(),
                )
            }
            SINGLE => Data::Floats(
                // Floating values are read as Intel's whatever the file says.
                (0..length.min(bytes.len() / 4))
                    .map(|i| f64::from(f32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap_or_default())))
                    .collect(),
            ),
            DOUBLE => Data::Floats(
                (0..length.min(bytes.len() / 8))
                    .map(|i| f64::from_le_bytes(bytes[i * 8..i * 8 + 8].try_into().unwrap_or_default()))
                    .collect(),
            ),
            _ => {
                if !matches!(format, BYTE | SBYTE | UNDEFINED) {
                    tag = u32::from(UNDEFINED);
                }
                if length > bytes.len() {
                    let message = format!("length > value_len: {length} > {}", bytes.len());
                    self.warning(message);
                    length = 0;
                }
                let mut value = bytes.get(..length).unwrap_or_default();
                // TAG_MAKER_NOTE is a text to PHP.
                if tag == 0x927c {
                    value = text(value);
                    length = value.len();
                }
                Data::Bytes(value.to_vec())
            }
        };
        self.push(section, Entry { name: name.to_vec(), tag, format, length, data });
    }

    pub fn add_int(&mut self, section: usize, name: &str, value: i64) {
        let data = Data::Numbers(vec![(value as u32, 0)]);
        self.push(section, Entry { name: name.into(), tag: NO_TAG, format: SLONG, length: 1, data });
    }

    pub fn add_text(&mut self, section: usize, name: &str, value: &[u8]) {
        let data = Data::Bytes(text(value).to_vec());
        self.push(section, Entry { name: name.into(), tag: NO_TAG, format: STRING, length: 1, data });
    }

    /// Adds bytes that may hold zeros.
    pub fn add_buffer(&mut self, section: usize, name: &str, value: Vec<u8>) {
        let length = value.len();
        self.push(section, Entry { name: name.into(), tag: NO_TAG, format: UNDEFINED, length, data: Data::Bytes(value) });
    }

    /// Writes the section into `out`, or into an array of its own in it.
    pub fn section_to(&self, out: &mut Array, section: usize, nested: bool) {
        let entries = &self.sections[section];
        if entries.is_empty() {
            return;
        }
        let mut own = Array::new();
        let into = if nested { &mut own } else { &mut *out };
        let mut comment = 0;
        for entry in entries {
            let value = if entry.length == 0 { Value::Null } else { value(entry) };
            if section == COMMENT && entry.format == STRING && entry.length != 0 {
                into.set(Key::Int(comment), value);
                comment += 1;
            } else {
                into.set(Key::from_bytes(&entry.name), value);
            }
        }
        if nested {
            out.set(Key::from(SECTIONS[section]), Value::array(own));
        }
    }
}

fn value(entry: &Entry) -> Value {
    let one = |values: Vec<Value>| {
        if entry.length > 1 {
            let mut list = Array::new();
            for value in values {
                list.push(value);
            }
            Value::array(list)
        } else {
            values.into_iter().next().unwrap_or(Value::Null)
        }
    };
    match &entry.data {
        Data::Bytes(bytes) => Value::str(bytes.clone()),
        Data::Floats(values) => one(values.iter().map(|&v| Value::Float(v)).collect()),
        Data::Numbers(values) => one(values
            .iter()
            .map(|&(number, denominator)| match entry.format {
                URATIONAL => Value::str(format!("{number}/{denominator}")),
                SRATIONAL => Value::str(format!("{}/{}", number as i32, denominator as i32)),
                _ => Value::Int(i64::from(number as i32)),
            })
            .collect()),
    }
}
