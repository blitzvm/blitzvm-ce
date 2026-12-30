//! The image file directories: of the TIFF block inside another format, and
//! of a TIFF file itself.
//!
//! Follows `ext/exif/exif.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::info::*;
use super::tags::{self, MAKER_NOTES};
use super::text::{unicode, user_comment};

const MAX_NESTING: usize = 10;
const MAX_TAGS: usize = 1000;

const IMAGE_WIDTH: u32 = 0x0100;
const IMAGE_HEIGHT: u32 = 0x0101;
const PHOTOMETRIC_INTERPRETATION: u32 = 0x0106;
const MAKE: u32 = 0x010f;
const MODEL: u32 = 0x0110;
const STRIP_OFFSETS: u32 = 0x0111;
const STRIP_BYTE_COUNTS: u32 = 0x0117;
const SUB_IFD: u32 = 0x014a;
const JPEG_INTERCHANGE_FORMAT: u32 = 0x0201;
const JPEG_INTERCHANGE_FORMAT_LENGTH: u32 = 0x0202;
const COPYRIGHT: u32 = 0x8298;
const EXPOSURE_TIME: u32 = 0x829a;
const F_NUMBER: u32 = 0x829d;
const EXIF_IFD_POINTER: u32 = 0x8769;
const GPS_IFD_POINTER: u32 = 0x8825;
const SHUTTER_SPEED: u32 = 0x9201;
const APERTURE: u32 = 0x9202;
const MAX_APERTURE: u32 = 0x9205;
const SUBJECT_DISTANCE: u32 = 0x9206;
const MAKER_NOTE: u32 = 0x927c;
const USER_COMMENT: u32 = 0x9286;
const XP_TITLE: u32 = 0x9c9b;
const XP_SUBJECT: u32 = 0x9c9f;
const COMPRESSED_IMAGE_WIDTH: u32 = 0xa002;
const COMPRESSED_IMAGE_HEIGHT: u32 = 0xa003;
const INTEROP_IFD_POINTER: u32 = 0xa005;
const FOCALPLANE_X_RES: u32 = 0xa20e;
const FOCALPLANE_RESOLUTION_UNIT: u32 = 0xa210;

/// The part of the file that a block's offsets reach.
#[derive(Clone, Copy)]
pub struct Block {
    /// Where offset 0 is.
    pub base: usize,
    pub start: usize,
    pub end: usize,
}

impl Block {
    /// The place of `length` bytes at `offset`, if the block holds them all.
    fn place(&self, offset: usize, length: usize) -> Option<usize> {
        let at = self.base.checked_add(offset)?;
        (at >= self.start && at.checked_add(length)? <= self.end).then_some(at)
    }

    fn holds(&self, at: usize, length: usize) -> bool {
        at >= self.start && at.checked_add(length).is_some_and(|end| end <= self.end)
    }
}

/// The table of names a section's directory uses.
fn table_of(section: usize) -> &'static str {
    match section {
        GPS => "GPS",
        INTEROP => "IOP",
        _ => "IFD",
    }
}

fn name_for_messages(table: &str, tag: u32) -> &'static str {
    tags::name(table, tag).unwrap_or("UndefinedTag")
}

/// A value as a floating number.
fn as_float(info: &Info, at: usize, format: u16) -> f64 {
    match format {
        SBYTE => f64::from(info.byte(at) as i8),
        BYTE => f64::from(info.byte(at)),
        USHORT => f64::from(info.u16(at)),
        ULONG => f64::from(info.u32(at)),
        URATIONAL => match info.u32(at + 4) {
            0 => 0.0,
            denominator => f64::from(info.u32(at)) / f64::from(denominator),
        },
        SRATIONAL => match info.u32(at + 4) as i32 {
            0 => 0.0,
            denominator => f64::from(info.u32(at) as i32) / f64::from(denominator),
        },
        SSHORT => f64::from(info.u16(at) as i16),
        SLONG => f64::from(info.u32(at) as i32),
        SINGLE => f64::from(f32::from_bits(info.number(at, 4, false) as u32)),
        DOUBLE => f64::from_bits(info.number(at, 8, false)),
        _ => 0.0,
    }
}

