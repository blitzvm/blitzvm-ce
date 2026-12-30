//! An open archive: its manifest and the contents of its files.
//! Follows php-src 8.6 ext/phar/phar_internal.h, util.c (BSD-3-Clause, The PHP Group and Contributors).

use flate2::read::{DeflateDecoder, GzDecoder};
use flate2::write::{DeflateEncoder, GzEncoder};
use indexmap::{IndexMap, IndexSet};
use blitz_runtime::Value;
use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::rc::Rc;

/// The bits of an entry's flags.
pub const PERMISSIONS: u32 = 0o777;
pub const COMPRESSION: u32 = 0xf000;
pub const COMPRESSED_GZ: u32 = 0x1000;
pub const COMPRESSED_BZ2: u32 = 0x2000;
pub const FILE_PERMISSIONS: u32 = 0o666;
pub const DIRECTORY_PERMISSIONS: u32 = 0o777;
/// The bits of an archive's flags.
pub const SIGNED: u32 = 0x0001_0000;
pub const WHOLE_COMPRESSION: u32 = 0x00f0_0000;
pub const WHOLE_GZ: u32 = 0x0010_0000;
pub const WHOLE_BZ2: u32 = 0x0020_0000;

pub const TAR_FILE: u8 = b'0';
pub const TAR_LINK: u8 = b'1';
pub const TAR_SYMLINK: u8 = b'2';
pub const TAR_DIR: u8 = b'5';

pub const API_VERSION: &str = "1.1.1";

pub fn show(bytes: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(bytes)
}

pub fn now() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as u32)
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(data);
    crc.sum()
}

/// Raw deflate, as entries are stored.
pub fn deflate(data: &[u8]) -> Vec<u8> {
    let mut out = DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    // Writing to a vector does not fail.
    let _ = out.write_all(data);
    out.finish().unwrap_or_default()
}

/// At most one byte more than `size`, which shows that there is too much.
pub fn inflate(data: &[u8], size: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    DeflateDecoder::new(data).take(size as u64 + 1).read_to_end(&mut out).ok()?;
    Some(out)
}

/// Whether bzip2 is there to compress and decompress with.
pub const HAS_BZ2: bool = cfg!(feature = "bz2");

/// Bzip2 as the `bzip2.compress` filter writes it.
#[cfg(feature = "bz2")]
pub fn bzip(data: &[u8]) -> Vec<u8> {
    let mut out = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::new(4));
    let _ = out.write_all(data);
    out.finish().unwrap_or_default()
}

/// What `data` unpacks to, looking no further than one byte past `limit`.
#[cfg(feature = "bz2")]
pub fn bunzip(data: &[u8], limit: u64) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    bzip2::read::BzDecoder::new(data).take(limit.saturating_add(1)).read_to_end(&mut out).ok()?;
    Some(out)
}

#[cfg(not(feature = "bz2"))]
pub fn bzip(data: &[u8]) -> Vec<u8> {
    data.to_vec()
}

#[cfg(not(feature = "bz2"))]
pub fn bunzip(_data: &[u8], _limit: u64) -> Option<Vec<u8>> {
    None
}

/// A whole archive compressed with gzip.
pub fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = GzEncoder::new(Vec::new(), flate2::Compression::default());
    let _ = out.write_all(data);
    out.finish().unwrap_or_default()
}

pub fn gunzip(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    GzDecoder::new(data).read_to_end(&mut out).ok()?;
    Some(out)
}

/// Metadata of an archive or a file: serialized as it is stored, and the value
/// itself when the script set it.
#[derive(Clone, Default)]
pub struct Metadata {
    pub bytes: Vec<u8>,
    pub value: Option<Value>,
}

impl Metadata {
    pub fn stored(bytes: &[u8]) -> Metadata {
        Metadata { bytes: bytes.to_vec(), value: None }
    }

    pub fn is_set(&self) -> bool {
        !self.bytes.is_empty() || self.value.is_some()
    }
}

