// From libmagic's apprentice.c:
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

//! Reading a magic database in its source form (`magic(5)`): the rules, their
//! strength and order, and what is wrong with a line.
//!
//! Ported from libmagic's `apprentice.c` (BSD-2-Clause, Copyright (c) Ian F.
//! Darwin 1986-1995, maintained by Christos Zoulas and others; see
//! THIRD_PARTY_NOTICES.md).

use std::cell::OnceCell;
use std::collections::HashMap;

/// The longest string a rule can ask for.
pub const MAX_STRING: usize = 128;
const MAX_DESCRIPTION: usize = 64;
/// The range of a search that names none.
const DEFAULT_RANGE: u32 = 100;

/// Flags of the string types.
pub const COMPACT_SPACE: u32 = 1;
pub const OPTIONAL_SPACE: u32 = 2;
pub const IGNORE_LOWERCASE: u32 = 4;
pub const IGNORE_UPPERCASE: u32 = 8;
pub const OFFSET_START: u32 = 16;
pub const TEXT_TEST: u32 = 32;
pub const BINARY_TEST: u32 = 64;
pub const TRIM: u32 = 128;
pub const FULL_WORD: u32 = 256;
pub const INCLUDES_ITSELF: u32 = 512;
/// `indirect/r`.
pub const RELATIVE: u32 = 1024;

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Integer,
    Date,
    LocalDate,
    WindowsDate,
    DosDate,
    DosTime,
    Float,
    Double,
    Id3,
    Offset,
    String,
    PString,
    BeString16,
    LeString16,
    Search,
    Regex,
    Octal,
    Guid,
    Default,
    Clear,
    Name,
    Use,
    Indirect,
    Der,
}

impl Kind {
    pub fn is_string(self) -> bool {
        use Kind::*;
        matches!(self, String | PString | BeString16 | LeString16 | Search | Regex | Indirect | Name | Use | Octal)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Order {
    Little,
    Big,
    Middle,
}

/// The type of a value: its kind, its size in bytes and their order.
#[derive(Clone, Copy)]
pub struct Type {
    pub kind: Kind,
    pub size: u8,
    pub order: Order,
}

fn named_type(name: &str) -> Option<Type> {
    use Kind::*;
    let of = |kind, size, order| Some(Type { kind, size, order });
    let plain = |kind| of(kind, 0, Order::Little);
    match name {
        "byte" => return of(Integer, 1, Order::Little),
        "default" => return plain(Default),
        "clear" => return plain(Clear),
        "name" => return plain(Name),
        "use" => return plain(Use),
        "indirect" => return plain(Indirect),
        "string" => return plain(String),
        "pstring" => return plain(PString),
        "search" => return plain(Search),
        "regex" => return plain(Regex),
        "bestring16" => return plain(BeString16),
        "lestring16" => return plain(LeString16),
        "octal" => return plain(Octal),
        "der" => return plain(Der),
        "guid" | "leguid" => return of(Guid, 16, Order::Little),
        "beguid" => return of(Guid, 16, Order::Big),
        "offset" => return of(Offset, 8, Order::Little),
        _ => {}
    }
    let (order, rest) = match name.get(..2) {
        Some("be") => (Order::Big, &name[2..]),
        Some("le") => (Order::Little, &name[2..]),
        Some("me") => (Order::Middle, &name[2..]),
        _ => (Order::Little, name),
    };
    let (kind, size) = match rest {
        "short" => (Integer, 2),
        "long" => (Integer, 4),
        "quad" => (Integer, 8),
        "date" => (Date, 4),
        "ldate" => (LocalDate, 4),
        "qdate" => (Date, 8),
        "qldate" => (LocalDate, 8),
        "qwdate" => (WindowsDate, 8),
        "msdosdate" => (DosDate, 2),
        "msdostime" => (DosTime, 2),
        "float" => (Float, 4),
        "double" => (Double, 8),
        "id3" => (Id3, 4),
        _ => return None,
    };
    of(kind, size, order)
}

/// An arithmetic step: `&`, `|`, `^`, `+`, `-`, `*`, `/` or `%`.
fn operator(byte: u8) -> Option<u8> {
    b"&|^+-*/%".contains(&byte).then_some(byte)
}

/// An offset read from the file: `(x.t+n)`.
#[derive(Clone, Copy)]
pub struct Indirect {
    pub kind: Type,
    pub octal: bool,
    pub signed: bool,
    pub inverse: bool,
    pub operator: Option<u8>,
    /// The number is itself read from the file.
    pub nested: bool,
    pub number: i64,
}

#[derive(Clone)]
pub struct Rule {
    pub level: u32,
    pub offset: i64,
    /// Counted from where the rule above ended.
    pub relative: bool,
    /// The offset read is counted from there.
    pub indirect_relative: bool,
    /// Counted from the end of the file.
    pub from_end: bool,
    pub indirect: Option<Indirect>,
    pub kind: Type,
    pub unsigned: bool,
    pub mask: Option<(u8, u64)>,
    pub inverse: bool,
    pub flags: u32,
    pub range: u32,
    pub length_size: usize,
    pub length_big: bool,
    /// `=`, `!`, `<`, `>`, `&`, `^` or `x`.
    pub relation: u8,
    pub number: u64,
    pub float: f64,
    pub text: Vec<u8>,
    pub regex: OnceCell<Option<regex_automata::meta::Regex>>,
    pub no_space: bool,
    pub description: Vec<u8>,
    pub mime: String,
    pub apple: String,
    pub extensions: String,
    factor: Option<(u8, i64)>,
}

/// A rule and the continuations below it.
pub struct Entry {
    pub rules: Vec<Rule>,
    /// Whether it is tried on binary contents, else on text.
    pub binary: bool,
}

#[derive(Default)]
pub struct Database {
    pub entries: Vec<Entry>,
    pub names: HashMap<Vec<u8>, Entry>,
}

/// Why a line cannot be read: what PHP warns, if it does.
type Fault = Option<String>;

struct Cursor<'a> {
    line: &'a [u8],
    at: usize,
}

impl<'a> Cursor<'a> {
    fn peek(&self) -> u8 {
        self.line.get(self.at).copied().unwrap_or(0)
    }