/// A value as a whole number that is not negative.
fn as_size(info: &Info, at: usize, format: u16) -> u64 {
    match format {
        SBYTE => info.byte(at) as i8 as u64,
        BYTE => u64::from(info.byte(at)),
        USHORT | SSHORT => u64::from(info.u16(at)),
        ULONG => u64::from(info.u32(at)),
        URATIONAL => match info.u32(at + 4) {
            0 => 0,
            denominator => u64::from(info.u32(at) / denominator),
        },
        SRATIONAL => match info.u32(at + 4) as i32 {
            0 => 0,
            denominator => (info.u32(at) as i32).checked_div(denominator).unwrap_or(i32::MAX) as u64,
        },
        SLONG => info.u32(at) as i32 as u64,
        SINGLE | DOUBLE => as_float(info, at, format) as u64,
        _ => 0,
    }
}

/// Signed formats are read as unsigned where a size is expected.
fn unsigned(format: u16) -> u16 {
    match format {
        SBYTE => BYTE,
        SRATIONAL => URATIONAL,
        SSHORT => USHORT,
        SLONG => ULONG,
        other => other,
    }
}

/// The entry at `entry` of a directory, within the limits on directories.
/// `displacement` is where offset 0 of the block is in the file.
fn process_tag(info: &mut Info, entry: usize, block: Block, displacement: usize, section: usize, follow: bool, table: &str) -> bool {
    info.tags += 1;
    if info.tags > MAX_TAGS + 1 {
        info.warning("corrupt EXIF header: maximum IFD tag count reached");
        return false;
    }
    if info.nesting > MAX_NESTING {
        info.warning("corrupt EXIF header: maximum directory nesting level reached");
        return false;
    }
    if info.thrown.is_err() {
        return false;
    }
    info.nesting += 1;
    let done = process_entry(info, entry, block, displacement, section, follow, table);
    info.nesting -= 1;
    done
}

