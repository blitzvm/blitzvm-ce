//! `iptcparse()` and `iptcembed()`.
//!
//! A close port of `ext/standard/iptc.c` of php-src 8.6, Copyright (c) The PHP
//! Group and Contributors, Modified BSD License (see THIRD_PARTY_NOTICES.md).
//! Author: Thies C. Arntzen.

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use std::io::Read;

pub(super) fn register(table: &mut Table) {
    table.add("iptcparse", iptcparse);
    table.add("iptcembed", iptcembed);
}

fn iptcparse(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(0);
    let byte = |at: usize| data.get(at).copied().unwrap_or(0);
    let mut at = 0;
    while at < data.len() && !(byte(at) == 0x1c && matches!(byte(at + 1), 1 | 2)) {
        at += 1;
    }
    let mut tags: Vec<(String, Array)> = Vec::new();
    while at < data.len() {
        // What does not conform ends the reading.
        if byte(at) != 0x1c || at + 5 >= data.len() {
            break;
        }
        let (dataset, record) = (byte(at + 1), byte(at + 2));
        at += 3;
        let length = if byte(at) & 0x80 != 0 {
            if at + 6 >= data.len() {
                break;
            }
            at += 6;
            (at - 4..at).fold(0usize, |sum, i| sum << 8 | usize::from(byte(i)))
        } else {
            at += 2;
            usize::from(byte(at - 2)) << 8 | usize::from(byte(at - 1))
        };
        let Some(value) = data.get(at..at.saturating_add(length)) else {
            break;
        };
        let key = format!("{dataset}#{record:03}");
        let found = tags.iter().position(|(name, _)| *name == key).unwrap_or_else(|| {
            tags.push((key, Array::new()));
            tags.len() - 1
        });
        let list = &mut tags[found].1;
        list.push(Value::str(value));
        at += length;
    }
    if tags.is_empty() {
        return Ok(Value::Bool(false));
    }
    let mut out = Array::new();
    for (key, list) in tags {
        out.set(Key::from_bytes(key.as_bytes()), Value::array(list));
    }
    Ok(Value::array(out))
}

const APP0: u8 = 0xe0;
const APP1: u8 = 0xe1;
const APP13: u8 = 0xed;
const EOI: u8 = 0xd9;
const SOS: u8 = 0xda;

/// The JPEG file being read, and the copy of it being written.
struct Copier<'a> {
    from: std::slice::Iter<'a, u8>,
    to: Vec<u8>,
}

impl Copier<'_> {
    /// Takes the next byte over.
    fn copy(&mut self) -> Option<u8> {
        let byte = *self.from.next()?;
        self.to.push(byte);
        Some(byte)
    }

    fn rest(&mut self) {
        while self.copy().is_some() {}
    }

    /// Goes over a segment with a length, copying it if `keep`.
    fn segment(&mut self, keep: bool) {
        let next = |this: &mut Self| if keep { this.copy() } else { this.from.next().copied() };
        let (Some(high), Some(low)) = (next(self), next(self)) else {
            return;
        };
        for _ in 2..(usize::from(high) << 8 | usize::from(low)) {
            if next(self).is_none() {
                return;
            }
        }
    }

    /// The next marker, all but its own byte already copied.
    fn marker(&mut self) -> u8 {
        loop {
            match self.copy() {
                None => return EOI,
                Some(0xff) => break,
                Some(_) => {}
            }
        }
        loop {
            match self.from.next() {
                None => return EOI,
                Some(0xff) => self.to.push(0xff),
                Some(&marker) => return marker,
            }
        }
    }
}

/// `jpeg` with `iptc` as its APP13 segment.
fn embed(jpeg: &[u8], iptc: &[u8]) -> Option<Vec<u8>> {
    let mut copier = Copier { from: jpeg.iter(), to: Vec::new() };
    if copier.copy()? != 0xff || copier.copy()? != 0xd8 {
        return None;
    }
    let mut written = false;
    loop {
        let marker = copier.marker();
        if marker == EOI {
            break;
        }
        if marker != APP13 {
            copier.to.push(marker);
        }
        match marker {
            APP13 => {
                // The old one goes, with the 0xFF of the marker after it.
                copier.segment(false);
                copier.from.next();
                copier.rest();
                break;
            }
            APP0 | APP1 => {
                if written {
                    continue;
                }
                written = true;
                copier.segment(true);
                let mut data = iptc.to_vec();
                if data.len() % 2 == 1 {
                    data.push(0);
                }
                copier.to.extend_from_slice(&[0xff, APP13]);
                copier.to.extend_from_slice(&((data.len() + 28) as u16).to_be_bytes());
                copier.to.extend_from_slice(b"Photoshop 3.0\x008BIM\x04\x04\0\0\0\0");
                copier.to.extend_from_slice(&(data.len() as u16).to_be_bytes());
                copier.to.extend_from_slice(&data);
            }
            SOS => {
                copier.rest();
                break;
            }
            _ => copier.segment(true),
        }
    }
    Some(copier.to)
}

fn iptcembed(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (iptc, path, spool) = (args.str(0), args.str(1), args.int_or(2, 0));
    if path.contains(&0) {
        return Err(interp.value_error("iptcembed(): Argument #2 ($filename) must not contain any null bytes"));
    }
    // A plain file, not anything a stream wrapper names.
    let Some(full) = basedir::checked(interp, "iptcembed", &path)? else {
        return Ok(Value::Bool(false));
    };
    let mut jpeg = Vec::new();
    let opened = basedir::open(interp, &full, std::fs::OpenOptions::new().read(true), false);
    if opened.and_then(|mut file| file.read_to_end(&mut jpeg)).is_err() {
        interp.warning(format!("iptcembed(): Unable to open {}", String::from_utf8_lossy(&path)))?;
        return Ok(Value::Bool(false));
    }
    let Some(out) = embed(&jpeg, &iptc) else {
        return Ok(Value::Bool(false));
    };
    if spool > 0 {
        // `PUTC` writes one byte at a time, so an output handler with a small
        // chunk size runs while the file is still being sent.
        for byte in out.chunks(1) {
            interp.echo(byte)?;
        }
    }
    Ok(if spool < 2 { Value::str(out) } else { Value::Bool(true) })
}
