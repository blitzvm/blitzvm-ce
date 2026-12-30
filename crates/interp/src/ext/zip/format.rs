//! The zip file format: reading the directory of an archive and writing one.

use crate::ext::standard::file::basedir::Later;
use flate2::{Crc, Decompress, FlushDecompress, Status};
use std::rc::Rc;

pub const STORE: u16 = 0;
pub const DEFLATE: u16 = 8;
/// General purpose bits.
pub const ENCRYPTED: u16 = 1;
pub const MAXIMUM: u16 = 2;
pub const DESCRIPTOR: u16 = 8;
/// The method that says an entry is encrypted with AES, and the field that
/// says how.
const AES_METHOD: u16 = 99;
const AES_FIELD: u16 = 0x9901;
pub const UTF8: u16 = 0x800;

/// Where an entry's contents are.
#[derive(Clone)]
pub enum Data {
    /// As stored in the archive that was opened.
    Archived { local: usize },
    Bytes(Rc<Vec<u8>>),
    /// Part of a file, read when the archive is written; no `length` means to
    /// its end.
    File { path: std::path::PathBuf, start: u64, length: Option<u64>, restriction: Later },
}

#[derive(Clone)]
pub struct Entry {
    pub name: Vec<u8>,
    pub comment: Vec<u8>,
    pub data: Data,
    pub method: u16,
    pub flags: u16,
    pub time: u16,
    pub date: u16,
    pub crc: u32,
    pub compressed: u64,
    pub size: u64,
    /// The strength of AES encryption, 1 to 3.
    pub aes: Option<u8>,
    pub made_by: u16,
    pub needed: u16,
    pub internal: u16,
    pub external: u32,
    pub extra: Vec<u8>,
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

/// Why an archive cannot be read, as libzip's error numbers.
pub const NOT_A_ZIP: i64 = 19;
pub const INCONSISTENT: i64 = 21;

/// The entries and the comment of the archive in `data`.
pub fn read(data: &[u8]) -> Result<(Vec<Entry>, Vec<u8>), i64> {
    // The record at the end is followed only by the archive's comment.
    let lowest = data.len().saturating_sub(22 + 0xffff);
    let end = (lowest..data.len().saturating_sub(21))
        .rev()
        .find(|&at| data[at..].starts_with(b"PK\x05\x06"))
        .ok_or(NOT_A_ZIP)?;
    let comment_length = usize::from(u16_at(data, end + 20).ok_or(NOT_A_ZIP)?);
    let comment = data.get(end + 22..end + 22 + comment_length).ok_or(INCONSISTENT)?.to_vec();
    let mut count = u64::from(u16_at(data, end + 10).ok_or(NOT_A_ZIP)?);
    let mut length = u64::from(u32_at(data, end + 12).ok_or(NOT_A_ZIP)?);
    let mut offset = u64::from(u32_at(data, end + 16).ok_or(NOT_A_ZIP)?);
    let mut directory_end = end as u64;
    // Zip64 keeps the large numbers in a record of its own.
    if end >= 20 && data[end - 20..].starts_with(b"PK\x06\x07") {
        let at = u64_at(data, end - 12).ok_or(INCONSISTENT)? as usize;
        if data.get(at..).is_some_and(|d| d.starts_with(b"PK\x06\x06")) {
            count = u64_at(data, at + 32).ok_or(INCONSISTENT)?;
            length = u64_at(data, at + 40).ok_or(INCONSISTENT)?;
            offset = u64_at(data, at + 48).ok_or(INCONSISTENT)?;
            directory_end = at as u64;
        }
    }
    // Something may have been put before the archive.
    let start = directory_end.checked_sub(length).ok_or(INCONSISTENT)?;
    let shift = start.checked_sub(offset).ok_or(INCONSISTENT)? as usize;
    let mut at = start as usize;
    let mut entries = Vec::new();
    for _ in 0..count {
        if !data.get(at..).is_some_and(|d| d.starts_with(b"PK\x01\x02")) {
            return Err(INCONSISTENT);
        }
        let short = |offset| u16_at(data, at + offset).ok_or(INCONSISTENT);
        let long = |offset| u32_at(data, at + offset).ok_or(INCONSISTENT);
        let (name, extra, comment) = (usize::from(short(28)?), usize::from(short(30)?), usize::from(short(32)?));
        let part = |from: usize, length: usize| data.get(from..from + length).ok_or(INCONSISTENT);
        let extra_field = part(at + 46 + name, extra)?;
        let (mut size, mut compressed, mut local) = (u64::from(long(24)?), u64::from(long(20)?), u64::from(long(42)?));
        let mut extra_kept = Vec::new();
        let mut rest = extra_field;
        let mut aes = None;
        while let (Some(id), Some(length)) = (u16_at(rest, 0), u16_at(rest, 2)) {
            let Some(block) = rest.get(..4 + usize::from(length)) else {
                break;
            };
            if id == 1 {
                let mut values = 4;
                for value in [&mut size, &mut compressed, &mut local] {
                    if *value == u64::from(u32::MAX) {
                        *value = u64_at(block, values).ok_or(INCONSISTENT)?;
                        values += 8;
                    }
                }
            } else if id == AES_FIELD && block.len() >= 11 && short(10)? == AES_METHOD {
                // The version, "AE", the strength and the method under it.
                aes = Some((block[8].clamp(1, 3), u16_at(block, 9).ok_or(INCONSISTENT)?));
            } else {
                extra_kept.extend_from_slice(block);
            }
            rest = &rest[block.len()..];
        }
        let local = local as usize + shift;
        if !data.get(local..).is_some_and(|d| d.starts_with(b"PK\x03\x04")) {
            return Err(INCONSISTENT);
        }
        entries.push(Entry {
            name: part(at + 46, name)?.to_vec(),
            comment: part(at + 46 + name + extra, comment)?.to_vec(),
            data: Data::Archived { local },
            made_by: short(4)?,
            needed: short(6)?,
            flags: short(8)?,
            method: aes.map_or(short(10)?, |(_, method)| method),
            aes: aes.map(|(strength, _)| strength),
            time: short(12)?,
            date: short(14)?,
            crc: long(16)?,
            compressed,
            size,
            internal: short(36)?,
            external: long(38)?,
            extra: extra_kept,
        });
        at += 46 + name + extra + comment;
    }
    Ok((entries, comment))
}

/// The bytes an archived entry occupies, still compressed.
pub fn stored<'a>(archive: &'a [u8], entry: &Entry, local: usize) -> Option<&'a [u8]> {
    let start = local + 30 + usize::from(u16_at(archive, local + 26)?) + usize::from(u16_at(archive, local + 28)?);
    archive.get(start..start.checked_add(usize::try_from(entry.compressed).ok()?)?)
}