    fn take(&mut self, byte: u8) -> bool {
        let found = self.peek() == byte;
        self.at += usize::from(found);
        found
    }

    fn rest(&self) -> std::borrow::Cow<'a, str> {
        String::from_utf8_lossy(self.line.get(self.at..).unwrap_or_default())
    }

    fn space(&mut self) {
        while self.peek().is_ascii_whitespace() {
            self.at += 1;
        }
    }

    fn word(&mut self) -> String {
        let start = self.at;
        while self.peek().is_ascii_alphanumeric() {
            self.at += 1;
        }
        String::from_utf8_lossy(&self.line[start..self.at]).into_owned()
    }

    /// A number as `strtoull` reads it with base 0, and whether it was
    /// written with a minus sign.
    fn number(&mut self) -> Option<(u64, bool)> {
        let start = self.at;
        self.space();
        let negative = self.peek() == b'-';
        if negative || self.peek() == b'+' {
            self.at += 1;
        }
        let mut radix = 10;
        if self.peek() == b'0' {
            radix = 8;
            if matches!(self.line.get(self.at + 1), Some(b'x' | b'X'))
                && self.line.get(self.at + 2).is_some_and(u8::is_ascii_hexdigit)
            {
                radix = 16;
                self.at += 2;
            }
        }
        let digits = self.at;
        let mut value: u64 = 0;
        while let Some(digit) = char::from(self.peek()).to_digit(radix) {
            value = value.saturating_mul(u64::from(radix)).saturating_add(u64::from(digit));
            self.at += 1;
        }
        if self.at == digits {
            self.at = start;
            return None;
        }
        Some((if negative { value.wrapping_neg() } else { value }, negative))
    }

    fn signed(&mut self) -> Option<i64> {
        self.number().map(|(value, _)| value as i64)
    }
}

/// The value with its sign carried up, unless the type is unsigned
/// (`file_signextend`).
pub fn extend(value: u64, size: u8, unsigned: bool) -> u64 {
    if unsigned {
        return value;
    }
    match size {
        1 => value as i8 as u64,
        2 => value as i16 as u64,
        4 => value as i32 as u64,
        _ => value,
    }
}

