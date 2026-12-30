//! Tar based archives.
//! Follows php-src 8.6 ext/phar/tar.c (BSD-3-Clause, The PHP Group and Contributors).
//!
//! `octal` is from libarchive: Copyright (c) 2003-2009 Tim Kientzle
//! (BSD licence, in THIRD_PARTY_NOTICES.md).

use super::archive::*;
use super::{names, signature};
use crate::interp::Interp;

const METADATA: &[u8] = b".phar/.metadata.bin";
const METADATA_DIR: &[u8] = b".phar/.metadata/";
const METADATA_END: &[u8] = b"/.metadata.bin";
const STUB: &[u8] = b"<?php // tar-based phar archive stub file\n__HALT_COMPILER();";

/// An octal field: digits after leading spaces.
fn number(field: &[u8]) -> u32 {
    let digits = field.iter().skip_while(|&&b| b == b' ').take_while(|b| (b'0'..=b'7').contains(b));
    digits.fold(0u32, |n, &b| n.wrapping_mul(8).wrapping_add(u32::from(b - b'0')))
}

/// The size field, which must hold nothing but the number.
fn size_of(field: &[u8]) -> Option<u32> {
    let mut rest = field;
    while let Some(tail) = rest.strip_prefix(b" ") {
        rest = tail;
    }
    let digits = rest.iter().take_while(|b| (b'0'..=b'7').contains(b)).count();
    if !rest[digits..].iter().all(|&b| b == b' ' || b == 0) {
        return None;
    }
    let value = rest[..digits].iter().fold(0u64, |n, &b| n.saturating_mul(8).saturating_add(u64::from(b - b'0')));
    u32::try_from(value).ok().filter(|&v| v <= u32::MAX - 511)
}

fn checksum(data: &[u8]) -> u32 {
    data.iter().map(|&b| u32::from(b)).sum()
}

/// The checksum of a header, its own field counted as spaces.
fn header_checksum(header: &[u8; 512], length: usize) -> u32 {
    let mut header = *header;
    header[148..156].fill(b' ');
    checksum(&header[..length])
}

fn text(field: &[u8]) -> &[u8] {
    &field[..field.iter().position(|&b| b == 0).unwrap_or(field.len())]
}

/// Whether the file, by its first block or its name, is a tar file.
pub fn is_tar(data: &[u8], fname: &[u8]) -> bool {
    let Some(header) = data.first_chunk::<512>() else { return false };
    if header.starts_with(b"<?php") {
        return false;
    }
    if number(&header[148..156]) == header_checksum(header, 512) {
        return true;
    }
    let base = &fname[fname.iter().rposition(|&b| b == b'/').unwrap_or(0)..];
    base.windows(4)
        .position(|w| w == b".tar")
        .is_some_and(|at| matches!(base.get(at + 4), None | Some(b'.')))
}

/// The file a magic metadata file is about.
fn described(name: &[u8]) -> Option<&[u8]> {
    name.strip_prefix(METADATA_DIR)?.strip_suffix(METADATA_END)
}

