//! The phar file format: a stub, a manifest, the files and a signature.
//! Follows php-src 8.6 ext/phar/phar.c (BSD-3-Clause, The PHP Group and Contributors).

use super::archive::*;
use super::{names, signature};
use crate::interp::Interp;

pub const HALT: &[u8] = b"__HALT_COMPILER();";
const DEFAULT_STUB: &str = include_str!("stub.php");

pub fn find_halt(data: &[u8]) -> Option<usize> {
    data.windows(HALT.len()).position(|w| w.eq_ignore_ascii_case(HALT))
}

/// The stub `setDefaultStub` writes.
pub fn default_stub(index: Option<&[u8]>, web: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let index = index.unwrap_or(b"index.php");
    let web = web.unwrap_or(b"index.php");
    if index.len() > 400 {
        return Err(format!(
            "Illegal filename passed in for stub creation, was {} characters long, and only 400 or less is allowed",
            index.len()
        ));
    }
    if web.len() > 400 {
        return Err(format!(
            "Illegal web filename passed in for stub creation, was {} characters long, and only 400 or less is allowed",
            web.len()
        ));
    }
    // The stub says how long it is, for the extracting code in it.
    let length = index.len() + web.len() + 6643;
    let template = DEFAULT_STUB.as_bytes();
    let mut out = Vec::new();
    let mut rest = template;
    for (marker, value) in [("@WEB@", web), ("@INDEX@", index), ("@LEN@", length.to_string().as_bytes())] {
        let at = rest.windows(marker.len()).position(|w| w == marker.as_bytes()).unwrap_or(rest.len());
        out.extend_from_slice(&rest[..at]);
        out.extend_from_slice(value);
        rest = rest.get(at + marker.len()..).unwrap_or_default();
    }
    out.extend_from_slice(rest);
    Ok(out)
}

/// Reads numbers and strings from the manifest, little endian.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn bytes(&mut self, length: usize) -> Option<&'a [u8]> {
        let bytes = self.data.get(self.at..self.at.checked_add(length)?)?;
        self.at += length;
        Some(bytes)
    }

    fn number(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }

    fn string(&mut self) -> Option<&'a [u8]> {
        let length = self.number()? as usize;
        self.bytes(length)
    }
}

pub fn number_at(data: &[u8], at: usize) -> u32 {
    data.get(at..at + 4).and_then(|b| b.try_into().ok()).map_or(0, u32::from_le_bytes)
}

/// Checks the signature at the end of the file, and gives its kind and
/// hexadecimal form.
fn read_signature(interp: &Interp, data: &[u8], fname: &[u8]) -> Result<(u32, String), String> {
    let shown = show(fname);
    let broken = || format!("phar \"{shown}\" has a broken signature");
    if data.len() < 28 || !data.ends_with(b"GBMB") {
        return Err(broken());
    }
    let mut end = data.len() - 8;
    let kind = number_at(data, end);
    let length = if signature::is_openssl(kind) {
        end -= 4;
        let length = number_at(data, end) as usize;
        if length == 0 || length >= end {
            return Err(format!("phar \"{shown}\" openssl signature could not be read"));
        }
        length
    } else {
        let Some(length) = signature::length(kind) else {
            return Err(format!("phar \"{shown}\" has a broken or unsupported signature"));
        };
        length
    };
    let start = end.checked_sub(length).ok_or_else(broken)?;
    signature::verify(interp, kind, &data[..start], &data[start..end], fname).map_err(|why| {
        let what = match kind {
            signature::MD5 => "MD5",
            signature::SHA1 => "SHA1",
            signature::SHA256 => "SHA256",
            signature::SHA512 => "SHA512",
            _ => "openssl",
        };
        format!("phar \"{shown}\" {what} signature could not be verified: {why}")
    })?;
    Ok((kind, signature::hex(&data[start..end])))
}

