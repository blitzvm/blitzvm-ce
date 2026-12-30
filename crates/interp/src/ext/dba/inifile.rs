//! The inifile handler: `name=value` lines under `[group]` lines, with the
//! key written `[group]name`.
//!
//! Ported from php-src ext/dba/dba_inifile.c and
//! ext/dba/libinifile/inifile.c, by Marcus Boerger (BSD-3-Clause,
//! The PHP Group and Contributors; see THIRD_PARTY_NOTICES.md).

use super::{Store, read_line};
use std::fs::File;
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};

/// What has been read last: the group goes on from one line to the next.
#[derive(Default)]
struct Line {
    group: Option<Vec<u8>>,
    name: Option<Vec<u8>>,
    value: Option<Vec<u8>>,
}

pub struct Inifile {
    file: File,
    /// The entry the walk over the keys is at, and where it goes on.
    current: (Line, u64),
    /// The entry fetched last, and where the search for another one goes on.
    fetched: (Line, u64),
}

struct Name<'a> {
    group: &'a [u8],
    name: &'a [u8],
}

/// How a line's key stands to the one looked for.
#[derive(PartialEq)]
enum Match {
    Equal,
    SameGroup,
    Different,
}

/// PHP's strings here are C strings.
fn c_string(text: &[u8]) -> &[u8] {
    text.split(|&b| b == 0).next().unwrap_or_default()
}

fn split(key: &[u8]) -> Name<'_> {
    let key = c_string(key);
    let close = key.iter().position(|&b| b == b']').filter(|_| key.first() == Some(&b'['));
    match close {
        Some(at) => Name { group: &key[1..at], name: &key[at + 1..] },
        None => Name { group: b"", name: key },
    }
}

fn trim(mut text: &[u8]) -> Vec<u8> {
    const BLANK: &[u8] = b" \t\r\n";
    while let [first, rest @ ..] = text && BLANK.contains(first) {
        text = rest;
    }
    while let [rest @ .., last] = text && BLANK.contains(last) {
        text = rest;
    }
    text.to_vec()
}

fn compare(line: &Line, key: &Name) -> Match {
    let group = line.group.as_deref().unwrap_or_default();
    let name = line.name.as_deref().unwrap_or_default();
    if !group.eq_ignore_ascii_case(key.group) {
        Match::Different
    } else if !name.eq_ignore_ascii_case(key.name) {
        Match::SameGroup
    } else {
        Match::Equal
    }
}

/// The next group line or entry; at the end `line` is emptied.
fn next_entry(file: &mut (impl Read + Seek), line: &mut Line) -> bool {
    line.value = None;
    while let Ok(Some(text)) = read_line(file, usize::MAX) {
        let text = c_string(&text);
        if text.first() == Some(&b'[') {
            if let Some(close) = text.iter().position(|&b| b == b']') {
                *line = Line { group: Some(trim(&text[1..close])), name: Some(Vec::new()), value: None };
                return true;
            }
        } else if let Some(equals) = text.iter().position(|&b| b == b'=') {
            // A line without "=" is a comment.
            line.group.get_or_insert_default();
            line.name = Some(trim(&text[..equals]));
            line.value = Some(trim(&text[equals + 1..]));
            return true;
        }
    }
    *line = Line::default();
    false
}

impl Inifile {
    pub fn new(file: File) -> Inifile {
        Inifile { file, current: Default::default(), fetched: Default::default() }
    }

    fn position(&mut self) -> u64 {
        self.file.stream_position().unwrap_or(0)
    }

    fn seek(&mut self, to: u64) {
        let _ = self.file.seek(SeekFrom::Start(to));
    }