fn process_entry(info: &mut Info, entry: usize, block: Block, displacement: usize, section: usize, follow: bool, table: &str) -> bool {
    let tag = u32::from(info.u16(entry));
    let mut format = info.u16(entry + 2);
    let components = info.u32(entry + 4);
    if format == 0 || format > IFD {
        let name = name_for_messages(table, tag);
        info.warning(format!("Process tag(x{tag:04X}={name}): Illegal format code 0x{format:04X}, suppose BYTE"));
        format = BYTE;
    }
    let count = u64::from(components) * width(format) as u64;
    if count > i32::MAX as u64 {
        let name = name_for_messages(table, tag);
        info.warning(format!("Process tag(x{tag:04X}={name}): Illegal byte_count"));
        return false;
    }
    let count = count as usize;
    let file = info.file;
    let value = if count > 4 {
        let offset = info.u32(entry + 8) as usize;
        match block.place(offset, count) {
            Some(at) => at,
            None => {
                let size = info.size as usize;
                if count > size || offset > size - count || !matches!(info.file_type, TIFF_II | TIFF_MM | JPEG) {
                    let name = name_for_messages(table, tag);
                    info.warning(format!(
                        "Process tag(x{tag:04X}={name}): Illegal pointer offset(x{offset:04X} + x{count:04X} = x{:04X} > x{size:04X})",
                        offset + count
                    ));
                    return false;
                }
                let at = displacement + offset;
                if at + count > file.len() {
                    info.warning("Unexpected end of file reached");
                    return false;
                }
                at
            }
        }
    } else {
        entry + 8
    };
    // Short values are followed by whatever comes after them in the file.
    let available = &file[value.min(file.len())..(value + count).min(file.len())];
    info.found |= 1 << ANY_TAG;
    let non_empty = |info: &mut Info| {
        if count == 0 {
            let name = name_for_messages(table, tag);
            info.warning(format!("Process tag(x{tag:04X}={name}): Cannot be empty"));
        }
        count != 0
    };

    if section == THUMBNAIL {
        if info.thumbnail.data.is_none() {
            if !non_empty(info) {
                return false;
            }
            let number = as_size(info, value, unsigned(format));
            match tag {
                IMAGE_WIDTH | COMPRESSED_IMAGE_WIDTH => info.thumbnail.width = number,
                IMAGE_HEIGHT | COMPRESSED_IMAGE_HEIGHT => info.thumbnail.height = number,
                STRIP_OFFSETS | JPEG_INTERCHANGE_FORMAT => info.thumbnail.offset = number,
                STRIP_BYTE_COUNTS => {
                    info.thumbnail.filetype =
                        if matches!(info.file_type, TIFF_II | TIFF_MM) { info.file_type } else { TIFF_MM };
                    info.thumbnail.size = number;
                }
                JPEG_INTERCHANGE_FORMAT_LENGTH if info.thumbnail.filetype == UNKNOWN_TYPE => {
                    info.thumbnail.filetype = JPEG;
                    info.thumbnail.size = number;
                }
                _ => {}
            }
        }
    } else if section == IFD0 || section == EXIF {
        match tag {
            COPYRIGHT => {
                let first = text(available);
                if count > 1 && !first.is_empty() {
                    if first.len() < count - 1 {
                        let second = text(available.get(first.len() + 1..).unwrap_or_default());
                        info.photographer = Some(first.to_vec());
                        info.editor = Some(second.to_vec());
                        info.copyright = Some([first, b", ", second].concat());
                    } else {
                        info.copyright = Some(first.to_vec());
                    }
                }
            }
            USER_COMMENT => info.user_comment = Some(user_comment(info, available)),
            XP_TITLE..=XP_SUBJECT => {
                info.found |= 1 << WINXP;
                let converted = unicode(info, available);
                info.windows.push((tag, converted));
            }
            F_NUMBER => {
                if !non_empty(info) {
                    return false;
                }
                info.aperture = as_float(info, value, format) as f32;
            }
            APERTURE | MAX_APERTURE => {
                if info.aperture == 0.0 {
                    if !non_empty(info) {
                        return false;
                    }
                    let power = as_float(info, value, format) * f64::from(2.0_f32.ln()) * 0.5;
                    info.aperture = (power as f32).exp();
                }
            }
            SHUTTER_SPEED => {
                if info.exposure == 0.0 {
                    if !non_empty(info) {
                        return false;
                    }
                    let power = -as_float(info, value, format) * f64::from(2.0_f32.ln());
                    info.exposure = (power as f32).exp();
                }
            }
            EXPOSURE_TIME => info.exposure = -1.0,
            COMPRESSED_IMAGE_WIDTH => {
                if !non_empty(info) {
                    return false;
                }
                info.image_width = as_size(info, value, unsigned(format));
            }
            FOCALPLANE_X_RES => {
                if !non_empty(info) {
                    return false;
                }
                info.focalplane_x_res = as_float(info, value, format);
            }
            SUBJECT_DISTANCE => {
                if !non_empty(info) {
                    return false;
                }
                info.distance = as_float(info, value, format) as f32;
            }
            FOCALPLANE_RESOLUTION_UNIT => {
                if !non_empty(info) {
                    return false;
                }
                match as_size(info, value, format) {
                    // Inches, also for what should be nothing.
                    1 | 2 => info.focalplane_units = 25.4,
                    3 => info.focalplane_units = 10.0,
                    4 => info.focalplane_units = 1.0,
                    5 => info.focalplane_units = 0.001,
                    _ => {}
                }
            }
            SUB_IFD if format == IFD => info.notice("Skip SUB IFD"),
            MAKE => info.make = Some(text(available).to_vec()),
            MODEL => info.model = Some(text(available).to_vec()),
            MAKER_NOTE => {
                if !maker_note(info, value, count, block, displacement) {
                    return false;
                }
            }
            EXIF_IFD_POINTER | GPS_IFD_POINTER | INTEROP_IFD_POINTER if follow => {
                if !non_empty(info) {
                    return false;
                }
                let next = match tag {
                    EXIF_IFD_POINTER => EXIF,
                    GPS_IFD_POINTER => GPS,
                    _ => INTEROP,
                };
                info.found |= 1 << next;
                let offset = info.u32(value) as usize;
                let Some(start) = block.place(offset, 0) else {
                    info.warning("Illegal IFD Pointer");
                    return false;
                };
                if !directory(info, start, block, displacement, next, tag) {
                    return false;
                }
            }
            _ => {}
        }
    }
    let name = match tags::name(table, tag) {
        Some(name) => name.to_string(),
        None => format!("UndefinedTag:0x{tag:04X}"),
    };
    info.add_tag(section, name.as_bytes(), tag, format, components as usize, available);
    true
}

