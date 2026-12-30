// From libmagic's softmagic.c:
//
// Copyright (c) Ian F. Darwin 1986-1995.
// Software written by Ian F. Darwin and others;
// maintained 1995-present by Christos Zoulas and others.
//
// Redistribution and use in source and binary forms, with or without
// modification, are permitted provided that the following conditions
// are met:
// 1. Redistributions of source code must retain the above copyright
//    notice immediately at the beginning of the file, without modification,
//    this list of conditions, and the following disclaimer.
// 2. Redistributions in binary form must reproduce the above copyright
//    notice, this list of conditions and the following disclaimer in the
//    documentation and/or other materials provided with the distribution.
//
// THIS SOFTWARE IS PROVIDED BY THE AUTHOR AND CONTRIBUTORS ``AS IS'' AND
// ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
// IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE
// ARE DISCLAIMED. IN NO EVENT SHALL THE AUTHOR OR CONTRIBUTORS BE LIABLE FOR
// ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
// DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS
// OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION)
// HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT
// LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY
// OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF
// SUCH DAMAGE.

//! Trying the rules of a database on contents.
//!
//! Ported from libmagic's `softmagic.c` (BSD-2-Clause, Copyright (c) Ian F.
//! Darwin 1986-1995, maintained by Christos Zoulas and others; see
//! THIRD_PARTY_NOTICES.md).

use super::parse::*;
use super::print;

pub const MIME_TYPE: i64 = 16;
pub const CONTINUE: i64 = 32;
pub const APPLE: i64 = 2048;
pub const MIME_ENCODING: i64 = 1024;
pub const EXTENSIONS: i64 = 1 << 24;
/// The flags that ask for something other than descriptions.
const NO_DESCRIPTION: i64 = MIME_TYPE | MIME_ENCODING | APPLE | EXTENSIONS;

const INDIRECT_LIMIT: u32 = 50;
const NAME_LIMIT: u32 = 150;
const REGEX_LIMIT: usize = 8192;
/// The longest piece of an answer, and the longest answer (`file_vprintf`).
const PIECE_LIMIT: usize = 1024;
const OUTPUT_LIMIT: usize = 1024 * 1024;

/// Why contents cannot be identified.
pub type Failure = String;

/// The value a rule reads, and where a search looks.
struct Read {
    number: u64,
    float: f64,
    bytes: [u8; MAX_STRING],
    /// The part searched, and the position it has in the contents.
    search: (usize, usize),
    position: usize,
    match_length: usize,
}

impl Read {
    fn string(&self) -> &[u8] {
        self.bytes.split(|&b| b == 0).next().unwrap_or_default()
    }
}

pub struct Matcher<'d> {
    database: &'d Database,
    flags: i64,
    pub out: Vec<u8>,
    printed: bool,
    need_space: bool,
    first: bool,
    indirections: u32,
    names: u32,
    /// Whether text is being looked at.
    text: bool,
    binary_tests: bool,
    read: Read,
}

/// What one entry leads to: the next is tried, or this is the answer.
enum Flow {
    Next,
    Done(bool),
}

impl<'d> Matcher<'d> {
    pub fn new(database: &'d Database, flags: i64) -> Self {
        let read = Read {
            number: 0,
            float: 0.0,
            bytes: [0; MAX_STRING],
            search: (0, 0),
            position: 0,
            match_length: 0,
        };
        Matcher {
            database,
            flags,
            out: Vec::new(),
            printed: false,
            need_space: false,
            first: true,
            indirections: 0,
            names: 0,
            text: false,
            binary_tests: true,
            read,
        }
    }

    /// `file_softmagic`: whether something was said about `data`.
    pub fn run(&mut self, data: &[u8], binary_tests: bool, text: bool) -> Result<bool, Failure> {
        (self.printed, self.need_space, self.first) = (false, false, true);
        (self.binary_tests, self.text) = (binary_tests, text);
        self.all(data)
    }