/// Reads a tar file. An alias of its own makes `temporary_alias` false.
pub fn parse(
    interp: &Interp,
    fname: &[u8],
    file: Vec<u8>,
    compression: u32,
    require_hash: bool,
) -> Result<Archive, String> {
    let shown = show(fname);
    let corrupt = |what: &str| format!("phar error: \"{shown}\" is a corrupted tar file ({what})");
    let total = file.len();
    let block = |at: usize| file.get(at..).and_then(|rest| rest.first_chunk::<512>()).copied();
    let Some(mut header) = block(0) else {
        return Err(format!("phar error: \"{shown}\" is not a tar file or is truncated"));
    };
    let mut old = &header[257..262] != b"ustar";
    let mut archive = Archive::new(fname.to_vec());
    archive.is_tar = true;
    archive.flags = compression;
    let mut long_name: Option<Vec<u8>> = None;
    let mut has_alias = false;
    let mut at = 512;
    loop {
        let start = at - 512;
        let sum = number(&header[148..156]);
        if sum == 0 && checksum(&header) == 0 {
            break;
        }
        let mut actual = header_checksum(&header, if old { 257 } else { 512 });
        if old && actual != sum && header_checksum(&header, 512) == sum {
            actual = sum;
            old = false;
        }
        let size = size_of(&header[124..136]).ok_or_else(|| corrupt("invalid entry size"))? as usize;
        let rounded = (size + 511) & !511;
        let kind = header[156];
        if kind == b'K' {
            return Err(format!("phar error: \"{shown}\" is a tar file with an unsupported GNU long link entry"));
        }
        let mut skip = None;
        if !old && (kind == b'g' || kind == b'x') {
            skip = Some(rounded);
        } else if (old || header[345] == 0) && text(&header[..100]) == b".phar/signature.bin" {
            if size > 511 {
                return Err(format!(
                    "phar error: tar-based phar \"{shown}\" has signature that is larger than 511 bytes, cannot process"
                ));
            }
            let Some(data) = file.get(at..at + size).filter(|_| size > 8) else {
                return Err(format!("phar error: tar-based phar \"{shown}\" signature cannot be read"));
            };
            archive.sig_flags = super::format::number_at(data, 0);
            let signed = &file[..start];
            let failed = |why: &str| format!("phar error: tar-based phar \"{shown}\" signature cannot be verified: {why}");
            if signature::length(archive.sig_flags).is_none() && !signature::is_openssl(archive.sig_flags) {
                return Err(failed("broken or unsupported signature"));
            }
            let mut found = &data[8..];
            if let Some(length) = signature::length(archive.sig_flags) {
                found = found.get(..length).ok_or_else(|| failed("broken signature"))?;
            }
            signature::verify(interp, archive.sig_flags, signed, found, fname).map_err(failed)?;
            archive.signature = Some(signature::hex(found));
            // Nothing but the end of the archive may follow.
            let after = at + 512;
            let Some(next) = block(after) else { return Err(corrupt("truncated")) };
            if number(&next[148..156]) == 0 && checksum(&next) == 0 {
                break;
            }
            return Err(format!("phar error: \"{shown}\" has entries after signature, invalid phar"));
        } else if long_name.is_none() && kind == b'L' {
            if size == 0 || size > total {
                return Err(corrupt("invalid entry size"));
            }
            let name = file.get(at..at + size).ok_or_else(|| corrupt("truncated"))?;
            long_name = Some(text(name).to_vec());
            at += rounded;
            header = block(at).ok_or_else(|| corrupt("truncated"))?;
            at += 512;
            continue;
        } else {
            let mut name = match long_name.take() {
                Some(name) => name,
                None if !old && header[345] != 0 => {
                    [text(&header[345..500]), b"/", text(&header[..100])].concat()
                }
                None => text(&header[..100]).to_vec(),
            };
            if name.last() == Some(&b'/') {
                name.pop();
            }
            archive.add_virtual_dirs(&name);
            if sum != actual {
                return Err(corrupt(&format!("checksum mismatch of file \"{}\"", show(&name))));
            }
            let mode = number(&header[100..108]);
            let mut tar_type = if old && kind == 0 { TAR_FILE } else { kind };
            if old && tar_type == TAR_FILE && mode & 0o170_000 == 0o040_000 {
                tar_type = TAR_DIR;
            }
            let mut entry = Entry::new(tar_type == TAR_DIR, true);
            entry.tar_type = tar_type;
            entry.flags = mode & PERMISSIONS;
            entry.timestamp = number(&header[136..148]);
            entry.size = size as u32;
            entry.stored_size = size as u32;
            entry.is_modified = false;
            let data = file.get(at..at + size).unwrap_or_default();
            entry.crc32 = crc32(data);
            entry.content = Content::Stored(data.into(), 0);
            let link = text(&header[157..257]);
            if tar_type == TAR_LINK {
                if !archive.manifest.contains_key(link) {
                    return Err(format!(
                        "phar error: \"{shown}\" is a corrupted tar file - hard link to non-existent file \"{}\"",
                        show(link)
                    ));
                }
                entry.link = Some(link.to_vec());
            } else if tar_type == TAR_SYMLINK {
                entry.link = Some(link.to_vec());
            }
            archive.max_timestamp = archive.max_timestamp.max(entry.timestamp);
            if name.starts_with(b".phar/.metadata") {
                let invalid = || {
                    format!(
                        "phar error: tar-based phar \"{shown}\" has invalid metadata in magic file \"{}\"",
                        show(&name)
                    )
                };
                if size > total || data.len() != size {
                    return Err(invalid());
                }
                if name == METADATA {
                    if archive.metadata.is_set() {
                        return Err(invalid());
                    }
                    archive.metadata = Metadata::stored(data);
                } else if let Some(file) = described(&name).and_then(|f| archive.manifest.get_mut(f)) {
                    if file.metadata.is_set() {
                        return Err(invalid());
                    }
                    file.metadata = Metadata::stored(data);
                }
            }
            if !has_alias && name == b".phar/alias.txt" {
                if size > 511 {
                    return Err(format!(
                        "phar error: tar-based phar \"{shown}\" has alias that is larger than 511 bytes, cannot process"
                    ));
                }
                if data.len() != size {
                    return Err(format!("phar error: Unable to read alias from tar-based phar \"{shown}\""));
                }
                if !names::is_valid_alias(data) {
                    let alias = if size > 50 { [&data[..50], b"..."].concat() } else { data.to_vec() };
                    return Err(format!(
                        "phar error: invalid alias \"{}\" in tar-based phar \"{shown}\"",
                        show(&alias)
                    ));
                }
                archive.alias = data.to_vec();
                archive.temporary_alias = false;
                has_alias = true;
            }
            archive.manifest.insert(name, entry);
            if !matches!(kind, TAR_LINK | TAR_SYMLINK | b'3' | b'4' | TAR_DIR | b'6') && rounded > 0 {
                skip = Some(rounded);
            }
        }
        if let Some(skip) = skip {
            at += skip;
            if at > total {
                return Err(corrupt("truncated"));
            }
        }
        if at == total {
            break;
        }
        header = block(at).ok_or_else(|| corrupt("truncated"))?;
        at += 512;
    }
    archive.is_data = !archive.manifest.contains_key(b".phar/stub.php".as_slice());
    if !archive.is_data && require_hash && archive.signature.is_none() {
        return Err(format!("tar-based phar \"{shown}\" does not have a signature"));
    }
    archive.file = file.into();
    Ok(archive)
}

