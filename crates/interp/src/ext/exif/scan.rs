//! Finding the Exif block in a JPEG, TIFF, HEIF or WebP file.
//!
//! Follows `ext/exif/exif.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::ifd::{tiff_block, tiff_directory};
use super::info::*;

const SOI: u8 = 0xd8;
const EOI: u8 = 0xd9;
const SOS: u8 = 0xda;
const M_APP1: u8 = 0xe1;
const M_APP12: u8 = 0xec;
const COM: u8 = 0xfe;
const CORRUPT: &str = "File structure corrupted";

/// What a start of frame segment at `at` (its length bytes) says.
pub struct Frame {
    pub height: u32,
    pub width: u32,
    pub components: u8,
}

pub fn is_start_of_frame(marker: u8) -> bool {
    matches!(marker, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf)
}

pub fn frame(data: &[u8]) -> Frame {
    let byte = |i: usize| data.get(i).copied().unwrap_or(0);
    let number = |i: usize| u32::from(byte(i)) << 8 | u32::from(byte(i + 1));
    Frame { height: number(3), width: number(5), components: byte(7) }
}

/// Sorts the file by its first bytes and reads it.
pub fn file(info: &mut Info) -> bool {
    let data = info.file;
    if info.size < 2 {
        let size = info.size;
        info.warning(format!("File too small ({size})"));
        return false;
    }
    if data.starts_with(&[0xff, SOI]) {
        info.file_type = JPEG;
        if jpeg(info) {
            return true;
        }
        info.warning("Invalid JPEG file");
        return false;
    }
    if info.size < 8 || data.len() < 8 {
        return false;
    }
    if data.starts_with(b"II\x2a\0") || data.starts_with(b"MM\0\x2a") {
        let motorola = data[0] == b'M';
        info.file_type = if motorola { TIFF_MM } else { TIFF_II };
        info.motorola = Some(motorola);
        info.found |= 1 << IFD0;
        let offset = info.u32(4) as usize;
        if tiff_directory(info, offset, IFD0) {
            return true;
        }
        info.warning("Invalid TIFF file");
        false
    } else if info.size > 16
        && data.get(4..8) == Some(b"ftyp")
        && matches!(data.get(8..12), Some(b"heic" | b"heix" | b"mif1"))
    {
        if heif(info) {
            info.file_type = HEIF;
            return true;
        }
        info.warning("Invalid HEIF file");
        false
    } else if info.size >= 16 && data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        if webp(info) {
            info.file_type = WEBP;
            return true;
        }
        info.warning("Invalid WebP file");
        false
    } else {
        info.warning("File not supported");
        false
    }
}

fn jpeg(info: &mut Info) -> bool {
    let data = info.file;
    let mut at = 2;
    let mut last = 0;
    // A comment whose length is wrong may be followed by a few stray bytes.
    let mut correction = 1;
    let mut sections = 0_usize;
    loop {
        // PHP keeps every section, in a table of some 32 bytes each and more.
        sections += 1;
        if sections % 4096 == 0
            && info.thrown.is_ok()
            && let Err(thrown) = info.interp.check_string_growth(sections * 32)
        {
            info.thrown = Err(thrown);
        }
        if info.thrown.is_err() {
            return false;
        }
        if last == COM && correction != 0 {
            correction = 2;
        }
        let marker = loop {
            let Some(&byte) = data.get(at) else {
                info.warning(CORRUPT);
                return false;
            };
            at += 1;
            let mut marker = byte;
            if last == COM && correction > 0 {
                if marker != 0xff {
                    marker = 0xff;
                    correction -= 1;
                } else {
                    last = 0;
                }
            }
            if marker != 0xff {
                break marker;
            }
        };
        if last == COM && correction == 0 {
            info.notice("Image has corrupt COM section: some software set wrong length information");
        }
        if last == COM && correction != 0 {
            // A character behind a comment that is no marker ends the image.
            return true;
        }
        let start = at;
        let Some(length) = data.get(at..at + 2) else {
            info.warning(CORRUPT);
            return false;
        };
        let length = usize::from(length[0]) << 8 | usize::from(length[1]);
        if length < 2 {
            info.warning(CORRUPT);
            return false;
        }
        let Some(segment) = data.get(start..start + length) else {
            let (got, wanted) = (data.len() - start - 2, length - 2);
            info.warning(format!("Error reading from file: got=x{got:04X}(={got}) != itemlen-2=x{wanted:04X}(={wanted})"));
            return false;
        };
        at += length;
        match marker {
            // The compressed data follows: nothing more to read.
            SOS => return true,
            EOI => {
                info.warning("No image in jpeg!");
                return info.found & !(1 << COMPUTED) != 0;
            }
            COM => {
                let value = &segment[2..];
                info.add_tag(COMMENT, b"Comment", NO_TAG, STRING, value.len(), value);
            }
            M_APP1 => {
                // Only the first block is read.
                if info.found & 1 << IFD0 == 0 {
                    app1(info, start, length);
                }
            }
            M_APP12 => app12(info, &segment[2..]),
            marker if is_start_of_frame(marker) => {
                if length - 2 < 6 {
                    return false;
                }
                let frame = frame(segment);
                info.width = frame.width as i32;
                info.height = frame.height as i32;
                info.is_color = i32::from(frame.components == 3);
            }
            _ => {}
        }
        last = marker;
    }
}