    fn all(&mut self, data: &[u8]) -> Result<bool, Failure> {
        let database = self.database;
        let (mut answer, mut found) = (false, false);
        for entry in &database.entries {
            let rule = &entry.rules[0];
            // Some strings are only for text, or only for what is not.
            let tests = rule.flags & (TEXT_TEST | BINARY_TEST);
            let other = if self.text { BINARY_TEST } else { TEXT_TEST };
            if (rule.kind.kind.is_string() && tests == other) || entry.binary != self.binary_tests {
                continue;
            }
            if let Flow::Done(result) = self.entry(entry, data, 0, false, &mut answer, &mut found)? {
                return Ok(result);
            }
        }
        Ok(answer)
    }

    /// Adds to the answer, which may not grow without end.
    fn write(&mut self, piece: &[u8]) -> Result<(), Failure> {
        if self.out.len() + piece.len() > OUTPUT_LIMIT {
            return Err(overflow(piece.len(), self.out.len()));
        }
        self.out.extend_from_slice(piece);
        Ok(())
    }

    fn separator(&mut self) {
        if !self.first {
            self.out.extend_from_slice(b"\n- ");
        }
    }

    /// The type, extensions or codes a matching rule gives, when they are what
    /// is asked for (`handle_annotation`).
    fn annotate(&mut self, rule: &Rule) -> bool {
        let value = if self.flags & APPLE != 0 && !rule.apple.is_empty() {
            &rule.apple[..rule.apple.len().min(8)]
        } else if self.flags & EXTENSIONS != 0 && !rule.extensions.is_empty() {
            &rule.extensions
        } else if self.flags & MIME_TYPE != 0 && !rule.mime.is_empty() {
            &rule.mime
        } else {
            return false;
        };
        if self.first || self.flags & CONTINUE != 0 {
            self.separator();
            self.out.extend_from_slice(&print::expand(value.as_bytes()));
        }
        (self.printed, self.need_space, self.first) = (true, true, false);
        true
    }

    /// Where a rule looks, counted from the start of what an entry is tried
    /// on; `None` when that is outside.
    fn start(&self, rule: &Rule, length: usize, level: usize, end: &mut i64) -> Option<i64> {
        if rule.from_end {
            // With `&` it is a step back, not a place counted from the end.
            if level > 0 && (rule.relative || rule.indirect_relative) {
                return Some(-rule.offset);
            }
            *end = length as i64 - rule.offset;
            return (*end >= 0).then_some(*end);
        }
        if level == 0 {
            *end = 0;
            return Some(rule.offset);
        }
        Some(*end + rule.offset)
    }

