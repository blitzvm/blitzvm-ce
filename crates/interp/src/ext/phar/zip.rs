//! Zip based archives.
//! Follows php-src 8.6 ext/phar/zip.c (BSD-3-Clause, The PHP Group and Contributors).
//!
//! The DOS time is from libzip: Copyright (C) 1999, 2003, 2004, 2005 Dieter
//! Baron and Thomas Klausner (BSD licence, in THIRD_PARTY_NOTICES.md).

use super::archive::*;
use super::{names, signature};
use crate::interp::Interp;
use jiff::tz::TimeZone;

const LOCAL: &[u8] = b"PK\x03\x04";
const CENTRAL: &[u8] = b"PK\x01\x02";
const END: &[u8] = b"PK\x05\x06";
const SIGNATURE: &[u8] = b".phar/signature.bin";

pub fn is_zip(data: &[u8]) -> bool {
    data.starts_with(LOCAL)
}

fn get16(data: &[u8], at: usize) -> u16 {
    data.get(at..at + 2).and_then(|b| b.try_into().ok()).map_or(0, u16::from_le_bytes)
}

fn get32(data: &[u8], at: usize) -> u32 {
    super::format::number_at(data, at)
}

/// The record that ends the archive, whose comment reaches the end.
fn end_record(data: &[u8]) -> Option<usize> {
    let lowest = data.len().saturating_sub(22 + 65536);
    (lowest..=data.len().checked_sub(22)?)
        .rev()
        .find(|&at| data[at..].starts_with(END) && at + 22 + usize::from(get16(data, at + 20)) == data.len())
}

/// A DOS time, which is local time.
fn from_dos(time: u16, date: u16) -> u32 {
    let civil = jiff::civil::DateTime::new(
        1980 + (date >> 9) as i16,
        ((date >> 5) & 15).clamp(1, 12) as i8,
        (date & 31).clamp(1, 28) as i8,
        ((time >> 11) & 31).min(23) as i8,
        ((time >> 5) & 63).min(59) as i8,
        ((time & 31) * 2).min(59) as i8,
        0,
    );
    let day_past = i64::from((date & 31).saturating_sub(28)) * 86400;
    civil
        .ok()
        .and_then(|c| c.to_zoned(TimeZone::system()).ok())
        .map_or(0, |z| (z.timestamp().as_second() + day_past) as u32)
}

fn to_dos(timestamp: u32) -> (u16, u16) {
    let zoned = jiff::Timestamp::from_second(i64::from(timestamp)).map(|t| t.to_zoned(TimeZone::system()));
    match zoned {
        Ok(t) if t.year() >= 1980 => (
            ((t.hour() as u16) << 11) | ((t.minute() as u16) << 5) | (t.second() as u16 >> 1),
            (((t.year() - 1980) as u16) << 9) | ((t.month() as u16) << 5) | t.day() as u16,
        ),
        _ => (0, (1 << 5) + 1),
    }
}

/// Reads the extra fields that hold a time and the permissions.
fn extra_fields(mut extra: &[u8], entry: &mut Entry) -> bool {
    while !extra.is_empty() {
        if extra.len() < 4 {
            return false;
        }
        let tag = &extra[..2];
        let size = usize::from(get16(extra, 2));
        let rest = &extra[4..];
        if size > rest.len() {
            return false;
        }
        let mut used = size;
        if tag == b"UT" && size >= 5 {
            if rest[0] & 1 != 0 {
                entry.timestamp = get32(rest, 1);
            }
        } else if tag == b"nu" {
            // The size may leave out the checksum.
            used = if size == 10 { 14 } else { size };
            if used < 14 || used > rest.len() {
                return false;
            }
            entry.flags = (entry.flags & COMPRESSION) | (u32::from(get16(rest, 4)) & PERMISSIONS);
        }
        extra = &rest[used..];
    }
    true
}