/// What `CHECKCONS` asks: nothing after the end of the archive, and each local
/// header saying what the directory says.
pub fn check(data: &[u8], entries: &[Entry], comment: &[u8]) -> Result<(), i64> {
    let end = data.len().checked_sub(22 + comment.len()).ok_or(INCONSISTENT)?;
    if !data[end..].starts_with(b"PK\x05\x06") {
        return Err(INCONSISTENT);
    }
    for entry in entries {
        let Data::Archived { local } = entry.data else {
            continue;
        };
        let method = if entry.aes.is_some() { AES_METHOD } else { entry.method };
        let name = data.get(local + 30..local + 30 + entry.name.len());
        let mut sound = u16_at(data, local + 8) == Some(method)
            && u16_at(data, local + 26).map(usize::from) == Some(entry.name.len())
            && name == Some(&entry.name[..]);
        // Otherwise they follow the data.
        if entry.flags & DESCRIPTOR == 0 {
            let same = |at, value: u64| u32_at(data, local + at).is_some_and(|v| v == u32::MAX || u64::from(v) == value);
            sound &= same(14, u64::from(entry.crc)) && same(18, entry.compressed) && same(22, entry.size);
        }
        if !sound {
            return Err(INCONSISTENT);
        }
    }
    Ok(())
}