    /// One entry and its continuations (the body of `match`).
    fn entry(
        &mut self,
        entry: &'d Entry,
        data: &[u8],
        base: usize,
        flip: bool,
        answer: &mut bool,
        found: &mut bool,
    ) -> Result<Flow, Failure> {
        let print = self.flags & NO_DESCRIPTION == 0;
        let top = &entry.rules[0];
        let mut end = 0;
        let Some(mut offset) = self.start(top, data.len(), 0, &mut end) else {
            return Ok(Flow::Next);
        };
        if !self.get(top, data, base, &mut offset, &[], flip, answer, found)? {
            if top.relation != b'!' {
                return Ok(Flow::Next);
            }
        } else {
            if top.kind.kind == Kind::Indirect {
                (*found, *answer) = (true, true);
            }
            if !self.check(top, data) {
                return Ok(Flow::Next);
            }
        }
        if self.annotate(top) {
            (*found, *answer) = (true, true);
            return Ok(Flow::Done(true));
        }
        if !top.description.is_empty() {
            *found = true;
            if print {
                (*answer, self.need_space, self.printed) = (true, true, true);
                self.separator();
                self.describe(top, data)?;
            }
        }
        // Where the rule at each level above ended, and whether one at a level
        // has matched.
        let mut ends: Vec<i64> = Vec::new();
        let mut matched = vec![false];
        match self.after(top, data, base, offset) {
            Some(after) => ends.push(after),
            None => return Ok(Flow::Next),
        }
        matched.push(false);
        for rule in &entry.rules[1..] {
            let level = rule.level as usize;
            if level > ends.len() {
                continue;
            }
            ends.truncate(level);
            matched.truncate(level + 1);
            let Some(mut offset) = self.start(rule, data.len(), level, &mut end) else {
                continue;
            };
            if rule.relative {
                offset += ends.last().copied().unwrap_or(0);
            }
            let got = self.get(rule, data, base, &mut offset, &ends, flip, answer, found)?;
            if !got && rule.relation != b'!' {
                continue;
            }
            if got {
                if rule.kind.kind == Kind::Indirect {
                    (*found, *answer) = (true, true);
                }
                if !self.check(rule, data) {
                    continue;
                }
            }
            if rule.kind.kind == Kind::Clear {
                matched[level] = false;
            } else if matched[level] {
                if rule.kind.kind == Kind::Default {
                    continue;
                }
            } else {
                matched[level] = true;
            }
            if self.annotate(rule) {
                (*found, *answer) = (true, true);
                return Ok(Flow::Done(true));
            }
            if !rule.description.is_empty() {
                *found = true;
                if print {
                    *answer = true;
                    if !self.printed {
                        self.printed = true;
                        self.separator();
                    }
                    if self.need_space && !rule.no_space {
                        self.out.push(b' ');
                    }
                    self.describe(rule, data)?;
                    self.need_space = true;
                }
            }
            if let Some(after) = self.after(rule, data, base, offset) {
                ends.push(after);
                matched.push(false);
            }
        }
        if self.printed {
            self.first = false;
        }
        if *found {
            if self.flags & CONTINUE == 0 {
                return Ok(Flow::Done(*answer));
            }
            (self.printed, self.first) = (false, false);
        }
        Ok(Flow::Next)
    }

    /// Where the continuations of a matched rule count from (`moffset`).
    fn after(&mut self, rule: &Rule, data: &[u8], base: usize, offset: i64) -> Option<i64> {
        let size = match rule.kind.kind {
            Kind::String | Kind::PString | Kind::BeString16 | Kind::LeString16 | Kind::Octal => {
                if matches!(rule.relation, b'=' | b'!') {
                    self.value_length(rule) as i64
                } else {
                    let mut length = self.read.string().len();
                    if rule.text.is_empty() {
                        length = self.read.string().iter().take_while(|&&b| !matches!(b, b'\r' | b'\n')).count();
                    }
                    let prefix = if rule.kind.kind == Kind::PString { rule.length_size } else { 0 };
                    (length + prefix) as i64
                }
            }
            Kind::Regex | Kind::Search => {
                let length = match () {
                    _ if rule.flags & OFFSET_START != 0 => 0,
                    _ if rule.kind.kind == Kind::Regex => self.read.match_length,
                    _ => rule.text.len(),
                };
                let after = self.read.position as i64 + length as i64 - base as i64;
                return (after >= 0 && after as usize <= data.len()).then_some(after);
            }
            Kind::Default | Kind::Clear | Kind::Indirect | Kind::Offset | Kind::Use => 0,
            Kind::Name => return Some(0),
            Kind::Der => return None,
            _ => i64::from(rule.kind.size),
        };
        let after = offset + size;
        (after >= 0 && after as usize <= data.len()).then_some(after)
    }

    fn value_length(&self, rule: &Rule) -> usize {
        rule.text.len() + if rule.kind.kind == Kind::PString { rule.length_size } else { 0 }
    }