impl Rule {
    fn new(level: u32) -> Rule {
        Rule {
            level,
            offset: 0,
            relative: false,
            indirect_relative: false,
            from_end: false,
            indirect: None,
            kind: Type { kind: Kind::Default, size: 0, order: Order::Little },
            unsigned: false,
            mask: None,
            inverse: false,
            flags: 0,
            range: 0,
            length_size: 1,
            length_big: false,
            relation: b'=',
            number: 0,
            float: 0.0,
            text: Vec::new(),
            regex: OnceCell::new(),
            no_space: false,
            description: Vec::new(),
            mime: String::new(),
            apple: String::new(),
            extensions: String::new(),
            factor: None,
        }
    }

    /// `parse`, after the leading `>`s.
    fn parse(&mut self, line: &mut Cursor) -> Result<(), Fault> {
        if line.take(b'&') {
            self.relative = true;
        }
        if line.take(b'(') {
            let number = Type { kind: Kind::Integer, size: 4, order: Order::Little };
            self.indirect = Some(Indirect {
                kind: number,
                octal: false,
                signed: false,
                inverse: false,
                operator: None,
                nested: false,
                number: 0,
            });
            self.indirect_relative = std::mem::take(&mut self.relative);
            self.relative = line.take(b'&');
        }
        if self.level == 0 && (self.relative || self.indirect_relative) {
            return Err(Some("relative offset at level 0".to_string()));
        }
        if line.take(b'-') {
            self.from_end = true;
        } else {
            line.take(b'+');
        }
        let Some(offset) = line.signed() else {
            return Err(Some(format!("offset `{}' invalid", line.rest())));
        };
        // Offsets are kept in 32 bits, as in C.
        self.offset = i64::from(offset as i32);
        if let Some(mut indirect) = self.indirect {
            if matches!(line.peek(), b'.' | b',') {
                indirect.signed = line.peek() == b',';
                line.at += 1;
                use Order::{Big, Little, Middle};
                let letter = line.peek();
                let (kind, size, order) = match letter {
                    b'l' => (Kind::Integer, 4, Little),
                    b'L' => (Kind::Integer, 4, Big),
                    b'm' => (Kind::Integer, 4, Middle),
                    b'h' | b's' => (Kind::Integer, 2, Little),
                    b'H' | b'S' => (Kind::Integer, 2, Big),
                    b'c' | b'b' | b'C' | b'B' => (Kind::Integer, 1, Little),
                    b'e' | b'f' | b'g' => (Kind::Double, 8, Little),
                    b'E' | b'F' | b'G' => (Kind::Double, 8, Big),
                    b'i' => (Kind::Id3, 4, Little),
                    b'I' => (Kind::Id3, 4, Big),
                    b'o' => (Kind::Octal, 0, Little),
                    b'q' => (Kind::Integer, 8, Little),
                    b'Q' => (Kind::Integer, 8, Big),
                    _ => {
                        return Err(Some(format!("indirect offset type `{}' invalid", char::from(letter))));
                    }
                };
                indirect.kind = Type { kind, size, order };
                indirect.octal = kind == Kind::Octal;
                line.at += 1;
            }
            indirect.inverse = line.take(b'~');
            indirect.operator = operator(line.peek());
            line.at += usize::from(indirect.operator.is_some());
            indirect.nested = line.take(b'(');
            if line.peek().is_ascii_digit() || line.peek() == b'-' {
                let Some(number) = line.signed() else {
                    return Err(Some(format!("in_offset `{}' invalid", line.rest())));
                };
                indirect.number = i64::from(number as i32);
            }
            if !line.take(b')') || (indirect.nested && !line.take(b')')) {
                return Err(Some("missing ')' in indirect offset".to_string()));
            }
            self.indirect = Some(indirect);
        }
        line.space();
        self.parse_type(line)?;
        self.parse_modifiers(line)?;
        line.space();
        self.parse_value(line)?;
        line.space();
        if line.take(8) {
            self.no_space = true;
        } else if line.line.get(line.at..).is_some_and(|rest| rest.starts_with(b"\\b")) {
            self.no_space = true;
            line.at += 2;
        }
        let rest = line.line.get(line.at..).unwrap_or_default();
        self.description = rest[..rest.len().min(MAX_DESCRIPTION - 1)].to_vec();
        Ok(())
    }