/// Where the content of a file is.
#[derive(Clone)]
pub enum Content {
    /// As the archive stores it, with the compression it is stored with.
    Stored(Rc<[u8]>, u32),
    /// Written by the script and not yet stored.
    Open(Rc<RefCell<Vec<u8>>>),
    /// A file or directory outside, put here by `Phar::mount`.
    Mounted(Vec<u8>),
}

/// The streams open on a file.
#[derive(Default)]
pub struct Handles {
    pub readers: Cell<u32>,
    pub writers: Cell<u32>,
}

pub struct Entry {
    pub content: Content,
    pub size: u32,
    pub stored_size: u32,
    pub timestamp: u32,
    pub crc32: u32,
    pub flags: u32,
    pub metadata: Metadata,
    pub is_dir: bool,
    /// Changed since the archive was last written.
    pub is_modified: bool,
    pub is_crc_checked: bool,
    pub tar_type: u8,
    pub link: Option<Vec<u8>>,
    /// What reading finds wrong with a file of a damaged zip archive.
    pub damage: Option<String>,
    pub handles: Rc<Handles>,
}

impl Entry {
    /// A new, empty file or directory.
    pub fn new(is_dir: bool, is_tar: bool) -> Entry {
        Entry {
            content: Content::Open(Rc::default()),
            size: 0,
            stored_size: 0,
            timestamp: now(),
            crc32: 0,
            flags: if is_dir { DIRECTORY_PERMISSIONS } else { FILE_PERMISSIONS },
            metadata: Metadata::default(),
            is_dir,
            is_modified: true,
            is_crc_checked: true,
            tar_type: match (is_tar, is_dir) {
                (false, _) => 0,
                (true, false) => TAR_FILE,
                (true, true) => TAR_DIR,
            },
            link: None,
            damage: None,
            handles: Rc::default(),
        }
    }

    pub fn is_mounted(&self) -> bool {
        matches!(self.content, Content::Mounted(_))
    }

    pub fn compression(&self) -> u32 {
        self.flags & COMPRESSION
    }

    /// Replaces the content.
    pub fn set_data(&mut self, data: Vec<u8>) {
        self.size = data.len() as u32;
        self.stored_size = self.size;
        self.content = Content::Open(Rc::new(RefCell::new(data)));
        self.is_modified = true;
        self.is_crc_checked = true;
    }
}

/// A copy that shares nothing a later write could change.
impl Clone for Entry {
    fn clone(&self) -> Entry {
        let content = match &self.content {
            Content::Open(data) => Content::Open(Rc::new(RefCell::new(data.borrow().clone()))),
            other => other.clone(),
        };
        Entry {
            content,
            metadata: self.metadata.clone(),
            link: self.link.clone(),
            damage: self.damage.clone(),
            handles: Rc::default(),
            ..*self
        }
    }
}

pub struct Archive {
    /// The absolute path of the file.
    pub fname: Vec<u8>,
    /// The other name it goes by: `fname` itself when it has none.
    pub alias: Vec<u8>,
    pub temporary_alias: bool,
    pub version: String,
    /// The file as last read or written, without whole-file compression.
    pub file: Rc<[u8]>,
    /// The length of the stub of a phar.
    pub halt_offset: usize,
    pub manifest: IndexMap<Vec<u8>, Entry>,
    /// The directories implied by the names of files.
    pub virtual_dirs: IndexSet<Vec<u8>>,
    pub mounted_dirs: IndexSet<Vec<u8>>,
    pub flags: u32,
    pub sig_flags: u32,
    /// In hexadecimal, when the archive is signed.
    pub signature: Option<String>,
    /// The key for an OpenSSL signature.
    pub private_key: Vec<u8>,
    pub metadata: Metadata,
    pub max_timestamp: u32,
    pub is_zip: bool,
    pub is_tar: bool,
    /// A `PharData` archive, which `phar.readonly` does not protect.
    pub is_data: bool,
    pub is_writeable: bool,
    /// Not yet written to disk.
    pub is_brandnew: bool,
    /// Between `startBuffering` and `stopBuffering`.
    pub do_not_flush: bool,
    pub is_modified: bool,
    /// PHP has closed its handle on the file: nothing held the archive since
    /// it was last used (`phar_archive_delref`). The file must still be there
    /// to be read again.
    pub closed: bool,
}