    /// Copies what is at `at`, padded with zeros.
    fn copy(&mut self, rule: &Rule, data: &[u8], at: usize, direct: bool) {
        // What a rule of type `offset` reads is where it looks.
        if rule.kind.kind == Kind::Offset {
            self.read.position = at;
        }
        match rule.kind.kind {
            Kind::Search | Kind::Der if direct => {
                let at = at.min(data.len());
                (self.read.search, self.read.position) = ((at, data.len()), at);
                return;
            }
            Kind::Regex if direct => {
                self.copy_lines(rule, data, at);
                return;
            }
            Kind::BeString16 | Kind::LeString16 if direct => {
                self.read.bytes = [0; MAX_STRING];
                let skip = usize::from(rule.kind.kind == Kind::BeString16);
                let wide = data.get(at + skip..).unwrap_or_default().iter().step_by(2);
                for (to, &from) in self.read.bytes[..MAX_STRING - 1].iter_mut().zip(wide) {
                    *to = from;
                }
                return;
            }
            _ => {}
        }
        let mut size = MAX_STRING;
        let limit = rule.range as usize;
        if direct && matches!(rule.kind.kind, Kind::String | Kind::PString) && limit != 0 && limit < MAX_STRING {
            size = limit;
        }
        self.read.bytes = [0; MAX_STRING];
        let from = data.get(at..).unwrap_or_default();
        let size = size.min(from.len());
        self.read.bytes[..size].copy_from_slice(&from[..size]);
    }

    /// The lines a regular expression is tried on.
    fn copy_lines(&mut self, rule: &Rule, data: &[u8], at: usize) {
        self.read.match_length = 0;
        if at > data.len() {
            self.read.search = (0, 0);
            return;
        }
        let lines = if rule.length_size == 4 { rule.range as usize } else { 0 };
        let mut length = if lines > 0 { lines * 80 } else { rule.range as usize };
        if length == 0 {
            length = data.len() - at;
        }
        let end = at + length.min(data.len() - at).min(REGEX_LIMIT);
        let mut last = end;
        if lines > 0 {
            let breaks = data[at..end].iter().enumerate().filter(|&(_, &b)| b == b'\n');
            if let Some((index, _)) = breaks.into_iter().nth(lines - 1) {
                last = at + index + 1;
            }
        }
        (self.read.search, self.read.position) = ((at, last), at);
    }

    /// The number of `size` bytes at the start of what was read.
    fn number(&self, kind: Type) -> u64 {
        let bytes = &self.read.bytes[..usize::from(kind.size).min(8)];
        let value = assemble(bytes, kind.order);
        match kind.kind {
            Kind::Id3 => syncsafe(value),
            _ => value,
        }
    }

    /// Reads what a rule looks at; false when it is not there (`mget`).
    #[allow(clippy::too_many_arguments)]
    fn get(
        &mut self,
        rule: &'d Rule,
        data: &[u8],
        base: usize,
        offset: &mut i64,
        ends: &[i64],
        flip: bool,
        answer: &mut bool,
        found: &mut bool,
    ) -> Result<bool, Failure> {
        if self.indirections >= INDIRECT_LIMIT {
            return Err(format!("indirect count ({}) exceeded", self.indirections));
        }
        if self.names >= NAME_LIMIT {
            return Err(format!("name use count ({}) exceeded", self.names));
        }
        let Ok(at) = usize::try_from(*offset + base as i64) else {
            return Ok(false);
        };
        self.copy(rule, data, at, rule.indirect.is_none());
        if let Some(indirect) = rule.indirect {
            let Some(to) = self.follow(indirect, data, *offset, flip) else {
                return Ok(false);
            };
            *offset = to;
            if rule.indirect_relative {
                *offset += ends.last().copied().unwrap_or(0);
                if *offset == 0 {
                    return Ok(false);
                }
            }
            let Ok(at) = usize::try_from(*offset) else {
                return Ok(false);
            };
            self.copy(rule, data, at, true);
        }
        let Ok(mut at) = usize::try_from(*offset) else {
            return Ok(false);
        };
        let fits = |size: usize| at <= data.len() && size <= data.len() - at;
        match rule.kind.kind {
            Kind::Integer | Kind::Date | Kind::LocalDate | Kind::Float | Kind::Double | Kind::Guid => {
                let size = usize::from(rule.kind.size);
                if size != 8 || rule.kind.kind == Kind::Double {
                    if !fits(size) {
                        return Ok(false);
                    }
                }
            }
            Kind::String | Kind::PString | Kind::Search | Kind::Octal => {
                if !fits(self.value_length(rule)) {
                    return Ok(false);
                }
            }
            Kind::Regex => {
                if at > data.len() {
                    return Ok(false);
                }
            }
            Kind::Indirect => {
                if rule.flags & RELATIVE != 0 {
                    at += base;
                }
                return self.indirect(rule, data, at);
            }
            Kind::Use => {
                if at > data.len() {
                    return Ok(false);
                }
                return self.named(rule, data, at + base, flip, answer, found);
            }
            Kind::Name => {
                if self.flags & NO_DESCRIPTION == 0 {
                    self.out.extend_from_slice(&rule.description);
                }
                return Ok(true);
            }
            Kind::Der => return Ok(false),
            _ => {}
        }
        Ok(self.convert(rule, flip))
    }