/// An APP1 segment at `at`, which starts with its length.
fn app1(info: &mut Info, at: usize, length: usize) {
    if length <= 8 || info.file.get(at + 2..at + 8) != Some(b"Exif\0\0") {
        info.warning("Incorrect APP1 Exif Identifier Code");
        return;
    }
    tiff_block(info, at + 8, length - 8);
}

/// The block some Olympus cameras write: a company and a longer text.
fn app12(info: &mut Info, data: &[u8]) {
    let company = text(data);
    if company.is_empty() {
        return;
    }
    info.add_tag(APP12, b"Company", NO_TAG, STRING, company.len(), company);
    if data.len() > company.len() + 1 {
        let rest = text(&data[company.len() + 1..]);
        info.add_tag(APP12, b"Info", NO_TAG, STRING, rest.len(), rest);
    }
}

/// A box of the ISO base media format: its size, type and header size.
fn box_at(info: &Info, at: usize) -> (u64, [u8; 4], u64) {
    let size = info.number(at, 4, true);
    let kind = std::array::from_fn(|i| info.byte(at + 4 + i));
    if size != 1 { (size, kind, 8) } else { (info.number(at + 8, 8, true), kind, 16) }
}

/// Where the Exif item of a `meta` box lies, from its `iinf` and `iloc` boxes.
fn exif_item(info: &Info, start: usize, end: usize) -> Option<(u64, u64)> {
    let mut at = start + 4;
    let mut id = None;
    while at + 16 < end {
        let (size, kind, header) = box_at(info, at);
        if size < header {
            return None;
        }
        if &kind == b"iinf" {
            let version = info.byte(at + header as usize);
            let count_width = if version < 2 { 2 } else { 4 };
            let mut item = at + header as usize + 4;
            if item + count_width > end {
                return None;
            }
            let count = info.number(item, count_width, true);
            item += count_width;
            for _ in 0..count {
                if item + 20 >= end {
                    break;
                }
                let (size, _, header) = box_at(info, item);
                let name = item + header as usize + 8;
                if size < header || name + 4 > end {
                    return None;
                }
                if info.file.get(name..name + 4) == Some(b"Exif") {
                    id = Some(info.number(item + header as usize + 4, 2, true));
                    break;
                }
                item = item.checked_add(usize::try_from(size).ok()?).filter(|&next| next <= end)?;
            }
            id?;
        } else if &kind == b"iloc" {
            let version = info.byte(at + header as usize);
            let count_width = if version < 2 { 2 } else { 4 };
            let mut item = at + header as usize + 6;
            if item + count_width > end {
                return None;
            }
            let count = info.number(item, count_width, true);
            item += count_width;
            for _ in 0..count {
                if item + 16 >= end {
                    break;
                }
                if Some(info.number(item, 2, true)) == id {
                    return Some((info.number(item + 8, 4, true), info.number(item + 12, 4, true)));
                }
                item += 16;
            }
            return None;
        }
        if (end - 16 - at) as u64 <= size {
            break;
        }
        at += size as usize;
    }
    None
}

fn heif(info: &mut Info) -> bool {
    let size = info.size;
    let mut at = info.number(0, 4, true);
    while size - 16 > at {
        let Ok(start) = usize::try_from(at) else { break };
        if start + 16 > info.file.len() {
            break;
        }
        let (box_size, kind, header) = box_at(info, start);
        if box_size < header {
            break;
        }
        if &kind == b"meta" {
            let limit = box_size - header;
            if limit < 36 || limit > size {
                break;
            }
            let body = start + header as usize;
            let end = body.saturating_add(limit as usize);
            if end > info.file.len() {
                break;
            }
            let Some((offset, item_size)) = exif_item(info, body, end) else { break };
            if item_size >= 2 && item_size < size && size - item_size >= offset {
                let from = offset as usize + 2;
                let length = item_size as usize - 2;
                if from + length <= info.file.len() {
                    app1(info, from, length);
                    return true;
                }
            }
            break;
        }
        let Some(next) = at.checked_add(box_size) else { break };
        at = next;
    }
    false
}

fn webp(info: &mut Info) -> bool {
    let data = info.file;
    let riff = info.number(4, 4, false);
    let end = if riff <= info.size - 8 { riff as usize + 8 } else { info.size as usize }.min(data.len());
    let mut at = 12;
    while at + 8 <= end {
        let size = info.number(at + 4, 4, false) as usize;
        let payload = at + 8;
        if size > end - payload {
            return false;
        }
        if &data[at..at + 4] == b"EXIF" {
            if size < 8 {
                return false;
            }
            let skip = if size >= 14 && data[payload..].starts_with(b"Exif\0\0") { 6 } else { 0 };
            tiff_block(info, payload + skip, size - skip);
            return true;
        }
        at = payload + size + (size & 1);
    }
    false
}
