//! The small picture kept beside the image, taken out as a file of its own.
//!
//! Follows `ext/exif/exif.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::ifd::Block;
use super::info::*;
use super::scan;

const BEYOND: &str = "Thumbnail goes IFD boundary or end of file reached";

/// Takes the thumbnail out of a TIFF block.
pub fn extract(info: &mut Info, block: Block) {
    if info.thumbnail.data.is_some() {
        info.warning("Multiple possible thumbnails");
        return;
    }
    let (size, offset) = (info.thumbnail.size, info.thumbnail.offset);
    if size >= 65536 || size == 0 || offset == 0 {
        info.warning("Illegal thumbnail size/offset");
        return;
    }
    let found = block.base.checked_add(offset as usize).filter(|&at| at >= block.start && at + size as usize <= block.end);
    let Some(at) = found else {
        info.warning(BEYOND);
        return;
    };
    info.thumbnail.data = Some(info.file[at..at + size as usize].to_vec());
    build(info);
}

/// Takes the thumbnail a TIFF file points to out of the file.
pub fn read(info: &mut Info) {
    let (size, offset) = (info.thumbnail.size, info.thumbnail.offset);
    if !info.read_thumbnail || info.thumbnail.data.is_some() || size == 0 || offset == 0 {
        return;
    }
    if size > info.size || offset > info.size - size {
        info.warning(BEYOND);
        return;
    }
    if let Err(thrown) = info.interp.check_allocation(size as usize) {
        info.thrown = Err(thrown);
        return;
    }
    match info.file.get(offset as usize..(offset + size) as usize) {
        Some(data) => {
            info.thumbnail.data = Some(data.to_vec());
            build(info);
        }
        None => info.warning(BEYOND),
    }
}

/// The bytes of one value of a directory entry.
fn value_bytes(entry: &Entry, motorola: bool) -> Vec<u8> {
    let size = width(entry.format);
    let mut out = Vec::new();
    let put = |out: &mut Vec<u8>, value: u32, bytes: usize| {
        for i in 0..bytes {
            let shift = if motorola { bytes - 1 - i } else { i } * 8;
            out.push((value >> shift) as u8);
        }
    };
    match &entry.data {
        Data::Bytes(bytes) => out.extend_from_slice(bytes),
        Data::Numbers(values) => {
            for &(number, denominator) in values {
                match entry.format {
                    URATIONAL | SRATIONAL => {
                        put(&mut out, number, 4);
                        put(&mut out, denominator, 4);
                    }
                    _ => put(&mut out, number, size),
                }
            }
        }
        Data::Floats(values) => {
            for &value in values {
                if size == 4 {
                    out.extend_from_slice(&(value as f32).to_le_bytes());
                } else {
                    out.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
    }
    out
}

/// A thumbnail in TIFF format is only the picture: a header and the directory
/// of its tags go in front of it.
fn build(info: &mut Info) {
    if !matches!(info.thumbnail.filetype, TIFF_II | TIFF_MM) {
        return;
    }
    let Some(picture) = info.thumbnail.data.take() else { return };
    let motorola = info.motorola == Some(true);
    let entries = &info.sections[THUMBNAIL];
    let byte_count = |entry: &Entry| width(entry.format) * entry.length;
    let directory_end = 8 + 2 + entries.len() * 12 + 4;
    let data_start = directory_end
        + entries.iter().map(|e| byte_count(e)).filter(|&count| count > 4).sum::<usize>();
    let number = |value: usize, bytes: usize| {
        let all = if motorola { (value as u32).to_be_bytes() } else { (value as u32).to_le_bytes() };
        if motorola { all[4 - bytes..].to_vec() } else { all[..bytes].to_vec() }
    };
    let mut out: Vec<u8> = if motorola { b"MM\0\x2a\0\0\0\x08".into() } else { b"II\x2a\0\x08\0\0\0".into() };
    let mut values = Vec::new();
    out.extend(number(entries.len(), 2));
    for entry in entries {
        out.extend(number(entry.tag as usize, 2));
        // StripOffsets and JPEGInterchangeFormat point at the picture.
        if matches!(entry.tag, 0x0111 | 0x0201) {
            out.extend(number(usize::from(ULONG), 2));
            out.extend(number(1, 4));
            out.extend(number(data_start, 4));
            continue;
        }
        out.extend(number(usize::from(entry.format), 2));
        out.extend(number(entry.length, 4));
        let count = byte_count(entry);
        let mut value = value_bytes(entry, motorola);
        value.resize(count.max(4), 0);
        if count <= 4 {
            out.extend_from_slice(&value[..4]);
        } else {
            out.extend(number(directory_end + values.len(), 4));
            values.extend_from_slice(&value[..count]);
        }
    }
    out.extend([0; 4]);
    out.extend(values);
    out.resize(data_start, 0);
    out.extend(picture);
    info.thumbnail.size = out.len() as u64;
    info.thumbnail.data = Some(out);
}

/// Finds the size of a JPEG thumbnail from its frame.
pub fn measure(info: &mut Info) -> bool {
    const FAILED: &str = "Could not compute size of thumbnail";
    let Some(data) = info.thumbnail.data.take() else { return false };
    let size = (info.thumbnail.size as usize).min(data.len());
    let found = (|| {
        if size < 4 {
            return Ok(None);
        }
        if !data.starts_with(&[0xff, 0xd8, 0xff]) {
            let unknown = info.thumbnail.width == 0 && info.thumbnail.height == 0;
            return if unknown { Err("Thumbnail is not a JPEG image") } else { Ok(None) };
        }
        let (mut length, mut at) = (2, 0);
        loop {
            at += length;
            if at >= size || at + 1 >= size || data[at] != 0xff {
                return Ok(None);
            }
            at += 1;
            let mut fill = 8;
            let mut marker = data[at];
            at += 1;
            while marker == 0xff && fill > 0 {
                fill -= 1;
                if at + 3 >= size {
                    return Ok(None);
                }
                marker = data[at];
                at += 1;
            }
            if marker == 0xff || at + 1 >= size {
                return Ok(None);
            }
            length = usize::from(data[at]) << 8 | usize::from(data[at + 1]);
            if length > size || at >= size - length {
                return Ok(None);
            }
            if scan::is_start_of_frame(marker) {
                if length < 8 || size < 8 || size - 8 < at {
                    return Ok(None);
                }
                return Ok(Some(scan::frame(&data[at..])));
            }
            if matches!(marker, 0xd9 | 0xda) {
                return Err(FAILED);
            }
        }
    })();
    info.thumbnail.data = Some(data);
    match found {
        Ok(Some(frame)) => {
            info.thumbnail.width = u64::from(frame.width);
            info.thumbnail.height = u64::from(frame.height);
            true
        }
        Ok(None) => false,
        Err(message) => {
            info.warning(message);
            false
        }
    }
}