pub fn parse(interp: &Interp, fname: &[u8], file: Vec<u8>, require_hash: bool) -> Result<Archive, String> {
    let shown = show(fname);
    let fail = |what: &str| format!("phar error: {what} in zip-based phar \"{shown}\"");
    let end = end_record(&file).ok_or_else(|| {
        format!("phar error: end of central directory not found in zip-based phar \"{shown}\"")
    })?;
    if get16(&file, end + 4) != 0 || get16(&file, end + 6) != 0 {
        return Err(fail("split archives spanning multiple zips cannot be processed"));
    }
    let count = get16(&file, end + 10);
    if get16(&file, end + 8) != count {
        return Err(fail("corrupt zip archive, conflicting file count in end of central directory record"));
    }
    let mut archive = Archive::new(fname.to_vec());
    archive.is_zip = true;
    let comment = &file[end + 22..];
    archive.metadata = Metadata::stored(comment);
    let directory = get32(&file, end + 16) as usize;
    let mut at = directory;
    let mut alias: Option<Vec<u8>> = None;
    for index in 0..count {
        let before = at;
        let Some(head) = file.get(at..at + 46) else {
            return Err(fail("unable to read central directory entry, truncated"));
        };
        if !head.starts_with(CENTRAL) {
            return Err(fail("corrupted central directory entry, no magic signature"));
        }
        let stored_size = get32(head, 20) as usize;
        let size = get32(head, 24);
        let header = get32(head, 42) as usize;
        if get16(head, 8) & 1 != 0 {
            return Err(fail("Cannot process encrypted zip files"));
        }
        let name_length = usize::from(get16(head, 28));
        let extra_length = usize::from(get16(head, 30));
        let comment_length = usize::from(get16(head, 32));
        if name_length == 0 {
            return Err(fail("Cannot process zips created from stdin (zero-length filename)"));
        }
        at += 46;
        let Some(mut name) = file.get(at..at + name_length) else {
            return Err(fail("unable to read in filename from central directory, truncated"));
        };
        at += name_length;
        let is_dir = name.ends_with(b"/");
        if is_dir && name.len() > 1 {
            name = &name[..name.len() - 1];
        }
        let mut damage = None;
        let data_at = if is_dir {
            header + 30 + name.len() + extra_length
        } else {
            let Some(local) = file.get(header..header + 30) else {
                return Err(fail("phar error: internal corruption (cannot read local file header)"));
            };
            if name.len() != usize::from(get16(local, 26)) {
                return Err(fail("phar error: internal corruption (local file header does not match central directory)"));
            }
            // With a data descriptor the sizes follow the data.
            let mut values = [get32(local, 14), get32(local, 18), get32(local, 22)];
            let data_at = header + 30 + name.len() + usize::from(get16(local, 28));
            if get16(local, 6) & 8 != 0 {
                let mut descriptor = data_at + stored_size;
                if file.get(descriptor..descriptor + 2) == Some(b"PK") {
                    descriptor += 4;
                }
                values = [get32(&file, descriptor), get32(&file, descriptor + 4), get32(&file, descriptor + 8)];
            }
            if values != [get32(head, 16), stored_size as u32, size] {
                damage = Some(format!(
                    "phar error: internal corruption of zip-based phar \"{shown}\" (local header of file \"{}\" does not match central directory)",
                    show(name)
                ));
            }
            data_at
        };
        let data = file.get(data_at.min(file.len())..(data_at + stored_size).min(file.len())).unwrap_or_default();
        if name == SIGNATURE {
            if size > 0x10000 {
                return Err(fail("signatures larger than 64 KiB are not supported"));
            }
            let size = size as usize;
            let found = file.get(data_at..data_at + size).filter(|_| size > 8);
            let Some(found) = found else {
                return Err(fail("signature cannot be read"));
            };
            archive.sig_flags = get32(found, 0);
            let mut signed = file[..header.min(file.len())].to_vec();
            signed.extend_from_slice(file.get(directory..before).unwrap_or_default());
            signed.extend_from_slice(comment);
            let failed = |why: &str| fail(&format!("signature cannot be verified: {why}"));
            let mut digest = &found[8..];
            if let Some(length) = signature::length(archive.sig_flags) {
                digest = digest.get(..length).ok_or_else(|| failed("broken signature"))?;
            } else if !signature::is_openssl(archive.sig_flags) {
                return Err(failed("broken or unsupported signature"));
            }
            signature::verify(interp, archive.sig_flags, &signed, digest, fname).map_err(failed)?;
            archive.signature = Some(signature::hex(digest));
            if index != count - 1 {
                return Err(fail("entries exist after signature, invalid phar"));
            }
            at += extra_length + comment_length;
            continue;
        }
        archive.add_virtual_dirs(name);
        let mut entry = Entry::new(is_dir, false);
        entry.timestamp = from_dos(get16(head, 12), get16(head, 14));
        entry.size = size;
        entry.stored_size = stored_size as u32;
        entry.crc32 = get32(head, 16);
        entry.damage = damage;
        entry.is_modified = false;
        let Some(extra) = file.get(at..at + extra_length) else {
            return Err(fail("Unable to process extra field header for file in central directory"));
        };
        if !extra_fields(extra, &mut entry) {
            return Err(fail("Unable to process extra field header for file in central directory"));
        }
        at += extra_length;
        let compression = match get16(head, 10) {
            0 => 0,
            8 => COMPRESSED_GZ,
            12 if HAS_BZ2 => COMPRESSED_BZ2,
            method => {
                if method == 12 {
                    return Err(fail("bzip2 extension is required"));
                }
                let method = match method {
                    1 => "Shrunk",
                    2..=5 => "Reduce",
                    6 => "Implode",
                    7 => "Tokenize",
                    9 => "Deflate64",
                    10 => "PKWare Implode/old IBM TERSE",
                    14 => "LZMA",
                    18 => "IBM TERSE",
                    19 => "IBM LZ77",
                    97 => "WavPack",
                    98 => "PPMd",
                    _ => "unknown",
                };
                return Err(fail(&format!("unsupported compression method ({method}) used in this zip")));
            }
        };
        entry.flags |= compression;
        entry.content = Content::Stored(data.into(), compression);
        if comment_length != 0 {
            let Some(comment) = file.get(at..at + comment_length) else {
                return Err(fail("unable to read in file comment, truncated"));
            };
            entry.metadata = Metadata::stored(comment);
            at += comment_length;
        }
        if alias.is_none() && name == b".phar/alias.txt" {
            if entry.damage.is_some() {
                return Err(fail("phar error: internal corruption of zip-based phar (local header of alias does not match central directory)"));
            }
            let text = match compression {
                0 => Some(data.to_vec()),
                COMPRESSED_BZ2 => bunzip(data, u64::from(size)),
                _ => inflate(data, size as usize),
            };
            let text = text.filter(|t| !t.is_empty());
            alias = Some(text.ok_or_else(|| fail("unable to read in alias, truncated"))?);
        }
        archive.max_timestamp = archive.max_timestamp.max(entry.timestamp);
        archive.manifest.entry(name.to_vec()).or_insert(entry);
    }
    archive.is_data = !archive.manifest.contains_key(b".phar/stub.php".as_slice());
    if !archive.is_data && require_hash && archive.signature.is_none() {
        return Err(fail("signature is missing"));
    }
    if let Some(alias) = alias {
        if !names::is_valid_alias(&alias) {
            return Err(format!("phar error: invalid alias \"{}\" in zip-based phar \"{shown}\"", show(&alias)));
        }
        archive.alias = alias;
        archive.temporary_alias = false;
    }
    archive.file = file.into();
    Ok(archive)
}

