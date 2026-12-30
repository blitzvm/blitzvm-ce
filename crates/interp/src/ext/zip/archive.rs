//! An open archive and the changes made to it, which are written when it is
//! closed, as libzip keeps them.

use super::aes;
use super::format::{self, Cipher, Data, Entry, DEFLATE, DESCRIPTOR, ENCRYPTED, MAXIMUM, STORE, UTF8};
use super::names::shown;
use crate::ext::standard::file::basedir::Later;
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::rc::Rc;

pub const FL_NOCASE: i64 = 1;
pub const FL_NODIR: i64 = 2;
pub const FL_COMPRESSED: i64 = 4;
pub const FL_UNCHANGED: i64 = 8;
pub const FL_ENC_RAW: i64 = 64;
pub const FL_ENC_CP437: i64 = 4096;
pub const FL_OVERWRITE: i64 = 8192;
pub const FL_OPEN_FILE_NOW: i64 = 1 << 30;

pub const AFL_RDONLY: i64 = 2;
pub const AFL_IS_TORRENTZIP: i64 = 4;
pub const AFL_WANT_TORRENTZIP: i64 = 8;
pub const AFL_KEEP_EMPTY: i64 = 16;

pub const EM_NONE: i64 = 0;
pub const EM_PKWARE: i64 = 1;
/// AES with 128, 192 and 256 bits are this and the two after it.
pub const EM_AES_128: i64 = 257;
pub const EM_AES_256: i64 = 259;

const LENGTH_DIFFERS: &str = "Zip archive inconsistent: file length in header doesn't match actual file length";

/// libzip's error numbers.
pub mod er {
    pub const CRC: i64 = 7;
    pub const CHANGED: i64 = 15;
    pub const INCONS: i64 = 21;
    pub const ZIPCLOSED: i64 = 8;
    pub const NOENT: i64 = 9;
    pub const EXISTS: i64 = 10;
    pub const OPEN: i64 = 11;
    pub const ZLIB: i64 = 13;
    pub const COMPNOTSUPP: i64 = 16;
    pub const INVAL: i64 = 18;
    pub const DELETED: i64 = 23;
    pub const ENCRNOTSUPP: i64 = 24;
    pub const RDONLY: i64 = 25;
    pub const NOPASSWD: i64 = 26;
    pub const WRONGPASSWD: i64 = 27;
    pub const CANCELLED: i64 = 32;
}

const MESSAGES: [&str; 36] = [
    "No error",
    "Multi-disk zip archives not supported",
    "Renaming temporary file failed",
    "Closing zip archive failed",
    "Seek error",
    "Read error",
    "Write error",
    "CRC error",
    "Containing zip archive was closed",
    "No such file",
    "File already exists",
    "Can't open file",
    "Failure to create temporary file",
    "Zlib error",
    "Malloc failure",
    "Entry has been changed",
    "Compression method not supported",
    "Premature end of file",
    "Invalid argument",
    "Not a zip archive",
    "Internal error",
    "Zip archive inconsistent",
    "Can't remove file",
    "Entry has been deleted",
    "Encryption method not supported",
    "Read-only archive",
    "No password provided",
    "Wrong password provided",
    "Operation not supported",
    "Resource still in use",
    "Tell error",
    "Compressed data invalid",
    "Operation cancelled",
    "Unexpected length of data",
    "Not allowed by the current archive settings",
    "Possibly truncated or corrupted zip archive",
];

pub fn message(error: i64) -> &'static str {
    usize::try_from(error).ok().and_then(|i| MESSAGES.get(i)).copied().unwrap_or("Unknown error")
}

/// An entry's place in the archive: its index stays while the archive is open.
pub struct Slot {
    /// What it was when the archive was opened.
    original: Option<Entry>,
    pub entry: Entry,
    pub deleted: bool,
    pub changed: bool,
    /// The compression asked for, and its level; -1 leaves it to the writer.
    pub method: i64,
    pub level: u32,
    /// The encryption asked for, and its password.
    pub encryption: Option<(i64, Vec<u8>)>,
}

impl Slot {
    fn new(original: Option<Entry>, entry: Entry) -> Slot {
        let changed = original.is_none();
        Slot { original, entry, deleted: false, changed, method: -1, level: 0, encryption: None }
    }
}