    /// Reads the offset an indirect rule names.
    fn follow(&mut self, indirect: Indirect, data: &[u8], offset: i64, flip: bool) -> Option<i64> {
        let mut kind = indirect.kind;
        if flip {
            kind.order = if kind.order == Order::Big { Order::Little } else { Order::Big };
        }
        let value = |bytes: &[u8]| -> Option<i64> {
            if indirect.octal {
                let digits = bytes.iter().take_while(|b| matches!(b, b'0'..=b'7'));
                return Some(digits.fold(0i64, |total, &d| total.saturating_mul(8) + i64::from(d - b'0')));
            }
            let bytes = bytes.get(..usize::from(kind.size))?;
            let mut value = assemble(bytes, kind.order);
            if kind.kind == Kind::Id3 {
                value = syncsafe(value);
            }
            Some(extend(value, kind.size, !indirect.signed) as i64)
        };
        let mut number = indirect.number;
        if indirect.nested {
            let at = usize::try_from(offset + number).ok()?;
            number = value(data.get(at..)?)?;
        }
        let at = usize::try_from(offset).ok()?;
        if at + usize::from(kind.size) > data.len() {
            return None;
        }
        let read = value(&self.read.bytes)?;
        let range = i64::from(i32::MIN) + 1..i64::from(u32::MAX);
        if !range.contains(&read) || !range.contains(&number) {
            return None;
        }
        let mut result = match indirect.operator {
            Some(op) if number != 0 => match op {
                b'&' => read & number,
                b'|' => read | number,
                b'^' => read ^ number,
                b'+' => read + number,
                b'-' => read - number,
                b'*' => read.checked_mul(number)?,
                b'/' => read / number,
                _ => read % number,
            },
            _ => read,
        };
        if indirect.inverse {
            result = !result;
        }
        // It is kept in 32 bits.
        (result < i64::from(u32::MAX)).then_some(i64::from(result as u32))
    }

    /// `indirect`: the whole database is tried again from here.
    fn indirect(&mut self, rule: &Rule, data: &[u8], at: usize) -> Result<bool, Failure> {
        if at == 0 || at > data.len() {
            return Ok(false);
        }
        self.indirections += 1;
        let before = std::mem::take(&mut self.out);
        let binary = std::mem::replace(&mut self.binary_tests, true);
        let result = self.all(&data[at..]);
        self.binary_tests = binary;
        let inner = std::mem::replace(&mut self.out, before);
        let result = result?;
        if result {
            if self.flags & NO_DESCRIPTION == 0 {
                let shown = print::format(&rule.description, print::Argument::Integer(at as u64, 4, true));
                self.write(&shown)?;
            }
            self.write(&inner)?;
        }
        Ok(result)
    }

    /// `use`: the named entry is tried here.
    fn named(
        &mut self,
        rule: &Rule,
        data: &[u8],
        at: usize,
        flip: bool,
        answer: &mut bool,
        found: &mut bool,
    ) -> Result<bool, Failure> {
        let (name, flip) = match rule.text.strip_prefix(b"^") {
            Some(name) => (name, !flip),
            None => (&rule.text[..], flip),
        };
        let database = self.database;
        let Some(entry) = database.names.get(name) else {
            return Err(format!("cannot find entry `{}'", String::from_utf8_lossy(name)));
        };
        let space = self.need_space;
        if rule.no_space {
            self.need_space = false;
        }
        self.names += 1;
        let mut matched = false;
        let flow = self.entry(entry, data, at, flip, answer, &mut matched);
        self.names -= 1;
        let result = match flow? {
            Flow::Done(result) => result,
            Flow::Next => *answer,
        };
        *found |= matched;
        if !result {
            self.need_space = space;
        }
        self.read.number = u64::from(matched);
        Ok(result || *found)
    }