fn put16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// The files and the central directory, built up side by side.
#[derive(Default)]
struct Writer {
    files: Vec<u8>,
    directory: Vec<u8>,
    count: u16,
}

impl Writer {
    fn add(&mut self, name: &[u8], entry: &Entry, data: &[u8]) {
        let mut name = name.to_vec();
        if entry.is_dir {
            name.push(b'/');
        }
        // A directory has no content to describe.
        let (compression, size, stored_size, crc) = if entry.is_dir {
            (0, 0, 0, 0)
        } else {
            (entry.compression(), entry.size, data.len() as u32, entry.crc32)
        };
        let method: u16 = match compression {
            COMPRESSED_GZ => 8,
            COMPRESSED_BZ2 => 12,
            _ => 0,
        };
        let (time, date) = to_dos(entry.timestamp);
        let permissions = ((entry.flags & PERMISSIONS) as u16).to_le_bytes();
        let mut extra = b"nu".to_vec();
        put16(&mut extra, 14);
        put32(&mut extra, crc32(&permissions));
        extra.extend_from_slice(&permissions);
        extra.resize(18, 0);
        // What the local header and the central one have in common, from the
        // flags (bit 11: names are UTF-8) to the length of the extra field.
        let mut common = Vec::new();
        for value in [1 << 11, method, time, date] {
            put16(&mut common, value);
        }
        for value in [crc, stored_size, size] {
            put32(&mut common, value);
        }
        put16(&mut common, name.len() as u16);
        put16(&mut common, extra.len() as u16);

        let offset = self.files.len() as u32;
        self.files.extend_from_slice(LOCAL);
        put16(&mut self.files, 0);
        self.files.extend_from_slice(&common);
        for part in [&name, &extra] {
            self.files.extend_from_slice(part);
        }
        if !entry.is_dir {
            self.files.extend_from_slice(data);
        }

        let comment = &entry.metadata.bytes;
        self.directory.extend_from_slice(CENTRAL);
        put32(&mut self.directory, 0);
        self.directory.extend_from_slice(&common);
        put16(&mut self.directory, comment.len() as u16);
        // Disk number, internal and external attributes.
        self.directory.extend_from_slice(&[0; 8]);
        put32(&mut self.directory, offset);
        for part in [&name, &extra, comment] {
            self.directory.extend_from_slice(part);
        }
        self.count += 1;
    }
}