    fn parse_type(&mut self, line: &mut Cursor) -> Result<(), Fault> {
        let start = line.at;
        let word = line.word();
        let mut found = named_type(&word);
        if found.is_none()
            && let Some(rest) = word.strip_prefix('u')
        {
            found = named_type(rest).or_else(|| standard_type(rest));
            self.unsigned = found.is_some();
        }
        if found.is_none() {
            found = match word.as_bytes().first() {
                Some(b'd') => standard_type(&word[1..]),
                _ if word == "s" => named_type("string"),
                _ => None,
            };
        }
        match found {
            Some(kind) => self.kind = kind,
            None => {
                line.at = start;
                return Err(Some(format!("type `{}' invalid", line.rest())));
            }
        }
        if self.kind.kind == Kind::Name && self.level != 0 {
            return Err(Some(format!("`name{}' entries can only be declared at top level", line.rest())));
        }
        Ok(())
    }

    /// The mask of a number or the flags of a string, after the type.
    fn parse_modifiers(&mut self, line: &mut Cursor) -> Result<(), Fault> {
        let string = self.kind.kind.is_string();
        if line.peek() == b'~' {
            self.inverse = !string;
            line.at += 1;
        }
        let Some(op) = operator(line.peek()) else {
            return Ok(());
        };
        if !string {
            line.at += 1;
            let mask = line.number().map_or(0, |(value, _)| value);
            self.mask = Some((op, extend(mask, self.kind.size, self.unsigned)));
            // A size may follow, as in C.
            while matches!(line.peek().to_ascii_lowercase(), b'u' | b'l' | b's' | b'h' | b'b' | b'c') {
                line.at += 1;
            }
            return Ok(());
        }
        if op != b'/' {
            return Err(Some(format!("invalid string/indirect op: `{}'", char::from(op))));
        }
        loop {
            line.at += 1;
            let byte = line.peek();
            if byte == 0 || byte.is_ascii_whitespace() {
                break;
            }
            if byte.is_ascii_digit() {
                self.range = line.number().map_or(0, |(value, _)| value as u32);
                line.at -= 1;
            } else if self.kind.kind == Kind::Indirect && byte == b'r' {
                self.flags |= RELATIVE;
            } else {
                let pascal = self.kind.kind == Kind::PString;
                let mut length = |size, big| {
                    self.length_size = size;
                    self.length_big = big;
                };
                match byte {
                    b'W' => self.flags |= COMPACT_SPACE,
                    b'w' => self.flags |= OPTIONAL_SPACE,
                    b'c' => self.flags |= IGNORE_LOWERCASE,
                    b'C' => self.flags |= IGNORE_UPPERCASE,
                    b's' => self.flags |= OFFSET_START,
                    b'b' => self.flags |= BINARY_TEST,
                    b't' => self.flags |= TEXT_TEST,
                    b'T' => self.flags |= TRIM,
                    b'f' => self.flags |= FULL_WORD,
                    b'B' if pascal => length(1, false),
                    b'H' if pascal => length(2, true),
                    b'h' if pascal => length(2, false),
                    b'L' if pascal => length(4, true),
                    b'l' if pascal => length(4, false),
                    // Lines are counted.
                    b'l' if self.kind.kind == Kind::Regex => length(4, false),
                    b'J' if pascal => self.flags |= INCLUDES_ITSELF,
                    _ => return Err(Some(format!("string modifier `{}' invalid", char::from(byte)))),
                }
            }
            // Further `/`s are only for reading.
            if line.line.get(line.at + 1) == Some(&b'/')
                && line.line.get(line.at + 2).is_some_and(|b| !b.is_ascii_whitespace())
            {
                line.at += 1;
            }
        }
        match self.kind.kind {
            Kind::Search if self.range == 0 => Err(Some(format!("missing range; defaulting to {DEFAULT_RANGE}\n"))),
            _ => Ok(()),
        }
    }