/// Reads a phar. `halt` is where `__HALT_COMPILER();` ends.
pub fn parse(
    interp: &Interp,
    fname: &[u8],
    file: Vec<u8>,
    halt: usize,
    alias: Option<&[u8]>,
    compression: u32,
    require_hash: bool,
) -> Result<Archive, String> {
    let shown = show(fname);
    let corrupt = |what: &str| format!("internal corruption of phar \"{shown}\" ({what})");
    let mut halt = halt;
    let after = file.get(halt..).unwrap_or_default();
    if after.len() < 3 {
        return Err(corrupt("truncated manifest at stub end"));
    }
    if matches!(&after[..3], b" ?>" | b"\n?>") {
        halt += 3;
        match file.get(halt) {
            None => return Err(corrupt("truncated manifest at stub end")),
            Some(b'\r') if file.get(halt + 1) != Some(&b'\n') => {
                return Err(corrupt("truncated manifest at stub end"));
            }
            Some(b'\r') => halt += 2,
            Some(b'\n') => halt += 1,
            Some(_) => {}
        }
    }
    let mut head = Reader { data: &file, at: halt };
    let length = head.number().ok_or_else(|| corrupt("truncated manifest at manifest length"))? as usize;
    if length > 100 * 1_048_576 {
        return Err(format!("manifest cannot be larger than 100 MB in phar \"{shown}\""));
    }
    let header = || corrupt("truncated manifest header");
    let manifest = head.bytes(length).filter(|_| length >= 18).ok_or_else(header)?;
    let mut reader = Reader { data: manifest, at: 0 };
    let count = reader.number().ok_or_else(header)? as usize;
    if count == 0 {
        return Err(format!(
            "in phar \"{shown}\", manifest claims to have zero entries.  Phars must have at least 1 entry"
        ));
    }
    let version = reader.bytes(2).ok_or_else(header)?;
    let version = u16::from_be_bytes([version[0], version[1]]);
    if version & 0xfff0 < 0x1000 {
        return Err(format!(
            "phar \"{shown}\" is API version {}.{}.{}, and cannot be processed",
            version >> 12,
            (version >> 8) & 0xf,
            (version >> 4) & 0xf
        ));
    }
    let flags = reader.number().ok_or_else(header)?;
    let mut archive = Archive::new(fname.to_vec());
    archive.flags = (flags & !WHOLE_COMPRESSION) | compression;
    if archive.flags & SIGNED != 0 {
        let (kind, hex) = read_signature(interp, &file, fname)?;
        archive.sig_flags = kind;
        archive.signature = Some(hex);
    } else if require_hash {
        return Err(format!("phar \"{shown}\" does not have a signature"));
    }
    let alias_length = reader.number().ok_or_else(header)? as usize;
    if alias_length > manifest.len() - reader.at {
        return Err(corrupt("buffer overrun"));
    }
    if length < 18 + alias_length {
        return Err(header());
    }
    let stored_alias = reader.bytes(alias_length).ok_or_else(header)?;
    let alias = alias.filter(|a| !a.is_empty());
    if !stored_alias.is_empty() {
        if let Some(alias) = alias
            && alias != stored_alias
        {
            return Err(format!(
                "cannot load phar \"{shown}\" with implicit alias \"{}\" under different alias \"{}\"",
                show(stored_alias),
                show(alias)
            ));
        }
        archive.alias = stored_alias.to_vec();
        archive.temporary_alias = false;
    } else if let Some(alias) = alias {
        archive.alias = alias.to_vec();
    }
    if count > (length - 18 - alias_length) / 21 {
        return Err(corrupt("too many manifest entries for size of manifest"));
    }
    let metadata_length = reader.number().ok_or_else(header)? as usize;
    let metadata = reader.bytes(metadata_length).ok_or_else(|| corrupt("trying to read past buffer end"))?;
    archive.metadata = Metadata::stored(metadata);
    let mut offset = halt + length + 4;
    for _ in 0..count {
        let entry_corrupt = || corrupt("truncated manifest entry");
        if reader.at + 28 > manifest.len() {
            return Err(entry_corrupt());
        }
        let name_length = reader.number().ok_or_else(entry_corrupt)? as usize;
        if name_length == 0 {
            return Err(format!("zero-length filename encountered in phar \"{shown}\""));
        }
        let mut name = reader.bytes(name_length).ok_or_else(entry_corrupt)?;
        let is_dir = version & 0xfff0 >= 0x1110 && name.ends_with(b"/");
        // A name that ends in a slash implies the directory before it.
        archive.add_virtual_dirs(name);
        if is_dir {
            name = &name[..name.len() - 1];
        }
        let size = reader.number().ok_or_else(entry_corrupt)?;
        let timestamp = reader.number().ok_or_else(entry_corrupt)?;
        let stored_size = reader.number().ok_or_else(entry_corrupt)?;
        let crc32 = reader.number().ok_or_else(entry_corrupt)?;
        let mut flags = reader.number().ok_or_else(entry_corrupt)?;
        if is_dir {
            flags |= DIRECTORY_PERMISSIONS;
        }
        let metadata = reader.string().ok_or_else(entry_corrupt)?;
        match flags & COMPRESSION {
            COMPRESSED_GZ => {}
            COMPRESSED_BZ2 if HAS_BZ2 => {}
            COMPRESSED_BZ2 => {
                return Err(format!("bz2 extension is required for bzip2 compressed .phar file \"{shown}\""));
            }
            _ if size != stored_size => {
                return Err(corrupt("compressed and uncompressed size does not match for uncompressed entry"));
            }
            _ => {}
        }
        let start = offset.min(file.len());
        let end = offset.saturating_add(stored_size as usize).min(file.len());
        offset = offset.saturating_add(stored_size as usize);
        archive.flags |= flags & COMPRESSION;
        let mut entry = Entry::new(is_dir, false);
        entry.content = Content::Stored(file[start..end].into(), flags & COMPRESSION);
        entry.size = size;
        entry.stored_size = stored_size;
        entry.timestamp = timestamp;
        entry.crc32 = crc32;
        entry.flags = flags;
        entry.metadata = Metadata::stored(metadata);
        entry.is_modified = false;
        entry.is_crc_checked = archive.flags & SIGNED != 0;
        archive.max_timestamp = archive.max_timestamp.max(timestamp);
        archive.manifest.entry(name.to_vec()).or_insert(entry);
    }
    archive.version = format!("{}.{}.{}", version >> 12, (version >> 8) & 0xf, (version >> 4) & 0xf);
    archive.halt_offset = halt;
    if !archive.temporary_alias && !names::is_valid_alias(&archive.alias) {
        return Err(format!("Cannot open archive \"{shown}\", invalid alias"));
    }
    archive.file = file.into();
    Ok(archive)
}