    /// Makes the number of what was read, with the rule's mask applied
    /// (`mconvert`).
    fn convert(&mut self, rule: &Rule, flip: bool) -> bool {
        let mut kind = rule.kind;
        if flip && kind.order != Order::Middle {
            kind.order = if kind.order == Order::Big { Order::Little } else { Order::Big };
        }
        match kind.kind {
            Kind::PString => {
                let prefix = &self.read.bytes[..rule.length_size];
                let add = |total: usize, &b: &u8| total << 8 | usize::from(b);
                let mut length = match rule.length_big {
                    true => prefix.iter().fold(0, add),
                    false => prefix.iter().rev().fold(0, add),
                };
                if rule.flags & INCLUDES_ITSELF != 0 {
                    length = length.saturating_sub(rule.length_size);
                }
                let length = length.min(MAX_STRING - rule.length_size);
                self.read.bytes.copy_within(rule.length_size..rule.length_size + length, 0);
                self.read.bytes[length..].fill(0);
            }
            Kind::String | Kind::BeString16 | Kind::LeString16 | Kind::Octal => self.read.bytes[MAX_STRING - 1] = 0,
            Kind::Float => {
                let value = f64::from(f32::from_bits(self.number(kind) as u32));
                self.read.float = self.masked_float(rule, value);
            }
            Kind::Double => {
                let value = f64::from_bits(self.number(kind));
                self.read.float = self.masked_float(rule, value);
            }
            Kind::Integer | Kind::Date | Kind::LocalDate | Kind::WindowsDate | Kind::DosDate | Kind::DosTime
            | Kind::Offset | Kind::Id3 => {
                let mut value = match kind.kind {
                    Kind::Offset => self.read.position as u64,
                    _ => self.number(kind),
                };
                value = extend(value, kind.size, rule.unsigned);
                if let Some((op, mask)) = rule.mask
                    && mask != 0
                {
                    value = match op {
                        b'&' => value & mask,
                        b'|' => value | mask,
                        b'^' => value ^ mask,
                        b'+' => value.wrapping_add(mask),
                        b'-' => value.wrapping_sub(mask),
                        b'*' => value.wrapping_mul(mask),
                        b'/' if rule.unsigned => value / mask,
                        b'/' => (value as i64).wrapping_div(mask as i64) as u64,
                        _ if rule.unsigned => value % mask,
                        _ => (value as i64).wrapping_rem(mask as i64) as u64,
                    };
                }
                if rule.inverse {
                    value = !value;
                }
                if rule.unsigned && kind.size < 8 {
                    value &= (1u64 << (8 * kind.size)) - 1;
                }
                self.read.number = extend(value, kind.size, rule.unsigned);
            }
            _ => {}
        }
        true
    }

    fn masked_float(&self, rule: &Rule, value: f64) -> f64 {
        match rule.mask {
            Some((op, mask)) if mask != 0 => match op {
                b'+' => value + mask as f64,
                b'-' => value - mask as f64,
                b'*' => value * mask as f64,
                b'/' => value / mask as f64,
                _ => value,
            },
            _ => value,
        }
    }