    /// The relation and the value it is with (`getvalue`).
    fn parse_value(&mut self, line: &mut Cursor) -> Result<(), Fault> {
        match line.peek() {
            byte @ (b'>' | b'<') => {
                self.relation = byte;
                line.at += 1;
                if line.peek() == b'=' {
                    return Err(Some(format!("{}= not supported", char::from(byte))));
                }
            }
            byte @ (b'&' | b'^' | b'=') => {
                self.relation = byte;
                line.at += 1;
                line.take(b'=');
            }
            b'!' => {
                self.relation = b'!';
                line.at += 1;
            }
            b'x' if line.line.get(line.at + 1).is_none_or(u8::is_ascii_whitespace) => {
                self.relation = b'x';
                line.at += 1;
            }
            _ => self.relation = b'=',
        }
        let kind = self.kind.kind;
        if self.relation != b'x' && line.peek() == 0 {
            return Err(Some(format!("incomplete magic `{}'", std::string::String::from_utf8_lossy(line.line))));
        }
        use Kind::*;
        if matches!(kind, String | PString | BeString16 | LeString16 | Regex | Search | Name | Use | Der | Octal) {
            if self.relation != b'x' {
                self.text = read_string(line)?;
            }
            return Ok(());
        }
        if self.relation == b'x' {
            return Ok(());
        }
        match kind {
            Float | Double => {
                let start = line.at;
                while matches!(line.peek(), b'0'..=b'9' | b'.' | b'-' | b'+' | b'e' | b'E') {
                    line.at += 1;
                }
                let written = std::str::from_utf8(&line.line[start..line.at]).unwrap_or("");
                self.float = written.parse().unwrap_or(0.0);
                if kind == Float {
                    self.float = f64::from(self.float as f32);
                }
            }
            Guid => {
                let start = line.at;
                while line.peek().is_ascii_hexdigit() || line.peek() == b'-' {
                    line.at += 1;
                }
                self.text = line.line[start..line.at].to_ascii_uppercase();
                if self.text.len() != 36 {
                    return Err(Some(format!("Error parsing guid `{}'", line.rest())));
                }
            }
            _ => {
                let Some((value, negative)) = line.number() else {
                    return Err(Some(format!("Unparsable number `{}'", line.rest())));
                };
                if matches!(kind, Default | Clear | Indirect) {
                    let name = match kind {
                        Default => "default",
                        Clear => "clear",
                        _ => "indirect",
                    };
                    return Err(Some(format!("Expected numeric type got `{name}'")));
                }
                self.number = extend(value, self.kind.size, self.unsigned);
                let size = u32::from(self.kind.size);
                if size < 8 {
                    let magnitude = if negative { value.wrapping_neg() } else { value };
                    let high = magnitude >> (size * 8);
                    if high != 0 && high != u64::MAX >> (size * 8) {
                        return Err(Some(format!("Overflow for numeric type value {magnitude:#x}")));
                    }
                }
                while matches!(line.peek().to_ascii_lowercase(), b'u' | b'l' | b's' | b'h' | b'b' | b'c') {
                    line.at += 1;
                }
            }
        }
        Ok(())
    }

    /// How much a match says (`apprentice_magic_strength`): the stronger
    /// entries are tried first.
    fn strength(&self) -> i64 {
        const STEP: i64 = 10;
        let length = self.text.len() as i64;
        let mut value = 2 * STEP;
        match self.kind.kind {
            Kind::Default => return 0,
            Kind::PString => value += (length + self.length_size as i64) * STEP,
            Kind::String | Kind::Octal => value += length * STEP,
            Kind::BeString16 | Kind::LeString16 => value += length * STEP / 2,
            Kind::Search if length > 0 => value += length * (STEP / length).max(1),
            Kind::Regex => {
                let plain = literal_length(&self.text);
                value += plain * (STEP / plain).max(1);
            }
            Kind::Search | Kind::Name | Kind::Use | Kind::Clear | Kind::Indirect => {}
            Kind::Der => value += STEP,
            _ => value += i64::from(self.kind.size) * STEP,
        }
        match self.relation {
            b'x' | b'!' => value = 0,
            b'=' => value += STEP,
            b'>' | b'<' => value -= 2 * STEP,
            _ => value -= STEP,
        }
        match self.factor {
            Some((b'+', factor)) => value += factor,
            Some((b'-', factor)) => value -= factor,
            Some((b'*', factor)) => value *= factor,
            Some((b'/', factor)) => value /= factor,
            _ => {}
        }
        value.max(1) + i64::from(self.description.is_empty())
    }
}