    /// The bytes from `start` to `end`, or to the end of the file.
    fn copy(&mut self, start: u64, end: Option<u64>) -> io::Result<Vec<u8>> {
        self.file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        let length = end.map_or(u64::MAX, |end| end.saturating_sub(start));
        (&mut self.file).take(length).read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn walk(&mut self) -> Option<Vec<u8>> {
        self.seek(self.current.1);
        let group = self.current.0.group.clone().unwrap_or_default();
        let mut line = Line { group: Some(group), ..Line::default() };
        next_entry(&mut self.file, &mut line);
        let position = self.position();
        self.current = (line, position);
        let line = &self.current.0;
        match (line.group.as_deref(), line.name.as_deref()) {
            (Some(group), name) if !group.is_empty() => Some([b"[", group, b"]", name.unwrap_or_default()].concat()),
            (_, name) => name.map(<[u8]>::to_vec),
        }
    }

    /// Where the group starts, and where what follows it does.
    fn group_bounds(&mut self, key: &Name) -> (u64, u64) {
        self.seek(0);
        self.current = Default::default();
        self.fetched = Default::default();
        let mut start = 0;
        if !key.group.is_empty() {
            let mut line = Line::default();
            let mut found = false;
            while next_entry(&mut self.file, &mut line) {
                if compare(&line, key) != Match::Different {
                    found = true;
                    break;
                }
                start = self.position();
            }
            if !found {
                start = self.position();
            }
        }
        let mut next = self.position();
        let mut line = Line { group: Some(key.group.to_vec()), ..Line::default() };
        while next_entry(&mut self.file, &mut line) {
            if compare(&line, key) == Match::Different {
                break;
            }
            next = self.position();
        }
        (start, next)
    }

    /// Writes the entries of a group back, but for those of the key.
    fn filter(&mut self, group: Vec<u8>, key: &Name, found: &mut bool) -> io::Result<()> {
        let mut from = Cursor::new(group);
        self.file.seek(SeekFrom::End(0))?;
        let (mut start, mut next) = (0, 0);
        let mut line = Line::default();
        while next_entry(&mut from, &mut line) {
            match compare(&line, key) {
                Match::Equal => {
                    *found = true;
                    if start != next {
                        self.file.write_all(&from.get_ref()[start..next])?;
                    }
                    start = from.position() as usize;
                    next = start;
                }
                Match::SameGroup => next = from.position() as usize,
                Match::Different => {}
            }
        }
        if start != next {
            self.file.write_all(&from.get_ref()[start..next])?;
        }
        Ok(())
    }

    /// Deletes, replaces or appends; a key without a name stands for its
    /// group. `Ok(true)` when an entry of the key was taken out.
    fn change(&mut self, key: &Name, value: Option<&[u8]>, append: bool) -> io::Result<bool> {
        let (start, next) = self.group_bounds(key);
        let group = match append {
            true => Vec::new(),
            false => self.copy(start, Some(next))?,
        };
        let rest = self.copy(next, None)?;
        let named = !key.name.is_empty();
        if value.is_none() || named {
            let length = if append { next } else { start };
            self.file.set_len(length)?;
            self.file.seek(SeekFrom::Start(length))?;
        }
        let mut found = false;
        if named {
            if !group.is_empty() {
                self.filter(group, key, &mut found)?;
            }
            if let Some(value) = value {
                if start == next && !key.group.is_empty() {
                    self.file.write_all(&[b"[", key.group, b"]\n"].concat())?;
                }
                self.file.write_all(&[key.name, b"=", c_string(value), b"\n"].concat())?;
            }
        }
        if !rest.is_empty() {
            self.file.seek(SeekFrom::End(0))?;
            self.file.write_all(&rest)?;
        }
        self.file.rewind()?;
        Ok(found)
    }
}

impl Store for Inifile {
    fn fetch(&mut self, key: &[u8], mut skip: i64) -> Option<Vec<u8>> {
        let key = split(key);
        let mut line = Line::default();
        let (last, after) = &self.fetched;
        if skip == -1 && last.group.is_some() && last.name.is_some() && compare(last, &key) == Match::Equal {
            line.group = last.group.clone();
            let after = *after;
            self.seek(after);
        } else {
            self.seek(0);
            self.fetched = Default::default();
        }
        skip = skip.max(0);
        let mut in_group = false;
        while next_entry(&mut self.file, &mut line) {
            match compare(&line, &key) {
                Match::Equal if skip == 0 => {
                    let value = line.value.clone().unwrap_or_default();
                    let position = self.position();
                    self.fetched = (line, position);
                    return Some(value);
                }
                Match::Equal => skip -= 1,
                Match::SameGroup => in_group = true,
                // Past the group the key cannot be found any more.
                Match::Different if in_group => break,
                Match::Different => {}
            }
        }
        self.fetched.1 = self.position();
        None
    }

    fn update(&mut self, key: &[u8], value: &[u8], insert: bool) -> bool {
        // PHP succeeds whatever becomes of the writing.
        let _ = self.change(&split(key), Some(value), insert);
        true
    }

    fn delete(&mut self, key: &[u8]) -> bool {
        matches!(self.change(&split(key), None, false), Ok(true))
    }

    fn first_key(&mut self) -> Option<Vec<u8>> {
        self.current = Default::default();
        self.walk()
    }

    fn next_key(&mut self) -> Option<Vec<u8>> {
        if self.current.0.group.is_none() && self.current.0.name.is_none() {
            return None;
        }
        self.walk()
    }
}