/// Whether the comment at the end is torrentzip's, with the checksum of the
/// directory.
pub fn is_torrentzip(data: &[u8]) -> bool {
    let Some(end) = data.len().checked_sub(22 + 22) else {
        return false;
    };
    let (Some(length), Some(offset)) = (u32_at(data, end + 12), u32_at(data, end + 16)) else {
        return false;
    };
    let directory = data.get(offset as usize..offset as usize + length as usize);
    directory.is_some_and(|directory| {
        data[end..].starts_with(b"PK\x05\x06")
            && data[end + 22..] == *format!("TORRENTZIPPED-{:08X}", checksum(directory)).as_bytes()
    })
}

pub fn checksum(data: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(data);
    crc.sum()
}

pub fn deflate(data: &[u8], level: u32) -> Vec<u8> {
    use std::io::Write;
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(level));
    // Writing to memory does not fail.
    let _ = encoder.write_all(data);
    encoder.finish().unwrap_or_default()
}

/// `None` for data that is not a whole deflate stream.
pub fn inflate(data: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = Decompress::new(false);
    let mut out = Vec::new();
    loop {
        if out.len() == out.capacity() {
            out.reserve(32 * 1024);
        }
        let consumed = decoder.total_in() as usize;
        let before = out.len();
        let status = decoder.decompress_vec(&data[consumed..], &mut out, FlushDecompress::None).ok()?;
        if status == Status::StreamEnd {
            return Some(out);
        }
        if out.len() == before && decoder.total_in() as usize == consumed {
            return None;
        }
    }
}

/// The traditional PKWARE cipher.
pub struct Cipher([u32; 3]);

impl Cipher {
    pub fn new(password: &[u8]) -> Cipher {
        let mut cipher = Cipher([0x1234_5678, 0x2345_6789, 0x3456_7890]);
        password.iter().for_each(|&b| cipher.update(b));
        cipher
    }

    fn update(&mut self, byte: u8) {
        let step = |crc: u32, byte: u8| {
            let mut value = (crc ^ u32::from(byte)) & 0xff;
            for _ in 0..8 {
                value = if value & 1 == 1 { value >> 1 ^ 0xedb8_8320 } else { value >> 1 };
            }
            value ^ crc >> 8
        };
        self.0[0] = step(self.0[0], byte);
        self.0[1] = self.0[1].wrapping_add(self.0[0] & 0xff).wrapping_mul(0x0808_8405).wrapping_add(1);
        self.0[2] = step(self.0[2], (self.0[1] >> 24) as u8);
    }

    fn key(&self) -> u8 {
        let value = (self.0[2] | 2) & 0xffff;
        (value.wrapping_mul(value ^ 1) >> 8) as u8
    }

    pub fn decrypt(&mut self, data: &[u8]) -> Vec<u8> {
        data.iter()
            .map(|&b| {
                let plain = b ^ self.key();
                self.update(plain);
                plain
            })
            .collect()
    }

    pub fn encrypt(&mut self, data: &[u8]) -> Vec<u8> {
        data.iter()
            .map(|&b| {
                let out = b ^ self.key();
                self.update(b);
                out
            })
            .collect()
    }
}

/// A number as a field of four bytes holds it: all ones says it is in the
/// Zip64 field instead.
fn narrow(value: u64) -> [u8; 4] {
    u32::try_from(value).unwrap_or(u32::MAX).to_le_bytes()
}

/// The Zip64 field of those numbers that four bytes do not hold.
fn large(values: &[u64]) -> Vec<u8> {
    let kept: Vec<u8> = values.iter().filter(|&&v| v >= u64::from(u32::MAX)).flat_map(|v| v.to_le_bytes()).collect();
    if kept.is_empty() {
        return kept;
    }
    [&1u16.to_le_bytes()[..], &(kept.len() as u16).to_le_bytes(), &kept].concat()
}

/// Builds an archive one entry at a time.
#[derive(Default)]
pub struct Writer {
    out: Vec<u8>,
    directory: Vec<u8>,
    count: usize,
}