/// The note a camera's maker leaves, a directory of its own tags.
fn maker_note(info: &mut Info, at: usize, length: usize, block: Block, displacement: usize) -> bool {
    let start = info.file.get(at..).unwrap_or_default();
    let note = MAKER_NOTES.iter().find(|note| {
        info.make.as_deref() == Some(note.make)
            && note.start.is_none_or(|wanted| length < note.start_length || start.starts_with(wanted))
    });
    // Without a known maker the note is only a value.
    let Some(note) = note else { return true };
    if length < 2 || note.offset >= length - 1 {
        info.warning(format!("IFD data too short: 0x{length:04X} offset 0x{:04X}", note.offset));
        return true;
    }
    let Some(table) = note.table else { return true };
    let directory = at + note.offset;
    info.found |= 1 << MAKERNOTE;
    let order = info.motorola;
    if let Some(motorola) = note.motorola {
        info.motorola = Some(motorola);
    }
    let mut count = usize::from(info.u16(directory));
    if 2 + count * 12 > length {
        info.notice("Potentially invalid endianness, trying again with different endianness before imminent failure.");
        info.motorola = Some(info.motorola != Some(true));
        count = usize::from(info.u16(directory));
    }
    let size = 2 + count * 12;
    if size > length {
        info.warning(format!("Illegal IFD size: 2 + 0x{count:04X}*12 = 0x{size:04X} > 0x{length:04X}"));
        return false;
    }
    if note.offset > length - size {
        info.warning(format!("Illegal IFD size: 0x{:04X} > 0x{length:04X}", note.offset + size));
        return false;
    }
    let block = if note.own_offsets { Block { base: at, start: at, end: at + length } } else { block };
    for i in 0..count {
        if !process_tag(info, directory + 2 + 12 * i, block, displacement, MAKERNOTE, false, table) {
            return false;
        }
    }
    info.motorola = order;
    true
}

/// A directory of a TIFF block, and the thumbnail's if one follows.
fn directory(info: &mut Info, start: usize, block: Block, displacement: usize, section: usize, tag: u32) -> bool {
    info.found |= 1 << IFD0;
    if !block.holds(start, 2) {
        info.warning("Illegal IFD size");
        return false;
    }
    let count = usize::from(info.u16(start));
    if !block.holds(start + 2, count * 12) {
        let from = start + 2 - block.start;
        info.warning(format!(
            "Illegal IFD size: x{from:04X} + 2 + x{count:04X}*12 = x{:04X} > x{:04X}",
            from + count * 12,
            block.end - block.start
        ));
        return false;
    }
    for i in 0..count {
        if !process_tag(info, start + 2 + 12 * i, block, displacement, section, true, table_of(section)) {
            return false;
        }
    }
    let after = start + 2 + count * 12;
    if section == THUMBNAIL || !block.holds(after, 4) {
        return true;
    }
    let next = if tag != EXIF_IFD_POINTER && tag != GPS_IFD_POINTER { info.u32(after) as usize } else { 0 };
    if next != 0 {
        let Some(next) = block.place(next, 0) else {
            info.warning("Illegal IFD offset");
            return false;
        };
        if !directory(info, next, block, displacement, THUMBNAIL, 0) {
            return false;
        }
        let thumbnail = &info.thumbnail;
        if thumbnail.filetype != UNKNOWN_TYPE && thumbnail.size != 0 && thumbnail.offset != 0 && info.read_thumbnail {
            super::thumbnail::extract(info, block);
        }
    }
    true
}

/// The TIFF block of `length` bytes at `at`, as JPEG, HEIF and WebP embed it.
pub fn tiff_block(info: &mut Info, at: usize, length: usize) {
    if length < 2 {
        info.warning("Missing TIFF alignment marker");
        return;
    }
    info.motorola = match info.file.get(at..at + 2) {
        Some(b"II") => Some(false),
        Some(b"MM") => Some(true),
        _ => {
            info.warning("Invalid TIFF alignment marker");
            return;
        }
    };
    if length < 8 {
        info.warning("Invalid TIFF start (1)");
        return;
    }
    let magic = info.u16(at + 2);
    let offset = info.u32(at + 4) as usize;
    if magic != 0x2a || offset < 8 {
        info.warning("Invalid TIFF start (1)");
        return;
    }
    if offset > length {
        info.warning("Invalid IFD start");
        return;
    }
    info.found |= 1 << IFD0;
    let block = Block { base: at, start: at, end: (at + length).min(info.file.len()) };
    directory(info, at + offset, block, at, IFD0, 0);
    if info.focalplane_x_res != 0.0 {
        info.ccd_width = (info.image_width as f64 * info.focalplane_units / info.focalplane_x_res) as f32;
    }
}

/// A directory of a TIFF file, whose offsets are places in the file.
pub fn tiff_directory(info: &mut Info, offset: usize, section: usize) -> bool {
    info.tags += 1;
    if info.tags > MAX_TAGS + 1 || info.nesting > MAX_NESTING || info.thrown.is_err() {
        return false;
    }
    info.nesting += 1;
    let done = tiff_entries(info, offset, section);
    info.nesting -= 1;
    done
}