/// Writes a number right aligned in `field`; false when it does not fit.
fn octal(field: &mut [u8], mut value: u32) -> bool {
    for digit in field.iter_mut().rev() {
        *digit = b'0' + (value & 7) as u8;
        value >>= 3;
    }
    value == 0
}

fn header_for(fname: &[u8], name: &[u8], entry: &Entry, size: u32) -> Result<[u8; 512], String> {
    let phar = show(fname);
    let shown = show(name);
    let cannot = |what: String| format!("tar-based phar \"{phar}\" cannot be created, {what}");
    let mut header = [0u8; 512];
    if name.len() > 100 {
        let too_long = || cannot(format!("filename \"{shown}\" is too long for tar file format"));
        if name.len() > 256 {
            return Err(too_long());
        }
        let from = name.len() - 101;
        let at = from + name[from..].iter().position(|&b| b == b'/').ok_or_else(too_long)?;
        if at > 155 {
            return Err(too_long());
        }
        header[345..345 + at].copy_from_slice(&name[..at]);
        header[..name.len() - at - 1].copy_from_slice(&name[at + 1..]);
    } else {
        header[..name.len()].copy_from_slice(name);
    }
    octal(&mut header[100..107], entry.flags & PERMISSIONS);
    if !octal(&mut header[124..135], size) {
        return Err(cannot(format!("filename \"{shown}\" is too large for tar file format")));
    }
    if !octal(&mut header[136..147], entry.timestamp) {
        return Err(cannot(format!("file modification time of file \"{shown}\" is too large for tar file format")));
    }
    header[156] = entry.tar_type;
    if let Some(link) = &entry.link {
        if link.len() >= 100 {
            return Err(cannot(format!("link \"{}\" is too long for format", show(link))));
        }
        header[157..157 + link.len()].copy_from_slice(link);
    }
    header[257..262].copy_from_slice(b"ustar");
    header[263..265].copy_from_slice(b"00");
    header[148..156].fill(b' ');
    let sum = checksum(&header);
    octal(&mut header[148..155], sum);
    Ok(header)
}

fn append(out: &mut Vec<u8>, header: [u8; 512], data: &[u8]) {
    out.extend_from_slice(&header);
    out.extend_from_slice(data);
    out.resize(out.len().next_multiple_of(512), 0);
}

/// A file the archive keeps about itself.
fn magic_file(data: Vec<u8>) -> Entry {
    let mut entry = Entry::new(false, true);
    entry.set_data(data);
    entry
}