pub struct Archive {
    /// The bytes of the archive that was opened.
    pub source: Rc<Vec<u8>>,
    pub slots: Vec<Slot>,
    pub comment: Vec<u8>,
    original_comment: Vec<u8>,
    /// The password for reading encrypted entries.
    pub password: Vec<u8>,
    /// The `AFL_` flags.
    pub flags: i64,
    pub opened_readonly: bool,
    /// Opened with `OVERWRITE` over a file, which is a change of it.
    replaces: bool,
}

/// What `statIndex` tells.
pub struct Stat {
    pub name: Vec<u8>,
    pub index: usize,
    pub crc: u32,
    pub size: u64,
    pub mtime: i64,
    pub compressed: u64,
    pub method: u16,
    pub encryption: i64,
}

fn zone() -> TimeZone {
    TimeZone::system()
}

/// The DOS date and time of a moment, in local time.
pub fn dos_time(seconds: i64) -> (u16, u16) {
    let moment = Timestamp::from_second(seconds).unwrap_or_default().to_zoned(zone()).datetime();
    let year = i64::from(moment.year()).clamp(1980, 2107) - 1980;
    let date = year << 9 | i64::from(moment.month()) << 5 | i64::from(moment.day());
    let time = i64::from(moment.hour()) << 11 | i64::from(moment.minute()) << 5 | i64::from(moment.second()) >> 1;
    (time as u16, date as u16)
}

fn unix_time(time: u16, date: u16) -> i64 {
    let (year, month, day) = (1980 + (date >> 9) as i16, (date >> 5 & 15) as i8, (date & 31) as i8);
    let (hour, minute, second) = ((time >> 11) as i8, (time >> 5 & 63) as i8, (time & 31) as i8 * 2);
    let moment = DateTime::new(year, month.clamp(1, 12), day.max(1), hour.min(23), minute.min(59), second.min(59), 0);
    moment.ok().and_then(|m| m.to_zoned(zone()).ok()).map_or(0, |z| z.timestamp().as_second())
}

pub fn now() -> i64 {
    Timestamp::now().as_second()
}

/// The contents of an entry, and what reading to their end finds wrong.
pub struct Contents {
    pub data: Vec<u8>,
    pub damage: Option<&'static str>,
}

fn is_dir(name: &[u8]) -> bool {
    name.ends_with(b"/")
}

impl Archive {
    pub fn empty() -> Archive {
        Archive {
            source: Rc::default(),
            slots: Vec::new(),
            comment: Vec::new(),
            original_comment: Vec::new(),
            password: Vec::new(),
            flags: 0,
            opened_readonly: false,
            replaces: false,
        }
    }

    /// An empty one that takes a file's place.
    pub fn truncated() -> Archive {
        Archive { replaces: true, ..Archive::empty() }
    }

    pub fn open(source: Vec<u8>) -> Result<Archive, i64> {
        let (entries, comment) = if source.is_empty() { Default::default() } else { format::read(&source)? };
        let torrent = format::is_torrentzip(&source);
        Ok(Archive {
            source: Rc::new(source),
            slots: entries.into_iter().map(|e| Slot::new(Some(e.clone()), e)).collect(),
            original_comment: comment.clone(),
            comment,
            password: Vec::new(),
            flags: if torrent { AFL_IS_TORRENTZIP } else { 0 },
            opened_readonly: false,
            replaces: false,
        })
    }

    pub fn readonly(&self) -> bool {
        self.flags & AFL_RDONLY != 0
    }

    pub fn writable(&self) -> Result<(), i64> {
        if self.readonly() { Err(er::RDONLY) } else { Ok(()) }
    }

    pub fn set_flag(&mut self, flag: i64, value: bool) -> Result<(), i64> {
        if flag & AFL_IS_TORRENTZIP != 0 {
            return Err(er::INVAL);
        }
        if flag & AFL_RDONLY != 0 {
            // One opened read-only stays so.
            if self.opened_readonly {
                return Err(er::RDONLY);
            }
            if value && self.is_changed() {
                return Err(er::CHANGED);
            }
        } else {
            self.writable()?;
        }
        self.flags = if value { self.flags | flag } else { self.flags & !flag };
        Ok(())
    }