impl Archive {
    pub fn new(fname: Vec<u8>) -> Archive {
        Archive {
            alias: fname.clone(),
            fname,
            temporary_alias: true,
            version: API_VERSION.to_string(),
            file: Rc::from(Vec::new()),
            halt_offset: 0,
            manifest: IndexMap::new(),
            virtual_dirs: IndexSet::new(),
            mounted_dirs: IndexSet::new(),
            flags: 0,
            sig_flags: 0,
            signature: None,
            private_key: Vec::new(),
            metadata: Metadata::default(),
            max_timestamp: 0,
            is_zip: false,
            is_tar: false,
            is_data: false,
            is_writeable: false,
            is_brandnew: false,
            do_not_flush: false,
            is_modified: false,
            closed: false,
        }
    }

    /// The first file whose content is still only in the archive's file.
    pub fn first_unread(&self) -> Option<&[u8]> {
        let stored = |e: &Entry| !e.is_dir && matches!(e.content, Content::Stored(..));
        self.manifest.iter().find(|(_, e)| stored(e)).map(|(name, _)| name.as_slice())
    }

    pub fn add_virtual_dirs(&mut self, name: &[u8]) {
        let mut name = name;
        while let Some(at) = name.iter().rposition(|&b| b == b'/') {
            name = &name[..at];
            if name.is_empty() || !self.virtual_dirs.insert(name.to_vec()) {
                break;
            }
        }
    }

    /// Adds an entry as it was read from a file.
    pub fn add(&mut self, name: Vec<u8>, entry: Entry) {
        self.add_virtual_dirs(&name);
        self.max_timestamp = self.max_timestamp.max(entry.timestamp);
        self.manifest.entry(name).or_insert(entry);
    }

    /// The entry a link leads to, or the entry itself.
    pub fn link_source<'a>(&'a self, name: &'a [u8]) -> Option<&'a [u8]> {
        let mut name = name;
        for _ in 0..=self.manifest.len() {
            let entry = self.manifest.get(name)?;
            let Some(link) = &entry.link else { return Some(name) };
            // An absolute target, one from the root or one beside the link.
            let beside = match link.strip_prefix(b"/") {
                Some(rest) => rest.to_vec(),
                None => match name.iter().rposition(|&b| b == b'/') {
                    Some(at) => [&name[..=at], link].concat(),
                    None => link.clone(),
                },
            };
            let found = self.manifest.get_key_value(link).or_else(|| self.manifest.get_key_value(&beside))?;
            name = found.0;
        }
        None
    }

    /// Why a mounted file cannot be read.
    pub fn unopened(&self, path: &[u8]) -> String {
        format!("phar error: cannot open mounted file \"{}\" in phar \"{}\"", show(path), show(&self.fname))
    }

    /// The file outside the archive that a mounted entry stands for.
    pub fn mounted_outside(&self, name: &[u8]) -> Option<&[u8]> {
        let Content::Mounted(path) = &self.manifest.get(self.link_source(name)?)?.content else {
            return None;
        };
        // A file of this same archive mounted under another name.
        match path.strip_prefix(b"phar://").and_then(|p| p.strip_prefix(self.fname.as_slice())) {
            Some(own) => self.mounted_outside(own.strip_prefix(b"/")?),
            None => Some(path),
        }
    }