/// `d`, `dC`, `d2` and the like.
fn standard_type(rest: &str) -> Option<Type> {
    let rest = rest.strip_prefix('d').unwrap_or(rest);
    let size = match rest {
        "C" | "1" => 1,
        "S" | "2" => 2,
        "" | "I" | "L" | "4" => 4,
        "Q" | "8" => 8,
        _ => return None,
    };
    Some(Type { kind: Kind::Integer, size, order: Order::Little })
}

/// How much of a pattern stands for itself (`nonmagic`).
fn literal_length(pattern: &[u8]) -> i64 {
    let (mut at, mut count) = (0, 0);
    while at < pattern.len() {
        match pattern[at] {
            b'\\' => {
                at += 1;
                count += 1;
            }
            b'?' | b'*' | b'.' | b'+' | b'^' | b'$' => {}
            b'[' => {
                while at < pattern.len() && pattern[at] != b']' {
                    at += 1;
                }
                // The closing bracket counts.
                continue;
            }
            b'{' => {
                while at < pattern.len() && pattern[at] != b'}' {
                    at += 1;
                }
            }
            _ => count += 1,
        }
        at += 1;
    }
    count.max(1)
}

/// A string with C escapes, up to a space that is not escaped (`getstr`).
fn read_string(line: &mut Cursor) -> Result<Vec<u8>, Fault> {
    let mut text = Vec::new();
    while line.peek() != 0 && !line.peek().is_ascii_whitespace() {
        let mut byte = line.peek();
        line.at += 1;
        if byte == b'\\' {
            let Some(&escaped) = line.line.get(line.at) else {
                break;
            };
            line.at += 1;
            byte = match escaped {
                b'a' => 7,
                b'b' => 8,
                b'f' => 12,
                b'n' => b'\n',
                b'r' => b'\r',
                b't' => b'\t',
                b'v' => 11,
                b'0'..=b'7' => {
                    let mut value = u32::from(escaped - b'0');
                    for _ in 0..2 {
                        let Some(digit) = char::from(line.peek()).to_digit(8) else {
                            break;
                        };
                        value = value * 8 + digit;
                        line.at += 1;
                    }
                    value as u8
                }
                b'x' => match char::from(line.peek()).to_digit(16) {
                    Some(first) => {
                        line.at += 1;
                        let mut value = first;
                        if let Some(second) = char::from(line.peek()).to_digit(16) {
                            value = value * 16 + second;
                            line.at += 1;
                        }
                        value as u8
                    }
                    None => b'x',
                },
                other => other,
            };
        }
        if text.len() >= MAX_STRING - 1 {
            return Err(None);
        }
        text.push(byte);
    }
    Ok(text)
}

/// The rule lines being gathered into entries.
#[derive(Default)]
struct Reader {
    entries: Vec<Vec<Rule>>,
    current: Vec<Rule>,
}

impl Reader {
    fn finish(&mut self) {
        if !self.current.is_empty() {
            self.entries.push(std::mem::take(&mut self.current));
        }
    }

    /// A rule line. One that cannot be read still begins or continues an
    /// entry.
    fn rule(&mut self, line: &[u8]) -> Result<(), Fault> {
        let level = line.iter().take_while(|&&b| b == b'>').count();
        if level == 0 {
            self.finish();
        } else if self.current.is_empty() {
            return Err(None);
        }
        let mut rule = Rule::new(level as u32);
        let result = rule.parse(&mut Cursor { line, at: level });
        self.current.push(rule);
        result
    }