    /// The name of an entry as the flags ask for it.
    pub fn name_of<'a>(entry: &'a Entry, flags: i64) -> std::borrow::Cow<'a, [u8]> {
        match entry.flags & UTF8 != 0 || flags & FL_ENC_RAW != 0 {
            true => entry.name.as_slice().into(),
            false => shown(&entry.name),
        }
    }

    /// The entry at an index, as it is or as it was.
    pub fn entry(&self, index: i64, flags: i64) -> Result<&Entry, i64> {
        let slot = usize::try_from(index).ok().and_then(|i| self.slots.get(i)).ok_or(er::INVAL)?;
        if flags & FL_UNCHANGED != 0 {
            return slot.original.as_ref().ok_or(er::INVAL);
        }
        if slot.deleted { Err(er::DELETED) } else { Ok(&slot.entry) }
    }

    /// The index of a slot that holds an entry, for changing it.
    fn live(&self, index: i64) -> Result<usize, i64> {
        self.writable()?;
        self.entry(index, 0)?;
        Ok(index as usize)
    }

    pub fn change(&mut self, index: i64) -> Result<&mut Slot, i64> {
        let at = self.live(index)?;
        let slot = &mut self.slots[at];
        slot.changed = true;
        Ok(slot)
    }

    pub fn locate(&self, name: &[u8], flags: i64) -> Result<usize, i64> {
        let same = |entry: &Entry| {
            let shown = Self::name_of(entry, flags);
            let mut candidate = &shown[..];
            if flags & FL_NODIR != 0
                && let Some(at) = candidate.iter().rposition(|&b| b == b'/')
            {
                candidate = &candidate[at + 1..];
            }
            if flags & FL_NOCASE != 0 { candidate.eq_ignore_ascii_case(name) } else { candidate == name }
        };
        let found = self.slots.iter().position(|slot| match flags & FL_UNCHANGED != 0 {
            true => slot.original.as_ref().is_some_and(same),
            false => !slot.deleted && same(&slot.entry),
        });
        found.ok_or(er::NOENT)
    }

    fn new_entry(name: &[u8], data: Data, size: u64, mtime: i64, mode: u32) -> Entry {
        let (time, date) = dos_time(mtime);
        let flags = if !name.is_ascii() && std::str::from_utf8(name).is_ok() { UTF8 } else { 0 };
        Entry {
            name: name.to_vec(),
            comment: Vec::new(),
            data,
            method: STORE,
            flags,
            time,
            date,
            crc: 0,
            compressed: size,
            size,
            aes: None,
            made_by: 0x033f,
            needed: 20,
            internal: 0,
            external: mode << 16,
            extra: Vec::new(),
        }
    }

    /// Adds contents under a name, or with `FL_OVERWRITE` puts them in place
    /// of the entry that has it. The index.
    pub fn add(&mut self, name: &[u8], data: Data, size: u64, mtime: i64, mode: u32, flags: i64) -> Result<usize, i64> {
        self.writable()?;
        if name.len() > 0xffff {
            return Err(er::INVAL);
        }
        let mut entry = Self::new_entry(name, data, size, mtime, mode);
        if flags & FL_ENC_CP437 != 0 {
            entry.flags &= !UTF8;
        }
        match self.locate(&Self::name_of(&entry, 0), 0) {
            Ok(_) if flags & FL_OVERWRITE == 0 => Err(er::EXISTS),
            Ok(index) => {
                let slot = &mut self.slots[index];
                slot.entry = Entry { comment: slot.entry.comment.clone(), ..entry };
                slot.changed = true;
                Ok(index)
            }
            Err(_) => {
                self.slots.push(Slot::new(None, entry));
                Ok(self.slots.len() - 1)
            }
        }
    }

    /// Puts other contents in an entry's place, keeping its name.
    pub fn replace(&mut self, index: i64, data: Data, size: u64, mtime: i64) -> Result<(), i64> {
        let slot = self.change(index)?;
        let entry = Self::new_entry(&slot.entry.name, data, size, mtime, slot.entry.external >> 16);
        slot.entry = Entry { comment: slot.entry.comment.clone(), ..entry };
        Ok(())
    }

    pub fn delete(&mut self, index: i64) -> Result<(), i64> {
        let slot = self.change(index)?;
        slot.deleted = true;
        Ok(())
    }

    pub fn rename(&mut self, index: i64, name: &[u8]) -> Result<(), i64> {
        let at = self.live(index)?;
        // A directory stays one, and a file stays a file.
        if name.is_empty() || name.len() > 0xffff || is_dir(name) != is_dir(&self.slots[at].entry.name) {
            return Err(er::INVAL);
        }
        if self.locate(name, 0).is_ok_and(|other| other != at) {
            return Err(er::EXISTS);
        }
        let slot = self.change(index)?;
        slot.entry.name = name.to_vec();
        Ok(())
    }

    pub fn unchange(&mut self, index: i64) -> Result<(), i64> {
        let slot = usize::try_from(index).ok().and_then(|i| self.slots.get_mut(i)).ok_or(er::INVAL)?;
        match &slot.original {
            Some(original) => *slot = Slot::new(Some(original.clone()), original.clone()),
            None => slot.deleted = true,
        }
        Ok(())
    }

    pub fn unchange_comment(&mut self) {
        self.comment.clone_from(&self.original_comment);
    }

    pub fn stat(&self, index: i64, flags: i64) -> Result<Stat, i64> {
        let entry = self.entry(index, flags)?;
        // What has not been written is as it will be read.
        let pending = !matches!(entry.data, Data::Archived { .. });
        // What has been asked for is told before it is written.
        let asked = self.slots[index as usize].encryption.as_ref().filter(|_| flags & FL_UNCHANGED == 0);
        let encryption = match entry.aes {
            _ if pending => EM_NONE,
            _ if asked.is_some() => asked.map_or(EM_NONE, |(method, _)| *method),
            _ if entry.flags & ENCRYPTED == 0 => EM_NONE,
            Some(strength) => EM_AES_128 + i64::from(strength) - 1,
            None => EM_PKWARE,
        };
        Ok(Stat {
            name: Self::name_of(entry, flags).into_owned(),
            index: index as usize,
            crc: entry.crc,
            size: entry.size,
            mtime: unix_time(entry.time, entry.date),
            compressed: entry.compressed,
            method: entry.method,
            encryption,
        })
    }

    /// The contents of an entry; with `FL_COMPRESSED` as they are packed.
    pub fn contents(&self, index: i64, flags: i64, password: Option<&[u8]>) -> Result<Contents, i64> {
        let entry = self.entry(index, flags)?;
        let sound = |data| Ok(Contents { data, damage: None });
        match &entry.data {
            Data::Bytes(bytes) => sound(bytes.to_vec()),
            Data::File { path, start, length, restriction } => sound(read_part(restriction, path, *start, *length)?),
            Data::Archived { local } => {
                let stored = format::stored(&self.source, entry, *local).ok_or(format::INCONSISTENT)?;
                let mut authentic = true;
                let mut data = std::borrow::Cow::Borrowed(stored);
                if entry.flags & ENCRYPTED != 0 {
                    // Method 99 is left where the AES field is missing.
                    if entry.method == 99 {
                        return Err(er::ENCRNOTSUPP);
                    }
                    let password = password.filter(|p| !p.is_empty()).unwrap_or(&self.password);
                    if password.is_empty() {
                        return Err(er::NOPASSWD);
                    }
                    if let Some(strength) = entry.aes {
                        let (plain, right) = aes::decrypt(strength, password, stored).map_err(|failure| match failure {
                            aes::Failure::Password => er::WRONGPASSWD,
                            aes::Failure::Truncated => format::INCONSISTENT,
                        })?;
                        (data, authentic) = (plain.into(), right);
                    } else {
                        let mut plain = Cipher::new(password).decrypt(stored);
                        let check =
                            if entry.flags & DESCRIPTOR != 0 { (entry.time >> 8) as u8 } else { (entry.crc >> 24) as u8 };
                        if plain.get(11) != Some(&check) {
                            return Err(er::WRONGPASSWD);
                        }
                        data = plain.split_off(12).into();
                    }
                }
                if flags & FL_COMPRESSED != 0 {
                    return sound(data.into_owned());
                }
                let mut damage = None;
                let out = match entry.method {
                    STORE => {
                        if data.len() as u64 != entry.size {
                            damage = Some(LENGTH_DIFFERS);
                        }
                        data.into_owned()
                    }
                    DEFLATE => match format::inflate(&data) {
                        Some(out) => out,
                        None => return Ok(Contents { data: Vec::new(), damage: Some(message(er::ZLIB)) }),
                    },
                    _ => return Err(er::COMPNOTSUPP),
                };
                // AES may leave the checksum out, having its own code.
                let checked = entry.aes.is_none() || entry.crc != 0;
                if !authentic || (damage.is_none() && checked && format::checksum(&out) != entry.crc) {
                    damage = Some(message(er::CRC));
                }
                Ok(Contents { data: out, damage })
            }
        }
    }

    /// Whether the entry is stored as it is, neither packed nor encrypted.
    pub fn is_seekable(&self, index: i64, flags: i64) -> Result<bool, i64> {
        let entry = self.entry(index, flags)?;
        Ok(entry.method == STORE && entry.flags & ENCRYPTED == 0)
    }

    /// Whether it is to be written as torrentzip and is not yet.
    fn is_to_be_torrentzipped(&self) -> bool {
        self.flags & (AFL_WANT_TORRENTZIP | AFL_IS_TORRENTZIP) == AFL_WANT_TORRENTZIP
    }

    pub fn is_changed(&self) -> bool {
        self.replaces
            || self.is_to_be_torrentzipped()
            || self.comment != self.original_comment
            || self.slots.iter().any(|s| s.changed && (s.original.is_some() || !s.deleted))
    }

    /// Whether nothing is left in it.
    pub fn is_emptied(&self) -> bool {
        self.slots.iter().all(|s| s.deleted)
    }

    /// For each entry that is written, whether it is copied as the archive
    /// that was opened had it.
    pub fn copied(&self) -> Vec<bool> {
        let kept = self.slots.iter().filter(|s| !s.deleted);
        kept.map(|s| matches!(s.entry.data, Data::Archived { .. })).collect()
    }

    /// The errno of a file that was to be added and is not there.
    pub fn missing_file(&self) -> Option<i64> {
        let missing = self.slots.iter().filter(|slot| !slot.deleted).find_map(|slot| match &slot.entry.data {
            Data::File { path, restriction, .. } => restriction.read(path.as_os_str().as_bytes()).err(),
            _ => None,
        });
        missing.and_then(|error| error.raw_os_error()).map(i64::from)
    }

    /// The contents of an entry that is to be written anew.
    fn whole(&self, index: usize) -> Result<Vec<u8>, i64> {
        let contents = self.contents(index as i64, 0, None)?;
        match contents.damage {
            Some(LENGTH_DIFFERS) => Err(er::INCONS),
            Some(_) => Err(er::CRC),
            None => Ok(contents.data),
        }
    }

    /// The archive as torrentzip has it: the same bytes for the same files.
    fn write_torrentzip(&self) -> Result<Vec<u8>, i64> {
        let mut live: Vec<(Vec<u8>, usize)> = (0..self.slots.len())
            .filter(|&i| !self.slots[i].deleted)
            .map(|i| (self.slots[i].entry.name.to_ascii_lowercase(), i))
            .collect();
        live.sort();
        let mut writer = format::Writer::default();
        for (at, (name, index)) in live.iter().enumerate() {
            // A directory with something in it is not listed.
            if is_dir(name) && live.get(at + 1).is_some_and(|(next, _)| next.starts_with(name)) {
                continue;
            }
            let plain = self.whole(*index)?;
            let data = format::deflate(&plain, 9);
            let entry = &self.slots[*index].entry;
            let entry = Entry {
                comment: Vec::new(),
                method: DEFLATE,
                flags: entry.flags & UTF8 | MAXIMUM,
                time: 0xbc00,
                date: 0x2198,
                crc: format::checksum(&plain),
                size: plain.len() as u64,
                aes: None,
                made_by: 0,
                needed: 20,
                internal: 0,
                external: 0,
                extra: Vec::new(),
                ..entry.clone()
            };
            writer.add(&entry, &data);
        }
        let comment = format!("TORRENTZIPPED-{:08X}", format::checksum(writer.directory()));
        Ok(writer.finish(comment.as_bytes()))
    }

    /// The archive with the changes made.
    pub fn write(&self) -> Result<Vec<u8>, i64> {
        if self.flags & AFL_WANT_TORRENTZIP != 0 {
            return self.write_torrentzip();
        }
        let mut writer = format::Writer::default();
        for (index, slot) in self.slots.iter().enumerate() {
            if slot.deleted {
                continue;
            }
            let mut entry = slot.entry.clone();
            let as_stored = slot.encryption.is_none() && (slot.method == -1 || slot.method == i64::from(entry.method));
            if let Data::Archived { local } = entry.data
                && as_stored
            {
                let data = format::stored(&self.source, &entry, local).ok_or(format::INCONSISTENT)?;
                // Only the old cipher needs the descriptor, which says that
                // the time stands for the checksum.
                if entry.flags & ENCRYPTED == 0 || entry.aes.is_some() {
                    entry.flags &= !DESCRIPTOR;
                }
                writer.add(&entry, data);
                continue;
            }
            let plain = self.whole(index)?;
            entry.size = plain.len() as u64;
            entry.crc = format::checksum(&plain);
            entry.flags &= !(ENCRYPTED | MAXIMUM | DESCRIPTOR);
            entry.aes = None;
            let level = if slot.level == 0 { 9 } else { slot.level.min(9) };
            let mut data = plain;
            entry.method = STORE;
            if !is_dir(&entry.name) && !data.is_empty() && slot.method != i64::from(STORE) {
                let packed = format::deflate(&data, level);
                if slot.method == i64::from(DEFLATE) || packed.len() < data.len() {
                    data = packed;
                    entry.method = DEFLATE;
                    if level == 9 {
                        entry.flags |= MAXIMUM;
                    }
                }
            }
            match &slot.encryption {
                Some((EM_PKWARE, password)) => {
                    let mut header = [0; 12];
                    getrandom::fill(&mut header).map_err(|_| er::OPEN)?;
                    header[11] = (entry.crc >> 24) as u8;
                    let mut cipher = Cipher::new(password);
                    let mut out = cipher.encrypt(&header);
                    out.extend(cipher.encrypt(&data));
                    data = out;
                    entry.flags |= ENCRYPTED;
                }
                Some((method @ EM_AES_128..=EM_AES_256, password)) => {
                    let strength = (method - EM_AES_128 + 1) as u8;
                    data = aes::encrypt(strength, password, &data).ok_or(er::OPEN)?;
                    entry.aes = Some(strength);
                    entry.flags |= ENCRYPTED;
                    // A short entry's checksum would give it away.
                    if entry.size < 20 {
                        entry.crc = 0;
                    }
                }
                _ => {}
            }
            writer.add(&entry, &data);
        }
        Ok(writer.finish(&self.comment))
    }
}