/// The new contents of the file, without whole-file compression.
pub fn build(archive: &mut Archive, stub: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let shown = show(&archive.fname).into_owned();
    let mut out = match stub {
        Some(stub) => {
            let Some(at) = find_halt(stub) else {
                return Err(format!("illegal stub for phar \"{shown}\" (__HALT_COMPILER(); is missing)"));
            };
            let mut out = stub[..at + HALT.len()].to_vec();
            out.extend_from_slice(b" ?>\r\n");
            out
        }
        None if archive.halt_offset != 0 && !archive.is_brandnew => {
            match archive.file.get(..archive.halt_offset) {
                Some(stub) => stub.to_vec(),
                None => return Err(format!("unable to copy stub of old phar to new phar \"{shown}\"")),
            }
        }
        None => default_stub(None, None)?,
    };
    let halt = out.len();
    let mut entries = Vec::new();
    let mut length = 0;
    let mut has_dirs = false;
    let mut flags = 0;
    let names: Vec<Vec<u8>> = archive.manifest.keys().cloned().collect();
    for name in names {
        if archive.manifest[&name].is_mounted() {
            continue;
        }
        archive.add_virtual_dirs(&name);
        let data = archive.store(&name)?;
        let entry = &archive.manifest[&name];
        has_dirs |= entry.is_dir;
        flags |= entry.compression();
        length += 4 + name.len() + 24 + entry.metadata.bytes.len() + usize::from(entry.is_dir);
        entries.push((name, data));
    }
    let alias: &[u8] = if archive.temporary_alias { b"" } else { &archive.alias };
    let metadata = &archive.metadata.bytes;
    let mut manifest_length = (length + alias.len() + 18 + metadata.len()) as u32;
    // The first byte must not look like the end of the stub's line.
    let pad = matches!(manifest_length.to_le_bytes()[0], b'\r' | b'\n');
    manifest_length += u32::from(pad);
    out.extend_from_slice(&manifest_length.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
    out.extend_from_slice(if has_dirs { &[0x11, 0x10] } else { &[0x11, 0x00] });
    out.extend_from_slice(&(flags | SIGNED).to_le_bytes());
    let string = |out: &mut Vec<u8>, value: &[u8]| {
        out.extend_from_slice(&(value.len() as u32).to_le_bytes());
        out.extend_from_slice(value);
    };
    string(&mut out, alias);
    string(&mut out, metadata);
    let time = now();
    for (name, data) in &entries {
        let entry = &archive.manifest[name];
        out.extend_from_slice(&((name.len() + usize::from(entry.is_dir)) as u32).to_le_bytes());
        out.extend_from_slice(name);
        if entry.is_dir {
            out.push(b'/');
        }
        for value in [entry.size, time, data.len() as u32, entry.crc32, entry.flags] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        string(&mut out, &entry.metadata.bytes);
    }
    if pad {
        out.push((metadata.len() as u32).to_le_bytes()[0]);
    }
    for (name, data) in &entries {
        if !archive.manifest[name].is_dir {
            out.extend_from_slice(data);
        }
    }
    if signature::length(archive.sig_flags).is_none() && !signature::is_openssl(archive.sig_flags) {
        archive.sig_flags = signature::SHA256;
    }
    let signed = signature::sign(archive.sig_flags, &out, &archive.private_key, &shown)
        .map_err(|e| format!("phar error: unable to write signature: {e}"))?;
    out.extend_from_slice(&signed);
    if signature::is_openssl(archive.sig_flags) {
        out.extend_from_slice(&(signed.len() as u32).to_le_bytes());
    }
    out.extend_from_slice(&archive.sig_flags.to_le_bytes());
    out.extend_from_slice(b"GBMB");
    archive.signature = Some(signature::hex(&signed));
    archive.halt_offset = halt;
    archive.flags = (archive.flags & WHOLE_COMPRESSION) | flags | SIGNED;
    for (_, entry) in &mut archive.manifest {
        entry.is_modified = false;
    }
    Ok(out)
}