    /// The content of a file of the archive, uncompressed and checked. One
    /// mounted from outside is read by `entry::content`.
    pub fn content(&self, name: &[u8]) -> Result<Vec<u8>, String> {
        let phar = show(&self.fname);
        let missing = || format!("phar error: \"{}\" is not a file in phar \"{phar}\"", show(name));
        let is_link = self.manifest.get(name).is_some_and(|entry| entry.link.is_some());
        // Links that lead nowhere, or round in a circle, are empty.
        let Some(name) = self.link_source(name) else {
            return if is_link { Ok(Vec::new()) } else { Err(missing()) };
        };
        let entry = self.manifest.get(name).ok_or_else(missing)?;
        let shown = show(name);
        if let Some(damage) = &entry.damage {
            return Err(damage.clone());
        }
        match &entry.content {
            Content::Open(data) => Ok(data.borrow().clone()),
            Content::Mounted(path) => {
                // A file of this same archive mounted under another name.
                let own = path.strip_prefix(b"phar://").and_then(|p| p.strip_prefix(self.fname.as_slice()));
                let content = own.and_then(|p| p.strip_prefix(b"/")).and_then(|own| self.content(own).ok());
                content.ok_or_else(|| self.unopened(path))
            }
            Content::Stored(data, compression) => {
                let content = match *compression {
                    0 => data.to_vec(),
                    COMPRESSED_GZ => inflate(data, entry.size as usize).ok_or_else(|| {
                        format!("phar error: internal corruption of phar \"{phar}\" (actual filesize mismatch on file \"{shown}\")")
                    })?,
                    COMPRESSED_BZ2 if HAS_BZ2 => bunzip(data, u64::from(entry.size)).ok_or_else(|| {
                        format!("phar error: internal corruption of phar \"{phar}\" (actual filesize mismatch on file \"{shown}\")")
                    })?,
                    _ => {
                        return Err(format!(
                            "phar error: unable to read phar \"{phar}\" (cannot create bzip2.decompress filter while decompressing file \"{shown}\")"
                        ));
                    }
                };
                if content.len() != entry.size as usize {
                    return Err(format!(
                        "phar error: internal corruption of phar \"{phar}\" (actual filesize mismatch on file \"{shown}\")"
                    ));
                }
                if crc32(&content) != entry.crc32 {
                    return Err(format!(
                        "phar error: internal corruption of phar \"{phar}\" (crc32 mismatch on file \"{shown}\")"
                    ));
                }
                Ok(content)
            }
        }
    }

    /// Stores a written file as its flags say, before the archive is written.
    /// The bytes are what goes into the file.
    pub fn store(&mut self, name: &[u8]) -> Result<Rc<[u8]>, String> {
        let entry = &self.manifest[name];
        let wanted = entry.compression();
        if let Content::Stored(data, compression) = &entry.content
            && *compression == wanted
        {
            return Ok(data.clone());
        }
        if entry.is_dir {
            return Ok(Rc::from(Vec::new()));
        }
        if wanted == COMPRESSED_BZ2 && !HAS_BZ2 {
            return Err(format!(
                "unable to bzip2 compress file \"{}\" to new phar \"{}\"",
                show(name),
                show(&self.fname)
            ));
        }
        let content = self.content(name)?;
        let checksum = crc32(&content);
        let size = content.len() as u32;
        let data: Rc<[u8]> = match wanted {
            COMPRESSED_GZ => deflate(&content).into(),
            COMPRESSED_BZ2 => bzip(&content).into(),
            _ => content.into(),
        };
        let entry = &mut self.manifest[name];
        entry.size = size;
        entry.crc32 = checksum;
        entry.stored_size = data.len() as u32;
        entry.content = Content::Stored(data.clone(), wanted);
        entry.is_crc_checked = true;
        entry.link = None;
        Ok(data)
    }

    /// Whether the name is a directory, written down or implied.
    pub fn is_directory(&self, name: &[u8]) -> bool {
        name.is_empty() || self.virtual_dirs.contains(name) || self.manifest.get(name).is_some_and(|e| e.is_dir)
    }
}