/// The new contents of the file.
pub fn build(archive: &mut Archive, stub: Option<&[u8]>, is_default: bool) -> Result<Vec<u8>, String> {
    if !archive.is_data {
        super::tar::add_magic_files(archive, stub, is_default, "zip")?;
    }
    let mut writer = Writer::default();
    let names: Vec<Vec<u8>> = archive.manifest.keys().cloned().collect();
    for name in names {
        if archive.manifest[&name].is_mounted() || name == SIGNATURE {
            continue;
        }
        archive.add_virtual_dirs(&name);
        let data = archive.store(&name)?;
        let entry = &mut archive.manifest[&name];
        writer.add(&name, entry, &data);
        entry.is_modified = false;
    }
    if !archive.is_data || archive.sig_flags != 0 {
        if signature::length(archive.sig_flags).is_none() && !signature::is_openssl(archive.sig_flags) {
            archive.sig_flags = signature::SHA256;
        }
        let signed_data = [&writer.files[..], &writer.directory, &archive.metadata.bytes].concat();
        let signed = signature::sign(archive.sig_flags, &signed_data, &archive.private_key, &show(&archive.fname))
            .map_err(|e| format!("phar error: unable to write signature to zip-based phar: {e}"))?;
        let mut data = archive.sig_flags.to_le_bytes().to_vec();
        put32(&mut data, signed.len() as u32);
        data.extend_from_slice(&signed);
        let mut entry = Entry::new(false, false);
        entry.flags = 0;
        entry.size = data.len() as u32;
        entry.crc32 = crc32(&data);
        writer.add(SIGNATURE, &entry, &data);
        archive.signature = Some(signature::hex(&signed));
    }
    let mut out = writer.files;
    let offset = out.len() as u32;
    out.extend_from_slice(&writer.directory);
    out.extend_from_slice(END);
    put32(&mut out, 0);
    put16(&mut out, writer.count);
    put16(&mut out, writer.count);
    put32(&mut out, writer.directory.len() as u32);
    put32(&mut out, offset);
    put16(&mut out, archive.metadata.bytes.len() as u16);
    out.extend_from_slice(&archive.metadata.bytes);
    Ok(out)
}