    /// Whether what was read is what the rule asks for (`magiccheck`).
    fn check(&mut self, rule: &Rule, data: &[u8]) -> bool {
        let (value, wanted) = match rule.kind.kind {
            Kind::Float | Kind::Double => {
                let (value, wanted) = (self.read.float, rule.float);
                return match rule.relation {
                    b'x' => true,
                    b'!' => value != wanted,
                    b'=' => value == wanted,
                    b'>' => value > wanted,
                    _ => value < wanted,
                };
            }
            Kind::Default | Kind::Clear => (0, 0),
            Kind::String | Kind::PString | Kind::Octal => {
                (compare(&rule.text, &self.read.bytes, rule.flags), 0)
            }
            Kind::BeString16 | Kind::LeString16 => (compare(&rule.text, &self.read.bytes, 0), 0),
            Kind::Search => (self.search(rule, data), 0),
            Kind::Regex => (self.regex(rule, data), 0),
            Kind::Use => return self.read.number != 0,
            Kind::Name | Kind::Indirect => return true,
            Kind::Der => return false,
            Kind::Guid => {
                let order = rule.kind.order;
                return (print::guid(&self.read.bytes, order).as_bytes() == rule.text) != (rule.relation == b'!')
                    || rule.relation == b'x';
            }
            _ => (self.read.number, rule.number),
        };
        match rule.relation {
            b'x' => true,
            b'!' => value != wanted,
            b'=' => value == wanted,
            b'>' if rule.unsigned => value > wanted,
            b'>' => (value as i64) > (wanted as i64),
            b'<' if rule.unsigned => value < wanted,
            b'<' => (value as i64) < (wanted as i64),
            b'&' => value & wanted == wanted,
            _ => value & wanted != wanted,
        }
    }

    /// Zero when the string is found within the range.
    fn search(&mut self, rule: &Rule, data: &[u8]) -> u64 {
        let (from, to) = self.read.search;
        let part = &data[from..to];
        let length = rule.text.len();
        let range = if rule.range == 0 { usize::MAX } else { rule.range as usize };
        for index in 0..range {
            if length + index > part.len() {
                break;
            }
            if compare(&rule.text, &part[index..], rule.flags) == 0 {
                self.read.position += index;
                self.read.match_length = part.len() - index;
                return 0;
            }
        }
        1
    }

    fn regex(&mut self, rule: &Rule, data: &[u8]) -> u64 {
        let (from, to) = self.read.search;
        let compiled = rule.regex.get_or_init(|| super::pattern::compile(&rule.text, rule.flags));
        let Some(found) = compiled.as_ref().and_then(|regex| regex.find(&data[from..to])) else {
            return 1;
        };
        self.read.search.0 = from + found.start();
        self.read.position = from + found.start();
        self.read.match_length = found.end() - found.start();
        0
    }

    /// Appends the rule's description, with the value read in the place of the
    /// conversion in it (`mprint`).
    fn describe(&mut self, rule: &Rule, data: &[u8]) -> Result<(), Failure> {
        use print::Argument;
        let description = print::expand(&rule.description);
        let text;
        let argument = match rule.kind.kind {
            Kind::Integer | Kind::Offset | Kind::Id3 => {
                Argument::Integer(self.read.number, rule.kind.size, rule.unsigned)
            }
            Kind::Float | Kind::Double => Argument::Float(self.read.float),
            Kind::String | Kind::PString | Kind::BeString16 | Kind::LeString16 => {
                let mut value = if matches!(rule.relation, b'=' | b'!') { &rule.text[..] } else { self.read.string() };
                value = value.split(|&b| b == 0).next().unwrap_or_default();
                if !matches!(rule.relation, b'=' | b'!') {
                    if rule.text.is_empty() {
                        value = value.split(|&b| matches!(b, b'\r' | b'\n')).next().unwrap_or_default();
                    }
                    if rule.flags & TRIM != 0 {
                        value = value.trim_ascii();
                    }
                }
                text = print::printable(value, self.flags);
                Argument::String(&text)
            }
            Kind::Search | Kind::Regex => {
                let (from, to) = self.read.search;
                let part = &data[from..to];
                let mut value = &part[..self.read.match_length.min(part.len())];
                value = value.split(|&b| b == 0).next().unwrap_or_default();
                if rule.flags & TRIM != 0 {
                    value = value.trim_ascii();
                }
                text = print::printable(value, self.flags);
                Argument::String(&text)
            }
            Kind::Date | Kind::LocalDate => {
                text = print::date(self.read.number as i64).into_bytes();
                Argument::String(&text)
            }
            Kind::WindowsDate => {
                text = crate::ext::fileinfo::cdf::date(self.read.number).unwrap_or_default().into_bytes();
                Argument::String(&text)
            }
            Kind::DosDate => {
                text = print::dos_date(self.read.number).into_bytes();
                Argument::String(&text)
            }
            Kind::DosTime => {
                text = print::dos_time(self.read.number).into_bytes();
                Argument::String(&text)
            }
            Kind::Guid => {
                text = print::guid(&self.read.bytes, rule.kind.order).into_bytes();
                Argument::String(&text)
            }
            _ => Argument::None,
        };
        let shown = match argument {
            Argument::None if matches!(rule.kind.kind, Kind::Default | Kind::Clear) => description.into_owned(),
            Argument::None => Vec::new(),
            argument => print::format(&description, argument),
        };
        if shown.len() > PIECE_LIMIT {
            return Err(overflow(shown.len(), self.out.len()));
        }
        self.write(&shown)
    }
}