    /// A `!:` line.
    fn annotation(&mut self, line: &[u8]) -> Result<(), Fault> {
        let mut words = Cursor { line, at: 2 };
        let kind = words.word();
        words.space();
        if self.current.is_empty() {
            return Err(None);
        }
        if kind == "strength" {
            let first = &mut self.current[0];
            if first.factor.is_some() {
                return Err(Some("Current entry already has a strength type".to_string()));
            }
            if first.kind.kind == Kind::Name {
                return Err(Some("Strength setting is not supported in \"name\" magic entries".to_string()));
            }
            let op = words.peek();
            if !b"+-*/".contains(&op) {
                return Err(Some(format!("Unknown factor op `{}'", char::from(op))));
            }
            words.at += 1;
            words.space();
            let factor = words.signed().unwrap_or(0);
            if !(0..=255).contains(&factor) || (op == b'/' && factor == 0) {
                return Err(Some(format!("Bad factor `{factor}'")));
            }
            first.factor = Some((op, factor));
            return Ok(());
        }
        let Some(rule) = self.current.last_mut() else {
            return Err(None);
        };
        let (target, name, extra): (&mut String, &str, &[u8]) = match kind.as_str() {
            "mime" => (&mut rule.mime, "MIME", b"+-/.$?:{};="),
            "apple" => (&mut rule.apple, "APPLE", b"!+-./?"),
            "ext" => (&mut rule.extensions, "EXTENSION", b",!+-/@?_$&~."),
            _ => return Err(None),
        };
        if !target.is_empty() {
            return Err(Some(format!("Current entry already has a {name} type")));
        }
        if rule.description.is_empty() {
            return Err(Some(format!("Current entry does not yet have a description for adding a {name} type")));
        }
        let value = &line[words.at..];
        let good = value.iter().take_while(|&&b| b.is_ascii_alphanumeric() || extra.contains(&b));
        *target = good.map(|&b| char::from(b)).collect();
        if target.is_empty() {
            return Err(None);
        }
        Ok(())
    }
}

impl Database {
    /// Reads source files, in order. With anything wrong in them there is no
    /// database; the warnings are given either way.
    pub fn load(files: &[Vec<u8>]) -> (Option<Database>, Vec<String>) {
        let mut reader = Reader::default();
        let mut warnings = Vec::new();
        let mut broken = false;
        for file in files {
            for line in file.split(|&b| b == b'\n') {
                let line = line.split(|&b| b == 0).next().unwrap_or_default();
                let result = match line {
                    [] | [b'#', ..] => continue,
                    [b'!', b':', ..] => reader.annotation(line),
                    _ => reader.rule(line),
                };
                if let Err(fault) = result {
                    broken = true;
                    // As many as libmagic gives before it stops reading.
                    if let Some(warning) = fault
                        && warnings.len() < 20
                    {
                        warnings.push(warning);
                    }
                }
            }
            reader.finish();
        }
        if broken {
            return (None, warnings);
        }
        let mut entries: Vec<(i64, Vec<Rule>)> =
            reader.entries.into_iter().map(|rules| (rules[0].strength(), rules)).collect();
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.0));
        let mut database = Database::default();
        for (_, rules) in entries {
            let binary = is_binary_test(&rules[0]);
            let entry = Entry { rules, binary };
            if entry.rules[0].kind.kind == Kind::Name {
                database.names.insert(entry.rules[0].text.clone(), entry);
            } else {
                database.entries.push(entry);
            }
        }
        (Some(database), warnings)
    }
}

/// `set_test_type`: what the entry's first rule looks for tells whether it
/// is for text.
fn is_binary_test(rule: &Rule) -> bool {
    match rule.kind.kind {
        Kind::String | Kind::PString | Kind::BeString16 | Kind::LeString16 | Kind::Regex | Kind::Search => {
            if rule.flags & BINARY_TEST != 0 {
                true
            } else if rule.flags & TEXT_TEST != 0 {
                false
            } else {
                !matches!(rule.kind.kind, Kind::Regex | Kind::Search) || std::str::from_utf8(&rule.text).is_err()
            }
        }
        _ => true,
    }
}