fn tiff_entries(info: &mut Info, start: usize, section: usize) -> bool {
    let size = info.size as usize;
    let table = table_of(section);
    if size < 2 || start > size - 2 {
        info.warning(format!("Error in TIFF: filesize(x{size:04X}) less than start of IFD dir(x{:04X})", start + 2));
        return false;
    }
    let count = usize::from(info.u16(start));
    let directory_size = 2 + 12 * count + 4;
    if size < directory_size || start > size - directory_size {
        info.warning(format!(
            "Error in TIFF: filesize(x{size:04X}) less than size of IFD dir(x{:04X})",
            start + directory_size
        ));
        return false;
    }
    let next = info.u32(start + directory_size - 4) as usize;
    // The values that lie right behind the directory belong to it.
    let mut ifd_size = directory_size;
    let mut value: u64 = 0;
    for i in 0..count {
        let entry = start + 2 + i * 12;
        let tag = u32::from(info.u16(entry));
        let mut format = info.u16(entry + 2);
        if format > IFD {
            let name = name_for_messages(table, tag);
            info.notice(format!(
                "Read from TIFF: tag(0x{tag:04X},{name:>12}): Illegal format code 0x{format:04X}, switching to BYTE"
            ));
            format = BYTE;
        }
        let length = u64::from(info.u32(entry + 4)) * width(format) as u64;
        if length > i32::MAX as u64 {
            info.warning(format!("Read from TIFF: entry length of {length} exceeds INT32_MAX"));
            return false;
        }
        if length <= 4 {
            match format {
                USHORT => value = u64::from(info.u16(entry + 8)),
                SSHORT => value = i64::from(info.u16(entry + 8) as i16) as u64,
                ULONG => value = u64::from(info.u32(entry + 8)),
                SLONG => value = i64::from(info.u32(entry + 8) as i32) as u64,
                _ => {}
            }
            match tag {
                IMAGE_WIDTH | COMPRESSED_IMAGE_WIDTH => info.width = value as i32,
                IMAGE_HEIGHT | COMPRESSED_IMAGE_HEIGHT => info.height = value as i32,
                PHOTOMETRIC_INTERPRETATION => match value {
                    // Black or white is zero, transparency mask.
                    0 | 1 | 4 => info.is_color = 0,
                    // RGB, palette, separated, YCbCr, CIE Lab.
                    2 | 3 | 5 | 6 | 8 => info.is_color = 1,
                    _ => {}
                },
                _ => {}
            }
        } else {
            let at = info.u32(entry + 8) as u64;
            if length + at > i32::MAX as u64 {
                info.warning(format!(
                    "Read from TIFF: entry length of {length} exceeds INT32_MAX when combined with entry offset"
                ));
                return false;
            }
            let (at, length) = (at as usize, length as usize);
            if at + length > start + ifd_size && at == start + ifd_size {
                ifd_size = at + length - start;
            }
        }
    }
    if size < directory_size || start > size - directory_size {
        return false;
    }
    if ifd_size > directory_size && (size < ifd_size || start > size - ifd_size) {
        info.warning(format!(
            "Error in TIFF: filesize(x{size:04X}) less than size of IFD(x{start:04X} + x{ifd_size:04X})"
        ));
        return false;
    }
    let block = Block { base: 0, start, end: (start + ifd_size).min(info.file.len()) };
    for i in 0..count {
        let entry = start + 2 + i * 12;
        let tag = u32::from(info.u16(entry));
        let sub = match tag {
            EXIF_IFD_POINTER => EXIF,
            GPS_IFD_POINTER => GPS,
            INTEROP_IFD_POINTER => INTEROP,
            SUB_IFD => THUMBNAIL,
            _ => {
                if !process_tag(info, entry, block, 0, section, false, table) {
                    return false;
                }
                continue;
            }
        };
        info.found |= 1 << sub;
        let offset = info.u32(entry + 8) as usize;
        tiff_directory(info, offset, sub);
        if section != THUMBNAIL && tag == SUB_IFD && info.thumbnail.filetype != UNKNOWN_TYPE {
            super::thumbnail::read(info);
        }
    }
    if next != 0 && section != THUMBNAIL {
        tiff_directory(info, next, THUMBNAIL);
        super::thumbnail::read(info);
    }
    true
}