impl Writer {
    /// Adds an entry whose stored bytes are `data`.
    pub fn add(&mut self, entry: &Entry, data: &[u8]) {
        let offset = self.out.len() as u64;
        let described = entry.flags & DESCRIPTOR != 0;
        let (mut method, mut needed, mut field) = (entry.method, entry.needed, Vec::new());
        if let Some(strength) = entry.aes {
            (method, needed) = (AES_METHOD, 51);
            for value in [AES_FIELD, 7, 2, u16::from_le_bytes(*b"AE")] {
                field.extend_from_slice(&value.to_le_bytes());
            }
            field.push(strength);
            field.extend_from_slice(&entry.method.to_le_bytes());
        }
        let sizes = [entry.size, data.len() as u64];
        let (local_large, central_large) = (large(&sizes), large(&[sizes[0], sizes[1], offset]));
        if !central_large.is_empty() {
            needed = needed.max(45);
        }
        let mut shared = Vec::new();
        for value in [needed, entry.flags, method, entry.time, entry.date] {
            shared.extend_from_slice(&value.to_le_bytes());
        }
        let numbers = [entry.crc.to_le_bytes(), narrow(sizes[1]), narrow(sizes[0])].concat();
        let name_length = (entry.name.len() as u16).to_le_bytes();
        self.out.extend_from_slice(b"PK\x03\x04");
        self.out.extend_from_slice(&shared);
        // With a descriptor the numbers follow the data.
        self.out.extend_from_slice(if described { &[0; 12] } else { &numbers });
        self.out.extend_from_slice(&name_length);
        self.out.extend_from_slice(&((local_large.len() + field.len()) as u16).to_le_bytes());
        for part in [&entry.name, &local_large, &field] {
            self.out.extend_from_slice(part);
        }
        self.out.extend_from_slice(data);
        if described {
            self.out.extend_from_slice(b"PK\x07\x08");
            self.out.extend_from_slice(&numbers);
        }

        self.directory.extend_from_slice(b"PK\x01\x02");
        self.directory.extend_from_slice(&entry.made_by.to_le_bytes());
        self.directory.extend_from_slice(&shared);
        self.directory.extend_from_slice(&numbers);
        self.directory.extend_from_slice(&name_length);
        for value in [central_large.len() + field.len() + entry.extra.len(), entry.comment.len(), 0] {
            self.directory.extend_from_slice(&(value as u16).to_le_bytes());
        }
        self.directory.extend_from_slice(&entry.internal.to_le_bytes());
        self.directory.extend_from_slice(&entry.external.to_le_bytes());
        self.directory.extend_from_slice(&narrow(offset));
        for part in [&entry.name, &central_large, &field, &entry.extra, &entry.comment] {
            self.directory.extend_from_slice(part);
        }
        self.count += 1;
    }

    /// The directory of what has been added.
    pub fn directory(&self) -> &[u8] {
        &self.directory
    }

    pub fn finish(mut self, comment: &[u8]) -> Vec<u8> {
        let (offset, length, all) = (self.out.len() as u64, self.directory.len() as u64, self.count as u64);
        self.out.append(&mut self.directory);
        let count = u16::try_from(all).unwrap_or(u16::MAX);
        if count == u16::MAX || offset.max(length) >= u64::from(u32::MAX) {
            let record = self.out.len() as u64;
            self.out.extend_from_slice(b"PK\x06\x06");
            self.out.extend_from_slice(&44u64.to_le_bytes());
            // Made by and needed: version 4.5 on Unix; then the disks.
            self.out.extend_from_slice(&[45, 3, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            for value in [all, all, length, offset] {
                self.out.extend_from_slice(&value.to_le_bytes());
            }
            self.out.extend_from_slice(b"PK\x06\x07\0\0\0\0");
            self.out.extend_from_slice(&record.to_le_bytes());
            self.out.extend_from_slice(&1u32.to_le_bytes());
        }
        self.out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
        self.out.extend_from_slice(&count.to_le_bytes());
        self.out.extend_from_slice(&count.to_le_bytes());
        self.out.extend_from_slice(&narrow(length));
        self.out.extend_from_slice(&narrow(offset));
        self.out.extend_from_slice(&(comment.len() as u16).to_le_bytes());
        self.out.extend_from_slice(comment);
        self.out
    }
}
