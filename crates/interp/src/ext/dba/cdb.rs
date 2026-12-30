//! The cdb and cdb_make handlers: constant databases, read or written once.
//! 256 table pointers of 8 bytes, the records, then the hash tables.
//!
//! Ported from php-src ext/dba/dba_cdb.c and ext/dba/libcdb, by
//! Marcus Boerger after D. J. Bernstein's cdb-0.75 (public domain) (BSD-3-Clause,
//! The PHP Group and Contributors; see THIRD_PARTY_NOTICES.md).

use super::Store;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

/// The table pointers at the start of the file.
const HEADER: u32 = 2048;

fn number(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn hash(key: &[u8]) -> u32 {
    key.iter().fold(5381u32, |h, &b| h.wrapping_add(h << 5) ^ u32::from(b))
}

/// Two numbers at a position.
fn pair(file: &mut File, at: u32) -> io::Result<(u32, u32)> {
    let mut bytes = [0; 8];
    file.seek(SeekFrom::Start(at.into()))?;
    file.read_exact(&mut bytes)?;
    Ok((number(&bytes), number(&bytes[4..])))
}

/// Exactly `length` bytes from here, or `None`; a damaged length takes no
/// more memory than the file has.
fn bytes(file: &mut File, length: u32) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    file.take(length.into()).read_to_end(&mut data).ok()?;
    (data.len() as u64 == u64::from(length)).then_some(data)
}

pub struct Reader {
    file: File,
    /// Where the records end, and where the walk over the keys goes on.
    end: u32,
    next: u32,
}

impl Reader {
    pub fn new(file: File) -> Reader {
        Reader { file, end: 0, next: 0 }
    }

    /// The position and length of the value of the key, after `skip` others.
    fn find(&mut self, key: &[u8], mut skip: i64) -> io::Result<Option<(u32, u32)>> {
        let wanted = hash(key);
        let (table, slots) = pair(&mut self.file, (wanted << 3) & 2047)?;
        if slots == 0 {
            return Ok(None);
        }
        let mut slot = table.wrapping_add(((wanted >> 8) % slots) << 3);
        for _ in 0..slots {
            let (hashed, record) = pair(&mut self.file, slot)?;
            if record == 0 {
                break;
            }
            slot = slot.wrapping_add(8);
            if slot == table.wrapping_add(slots << 3) {
                slot = table;
            }
            if hashed != wanted {
                continue;
            }
            let (key_length, value_length) = pair(&mut self.file, record)?;
            if key_length as usize == key.len() && bytes(&mut self.file, key_length).as_deref() == Some(key) {
                if skip == 0 {
                    return Ok(Some((record.wrapping_add(8).wrapping_add(key_length), value_length)));
                }
                skip -= 1;
            }
        }
        Ok(None)
    }

    /// The key of the record at `at`, and the walk past it.
    fn key_at(&mut self, at: u32) -> Option<Vec<u8>> {
        if at >= self.end {
            return None;
        }
        let (key_length, value_length) = pair(&mut self.file, at).ok()?;
        self.next = at.wrapping_add(8).wrapping_add(key_length).wrapping_add(value_length);
        bytes(&mut self.file, key_length)
    }
}

impl Store for Reader {
    fn fetch(&mut self, key: &[u8], skip: i64) -> Option<Vec<u8>> {
        let (at, length) = self.find(key, skip).ok()??;
        self.file.seek(SeekFrom::Start(at.into())).ok()?;
        bytes(&mut self.file, length)
    }

    fn update(&mut self, _key: &[u8], _value: &[u8], _insert: bool) -> bool {
        false
    }

    fn exists(&mut self, key: &[u8]) -> bool {
        matches!(self.find(key, 0), Ok(Some(_)))
    }

    fn delete(&mut self, _key: &[u8]) -> bool {
        false
    }

    fn first_key(&mut self) -> Option<Vec<u8>> {
        // The first table starts where the records end.
        self.end = pair(&mut self.file, 0).ok()?.0;
        if HEADER >= self.end {
            return None;
        }
        self.key_at(HEADER)
    }

    fn next_key(&mut self) -> Option<Vec<u8>> {
        self.key_at(self.next)
    }
}

/// A database being written: records as they are added, the tables when it
/// is closed.
pub struct Maker {
    file: File,
    /// Where the next record goes.
    position: u32,
    /// The hash and position of each record.
    records: Vec<(u32, u32)>,
}

impl Maker {
    pub fn new(mut file: File) -> Maker {
        // A failure shows with the first record.
        let _ = file.seek(SeekFrom::Start(HEADER.into()));
        Maker { file, position: HEADER, records: Vec::new() }
    }

    fn add(&mut self, key: &[u8], value: &[u8]) -> Option<()> {
        let (key_length, value_length) = (u32::try_from(key.len()).ok()?, u32::try_from(value.len()).ok()?);
        let next = self.position.checked_add(8)?.checked_add(key_length)?.checked_add(value_length)?;
        for part in [&key_length.to_le_bytes(), &value_length.to_le_bytes(), key, value] {
            self.file.write_all(part).ok()?;
        }
        self.records.push((hash(key), self.position));
        self.position = next;
        Some(())
    }

    fn finish(&mut self) -> io::Result<()> {
        let mut tables: [Vec<(u32, u32)>; 256] = std::array::from_fn(|_| Vec::new());
        for &(hashed, record) in &self.records {
            tables[(hashed & 255) as usize].push((hashed, record));
        }
        let mut header = Vec::with_capacity(HEADER as usize);
        let mut position = self.position;
        for table in &tables {
            let slots = table.len() * 2;
            header.extend_from_slice(&position.to_le_bytes());
            header.extend_from_slice(&(slots as u32).to_le_bytes());
            let mut filled = vec![(0u32, 0u32); slots];
            for &(hashed, record) in table.iter() {
                let mut at = (hashed >> 8) as usize % slots;
                while filled[at].1 != 0 {
                    at = (at + 1) % slots;
                }
                filled[at] = (hashed, record);
            }
            for (hashed, record) in filled {
                self.file.write_all(&hashed.to_le_bytes())?;
                self.file.write_all(&record.to_le_bytes())?;
                position = position.wrapping_add(8);
            }
        }
        self.file.rewind()?;
        self.file.write_all(&header)
    }
}

impl Drop for Maker {
    fn drop(&mut self) {
        // Nobody is left to tell of a failure.
        let _ = self.finish();
    }
}

impl Store for Maker {
    fn fetch(&mut self, _key: &[u8], _skip: i64) -> Option<Vec<u8>> {
        None
    }

    /// cdb_make cannot replace.
    fn update(&mut self, key: &[u8], value: &[u8], insert: bool) -> bool {
        insert && self.add(key, value).is_some()
    }

    fn delete(&mut self, _key: &[u8]) -> bool {
        false
    }

    fn first_key(&mut self) -> Option<Vec<u8>> {
        None
    }

    fn next_key(&mut self) -> Option<Vec<u8>> {
        None
    }
}