fn overflow(piece: usize, length: usize) -> Failure {
    format!("Output buffer space exceeded {piece}+{length}")
}

/// The number that `bytes` make in the order given.
fn assemble(bytes: &[u8], order: Order) -> u64 {
    let add = |total: u64, &b: &u8| total << 8 | u64::from(b);
    match order {
        Order::Big => bytes.iter().fold(0, add),
        Order::Little => bytes.iter().rev().fold(0, add),
        Order::Middle => bytes.chunks(2).fold(0, |total, pair| pair.iter().rev().fold(total, add)),
    }
}

/// An ID3 length: seven bits of each of four bytes.
fn syncsafe(value: u64) -> u64 {
    (0..4).fold(0, |total, i| total | ((value >> (8 * i)) & 0x7f) << (7 * i))
}

/// Compares a rule's string with contents: zero when they agree, else the
/// difference at the first place where not (`file_strncmp`). Zeros stand for
/// what is beyond the end.
fn compare(pattern: &[u8], data: &[u8], flags: u32) -> u64 {
    let flags = flags & (COMPACT_SPACE | OPTIONAL_SPACE | IGNORE_LOWERCASE | IGNORE_UPPERCASE | FULL_WORD);
    let byte = |at: usize| data.get(at).copied().unwrap_or(0);
    let difference = |a: u8, b: u8| (i64::from(b) - i64::from(a)) as u64;
    let end = match flags & (COMPACT_SPACE | OPTIONAL_SPACE) {
        0 => pattern.len(),
        _ => data.len(),
    };
    let mut at = 0;
    let mut rest = pattern;
    while let [first, tail @ ..] = rest {
        rest = tail;
        let a = *first;
        if flags != 0 && at >= end {
            return 1;
        }
        let space = |b: u8| b.is_ascii_whitespace() || b == 11;
        let b = byte(at);
        if flags & IGNORE_LOWERCASE != 0 && a.is_ascii_lowercase() {
            if b.to_ascii_lowercase() != a {
                return difference(a, b.to_ascii_lowercase());
            }
            at += 1;
        } else if flags & IGNORE_UPPERCASE != 0 && a.is_ascii_uppercase() {
            if b.to_ascii_uppercase() != a {
                return difference(a, b.to_ascii_uppercase());
            }
            at += 1;
        } else if flags & COMPACT_SPACE != 0 && space(a) {
            if !space(b) {
                return 1;
            }
            at += 1;
            // Further spaces of the contents count for this one, unless the
            // pattern asks for them.
            if !tail.first().is_some_and(|&next| space(next)) {
                while at < end && space(byte(at)) {
                    at += 1;
                }
            }
        } else if flags & OPTIONAL_SPACE != 0 && space(a) {
            while at < end && space(byte(at)) {
                at += 1;
            }
        } else {
            if a != b {
                return difference(a, b);
            }
            at += 1;
        }
    }
    if flags & FULL_WORD != 0 && byte(at) != 0 && !byte(at).is_ascii_whitespace() {
        return 1;
    }
    0
}