/// The bytes of a file from `start`, at most `length` of them, if
/// `open_basedir` as it now is lets the file be read.
pub fn read_part(restriction: &Later, path: &PathBuf, start: u64, length: Option<u64>) -> Result<Vec<u8>, i64> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = restriction.read(path.as_os_str().as_bytes()).map_err(|_| er::OPEN)?;
    file.seek(SeekFrom::Start(start)).map_err(|_| er::OPEN)?;
    let mut data = Vec::new();
    file.take(length.unwrap_or(u64::MAX)).read_to_end(&mut data).map_err(|_| er::OPEN)?;
    Ok(data)
}

/// The data, size, time and mode of a file to be added.
pub fn file_data(restriction: Later, path: &[u8], start: i64, length: i64) -> Option<(Data, u64, i64, u32)> {
    let path = std::path::absolute(std::ffi::OsStr::from_bytes(path)).ok()?;
    let metadata = std::fs::metadata(&path).ok()?;
    let start = u64::try_from(start).unwrap_or(0);
    // Zero and below mean to the end.
    let length = u64::try_from(length).ok().filter(|&l| l > 0);
    let rest = metadata.len().saturating_sub(start);
    let size = length.map_or(rest, |l| l.min(rest));
    Some((Data::File { path, start, length, restriction }, size, metadata.mtime(), metadata.mode()))
}