/// Puts the alias and the stub into the manifest, as `.phar` files. Tar and
/// zip archives do this the same way.
pub fn add_magic_files(archive: &mut Archive, stub: Option<&[u8]>, is_default: bool, format: &str) -> Result<(), String> {
    if !archive.temporary_alias && !archive.alias.is_empty() {
        let alias = archive.alias.clone();
        archive.manifest.insert(b".phar/alias.txt".to_vec(), magic_file(alias));
    } else {
        archive.manifest.shift_remove(b".phar/alias.txt".as_slice());
    }
    let generic = if format == "tar" {
        STUB.to_vec()
    } else {
        b"<?php // zip-based phar archive stub file\n__HALT_COMPILER();".to_vec()
    };
    let name = b".phar/stub.php".to_vec();
    match stub {
        Some(stub) if !is_default => {
            let Some(at) = super::format::find_halt(stub) else {
                return Err(format!("illegal stub for {format}-based phar \"{}\"", show(&archive.fname)));
            };
            let data = [&stub[..at + super::format::HALT.len()], b" ?>\r\n"].concat();
            archive.manifest.insert(name, magic_file(data));
        }
        _ if is_default => {
            archive.manifest.insert(name, magic_file(generic));
        }
        _ => {
            archive.manifest.entry(name).or_insert_with(|| magic_file(generic));
        }
    }
    Ok(())
}

/// Brings the magic metadata files in line with the metadata.
fn set_metadata_files(archive: &mut Archive) {
    if archive.metadata.is_set() {
        let data = archive.metadata.bytes.clone();
        archive.manifest.insert(METADATA.to_vec(), magic_file(data));
    } else {
        archive.manifest.shift_remove(METADATA);
    }
    let orphans: Vec<Vec<u8>> = archive
        .manifest
        .keys()
        .filter(|name| described(name).is_some_and(|file| !archive.manifest.contains_key(file)))
        .cloned()
        .collect();
    for name in orphans {
        archive.manifest.shift_remove(&name);
    }
    let changed: Vec<(Vec<u8>, Vec<u8>)> = archive
        .manifest
        .iter()
        .filter(|(name, entry)| entry.is_modified && !name.starts_with(b".phar/.metadata"))
        .map(|(name, entry)| ([METADATA_DIR, name, METADATA_END].concat(), entry.metadata.bytes.clone()))
        .collect();
    for (name, data) in changed {
        if data.is_empty() {
            archive.manifest.shift_remove(&name);
        } else {
            archive.manifest.insert(name, magic_file(data));
        }
    }
}

/// The new contents of the file, without whole-file compression.
pub fn build(archive: &mut Archive, stub: Option<&[u8]>, is_default: bool) -> Result<Vec<u8>, String> {
    if !archive.is_data {
        add_magic_files(archive, stub, is_default, "tar")?;
    }
    set_metadata_files(archive);
    let mut out = Vec::new();
    let names: Vec<Vec<u8>> = archive.manifest.keys().cloned().collect();
    for name in names {
        if archive.manifest[&name].is_mounted() || name == b".phar/signature.bin" {
            continue;
        }
        archive.add_virtual_dirs(&name);
        // Tar files cannot compress single files.
        archive.manifest[&name].flags &= !COMPRESSION;
        let data = match archive.manifest[&name].link {
            Some(_) => std::rc::Rc::from(Vec::new()),
            None => archive.store(&name)?,
        };
        let entry = &mut archive.manifest[&name];
        let header = header_for(&archive.fname, &name, entry, data.len() as u32)?;
        append(&mut out, header, &data);
        entry.is_modified = false;
    }
    if !archive.is_data || archive.sig_flags != 0 {
        if signature::length(archive.sig_flags).is_none() && !signature::is_openssl(archive.sig_flags) {
            archive.sig_flags = signature::SHA256;
        }
        let signed = signature::sign(archive.sig_flags, &out, &archive.private_key, &show(&archive.fname))
            .map_err(|e| format!("phar error: unable to write signature to tar-based phar: {e}"))?;
        let mut data = archive.sig_flags.to_le_bytes().to_vec();
        data.extend_from_slice(&(signed.len() as u32).to_le_bytes());
        data.extend_from_slice(&signed);
        let mut entry = magic_file(Vec::new());
        entry.timestamp = now();
        let header = header_for(&archive.fname, b".phar/signature.bin", &entry, data.len() as u32)?;
        append(&mut out, header, &data);
        archive.signature = Some(signature::hex(&signed));
    }
    out.resize(out.len() + 1024, 0);
    Ok(out)
}
