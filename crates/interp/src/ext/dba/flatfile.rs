//! The flatfile handler: records of a length line and the bytes, key then
//! value; a deleted key has its first byte zeroed.
//!
//! Ported from php-src ext/dba/dba_flatfile.c and
//! ext/dba/libflatfile/flatfile.c, by Marcus Boerger (BSD-3-Clause,
//! The PHP Group and Contributors; see THIRD_PARTY_NOTICES.md).

use super::{Store, read_line};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

pub struct Flatfile {
    file: File,
    /// Where the walk over the keys is; `None` before it and past its end.
    cursor: Option<u64>,
}

/// The longest length line PHP reads.
const LENGTH_LINE: usize = 14;

/// One length and its bytes; `None` at the end or at a broken length.
fn item(file: &mut File) -> io::Result<Option<Vec<u8>>> {
    let Some(line) = read_line(file, LENGTH_LINE)? else {
        return Ok(None);
    };
    let Ok(length) = u64::try_from(super::atoi(&line)) else {
        return Ok(None);
    };
    let mut data = Vec::new();
    file.take(length).read_to_end(&mut data)?;
    Ok(Some(data))
}

impl Flatfile {
    pub fn new(file: File) -> Flatfile {
        Flatfile { file, cursor: None }
    }

    /// Leaves the file behind the key when it is there.
    fn find(&mut self, key: &[u8]) -> io::Result<bool> {
        self.file.rewind()?;
        while let Some(found) = item(&mut self.file)? {
            if found == key {
                return Ok(true);
            }
            if item(&mut self.file)?.is_none() {
                break;
            }
        }
        Ok(false)
    }

    fn remove(&mut self, key: &[u8]) -> io::Result<bool> {
        self.file.rewind()?;
        loop {
            let Some(line) = read_line(&mut self.file, LENGTH_LINE)? else { break };
            let Ok(length) = u64::try_from(super::atoi(&line)) else { break };
            let start = self.file.stream_position()?;
            let mut found = Vec::new();
            (&mut self.file).take(length).read_to_end(&mut found)?;
            if found == key {
                self.file.seek(SeekFrom::Start(start))?;
                self.file.write_all(&[0])?;
                self.file.seek(SeekFrom::End(0))?;
                return Ok(true);
            }
            if item(&mut self.file)?.is_none() {
                break;
            }
        }
        Ok(false)
    }

    fn append(&mut self, key: &[u8], value: &[u8]) -> io::Result<()> {
        for data in [key, value] {
            writeln!(self.file, "{}", data.len())?;
            self.file.write_all(data)?;
        }
        Ok(())
    }

    /// The next key not deleted, from here.
    fn walk(&mut self, mut skip_value: bool) -> io::Result<Option<Vec<u8>>> {
        loop {
            if skip_value && item(&mut self.file)?.is_none() {
                return Ok(None);
            }
            let Some(key) = item(&mut self.file)? else {
                return Ok(None);
            };
            if key.first() != Some(&0) {
                self.cursor = Some(self.file.stream_position()?);
                return Ok(Some(key));
            }
            skip_value = true;
        }
    }
}

impl Store for Flatfile {
    fn fetch(&mut self, key: &[u8], _skip: i64) -> Option<Vec<u8>> {
        if !self.find(key).ok()? {
            return None;
        }
        item(&mut self.file).ok()?
    }

    fn update(&mut self, key: &[u8], value: &[u8], insert: bool) -> bool {
        let ready = if insert {
            matches!(self.find(key), Ok(false)) && self.file.seek(SeekFrom::End(0)).is_ok()
        } else {
            self.remove(key).is_ok()
        };
        ready && self.append(key, value).is_ok()
    }

    fn delete(&mut self, key: &[u8]) -> bool {
        matches!(self.remove(key), Ok(true))
    }

    fn first_key(&mut self) -> Option<Vec<u8>> {
        self.cursor = None;
        self.file.rewind().ok()?;
        self.walk(false).ok()?
    }

    fn next_key(&mut self) -> Option<Vec<u8>> {
        let at = self.cursor.take()?;
        self.file.seek(SeekFrom::Start(at)).ok()?;
        self.walk(true).ok()?
    }
}
