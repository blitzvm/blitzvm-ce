//! HZ (RFC 1843), ISO-2022-JP (RFC 1468) and ISO-2022-KR (RFC 1557): sets of
//! two bytes in seven bits, switched to and from within the text.
//!
//! Their characters are those of the eight-bit code pages with the high bits
//! taken away, with the few exceptions PHP makes.

use super::code_page::{self, CodePage};
use super::codec::BAD;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scheme {
    Iso2022Jp,
    Hz,
    Iso2022Kr,
}

/// What the bytes are read or written as.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Ascii,
    /// JIS X 0201's Latin letters: ASCII with a yen sign and an overline.
    Roman,
    /// Half-width katakana, one byte each.
    Kana,
    /// The two-byte set of HZ (GB 2312) or ISO-2022-KR (KS X 1001), and JIS X
    /// 0208 of ISO-2022-JP.
    Double,
    /// JIS X 0212.
    Supplement,
}

const ESC: u8 = 0x1B;
const SHIFT_OUT: u8 = 0x0E;
const SHIFT_IN: u8 = 0x0F;
const DESIGNATE_KR: &[u8] = b"\x1b$)C";

/// The one character a code page reads in the bytes.
fn read(page: CodePage, bytes: &[u8]) -> u32 {
    match code_page::decode(page, bytes)[..] {
        [code] => code,
        _ => BAD,
    }
}

/// The character of a pair of bytes from 0x21 to 0x7E.
fn pair_character(scheme: Scheme, mode: Mode, first: u8, second: u8) -> u32 {
    let pair = [first | 0x80, second | 0x80];
    match (scheme, mode) {
        // Where GB 2312 has a double vertical line, HZ has a parallel sign.
        (Scheme::Hz, _) if pair == [0xA1, 0xAC] => 0x2225,
        (Scheme::Hz, _) => read(CodePage::EucCn, &pair),
        // Without the euro and registered signs, added to KS X 1001 in 1998.
        (Scheme::Iso2022Kr, _) if matches!(pair, [0xA2, 0xE6 | 0xE7]) => BAD,
        (Scheme::Iso2022Kr, _) => read(CodePage::Uhc, &pair),
        (Scheme::Iso2022Jp, Mode::Supplement) => read(CodePage::EucJp, &[0x8F, pair[0], pair[1]]),
        (Scheme::Iso2022Jp, _) => read(CodePage::EucJp, &pair),
    }
}

/// The pair of bytes a character is written as in the two-byte set.
fn pair_of(scheme: Scheme, code: u32) -> Option<[u8; 2]> {
    let page = match scheme {
        // PHP writes these two otherwise than it reads them.
        Scheme::Hz if code == 0x2225 => return Some([0x21, 0x4E]),
        Scheme::Hz if code == 0x2016 => return None,
        Scheme::Hz => CodePage::EucCn,
        Scheme::Iso2022Kr => CodePage::Uhc,
        // The macron is written as the full-width one.
        Scheme::Iso2022Jp if code == 0xAF => return Some([0x21, 0x31]),
        Scheme::Iso2022Jp => CodePage::EucJp,
    };
    let mut bytes = Vec::new();
    code_page::encode(page, code, &mut bytes);
    match bytes[..] {
        [first @ 0xA1..=0xFF, second @ 0xA1..=0xFF] => Some([first & 0x7F, second & 0x7F]),
        _ => None,
    }
}

/// What one step over the bytes read: a character or an error, or only a
/// switch of mode.
struct Step {
    character: Option<u32>,
    start: usize,
    end: usize,
}

struct Reader<'a> {
    scheme: Scheme,
    bytes: &'a [u8],
    at: usize,
    mode: Mode,
    /// How many of the next bytes are read as themselves, in any mode.
    literal: usize,
    /// Whether nothing was used that the encoding's standard has not.
    strict: bool,
    /// Whether the bytes ended where more were needed.
    cut_off: bool,
}

impl<'a> Reader<'a> {
    fn new(scheme: Scheme, bytes: &'a [u8]) -> Reader<'a> {
        Reader { scheme, bytes, at: 0, mode: Mode::Ascii, literal: 0, strict: true, cut_off: false }
    }

    fn next(&mut self) -> Option<u8> {
        let byte = self.bytes.get(self.at).copied();
        self.at += usize::from(byte.is_some());
        self.cut_off |= byte.is_none();
        byte
    }

    /// The pair that begins with `first`; one error if the second byte is
    /// missing or is none.
    fn pair(&mut self, first: u8) -> u32 {
        match self.next() {
            Some(second @ 0x21..=0x7E) => pair_character(self.scheme, self.mode, first, second),
            _ => BAD,
        }
    }

    fn hz(&mut self, byte: u8) -> Option<u32> {
        if byte == b'~' {
            match (self.next(), self.mode) {
                (Some(b'{'), Mode::Ascii) => self.mode = Mode::Double,
                (Some(b'}'), Mode::Double) => self.mode = Mode::Ascii,
                (Some(b'~'), Mode::Ascii) => return Some(u32::from('~')),
                (Some(b'\n') | None, _) => {}
                _ => return Some(BAD),
            }
            return None;
        }
        Some(match self.mode {
            // The rows GB 2312 has.
            Mode::Double if matches!(byte, 0x21..=0x29 | 0x30..=0x77) => self.pair(byte),
            Mode::Ascii if byte < 0x80 => byte.into(),
            _ => BAD,
        })
    }

    fn korean(&mut self, byte: u8) -> Option<u32> {
        match byte {
            ESC => {
                // The byte that does not go on with the designation is part
                // of the error.
                if DESIGNATE_KR[1..].iter().any(|&expected| self.next() != Some(expected)) {
                    return Some(BAD);
                }
                self.mode = Mode::Ascii;
            }
            SHIFT_OUT => self.mode = Mode::Double,
            SHIFT_IN => self.mode = Mode::Ascii,
            _ => {
                return Some(match self.mode {
                    Mode::Double if (0x21..=0x7E).contains(&byte) => self.pair(byte),
                    Mode::Ascii if byte < 0x80 => byte.into(),
                    _ => BAD,
                });
            }
        }
        None
    }

    /// The mode the escape sequence after ESC switches to. One that is cut off
    /// is taken whole. Of an unknown one the ESC is bad, and the `$` and `(`
    /// that began it stand for themselves.
    fn japanese_escape(&mut self) -> Option<u32> {
        let rest = &self.bytes[self.at..];
        let (mode, length, standard) = match rest {
            [b'$', b'@' | b'B', ..] => (Mode::Double, 2, true),
            [b'$', b'(', b'@' | b'B', ..] => (Mode::Double, 3, false),
            [b'$', b'(', b'D', ..] => (Mode::Supplement, 3, false),
            [b'(', b'B', ..] => (Mode::Ascii, 2, true),
            [b'(', b'J', ..] => (Mode::Roman, 2, true),
            [b'(', b'H', ..] => (Mode::Ascii, 2, false),
            [b'(', b'I', ..] => (Mode::Kana, 2, false),
            [] | [b'$' | b'('] | [b'$', b'('] => {
                self.at = self.bytes.len();
                self.cut_off = true;
                return Some(BAD);
            }
            _ => {
                self.literal = match rest {
                    [b'$', b'(', ..] => 2,
                    [b'$' | b'(', ..] => 1,
                    _ => 0,
                };
                return Some(BAD);
            }
        };
        self.at += length;
        self.mode = mode;
        self.strict &= standard;
        None
    }

    fn japanese(&mut self, byte: u8) -> Option<u32> {
        let kana = |byte: u8| 0xFF61 + u32::from(byte - 0x21);
        if self.literal > 0 {
            self.literal -= 1;
            return Some(byte.into());
        }
        match byte {
            ESC => return self.japanese_escape(),
            SHIFT_OUT | SHIFT_IN => {
                self.mode = if byte == SHIFT_OUT { Mode::Kana } else { Mode::Ascii };
                self.strict = false;
                return None;
            }
            0xA1..=0xDF => {
                self.strict = false;
                return Some(kana(byte & 0x7F));
            }
            0x80.. => return Some(BAD),
            _ => {}
        }
        Some(match (self.mode, byte) {
            (Mode::Kana, 0x21..=0x5F) => kana(byte),
            (Mode::Roman, b'\\') => 0xA5,
            (Mode::Roman, b'~') => 0x203E,
            (Mode::Double | Mode::Supplement, 0x21..=0x7E) => self.pair(byte),
            _ => byte.into(),
        })
    }
}

impl Iterator for Reader<'_> {
    type Item = Step;

    fn next(&mut self) -> Option<Step> {
        let start = self.at;
        let byte = self.bytes.get(start).copied()?;
        self.at += 1;
        let character = match self.scheme {
            Scheme::Hz => self.hz(byte),
            Scheme::Iso2022Kr => self.korean(byte),
            Scheme::Iso2022Jp => self.japanese(byte),
        };
        Some(Step { character, start, end: self.at })
    }
}

/// The code points, and whether the text keeps to the standard: ISO-2022-JP
/// ends in ASCII and uses nothing that RFC 1468 has not.
pub fn decode(scheme: Scheme, bytes: &[u8]) -> (Vec<u32>, bool) {
    let mut reader = Reader::new(scheme, bytes);
    let text = reader.by_ref().filter_map(|step| step.character).collect();
    let strict = scheme != Scheme::Iso2022Jp || (reader.strict && reader.mode == Mode::Ascii);
    (text, strict)
}

/// Writes characters, switching modes as they need.
pub struct Writer {
    scheme: Scheme,
    mode: Mode,
    /// Whether ISO-2022-KR's designation, which comes first, is written.
    designated: bool,
}

impl Writer {
    pub fn new(scheme: Scheme) -> Writer {
        Writer { scheme, mode: Mode::Ascii, designated: false }
    }

    fn switch(&mut self, mode: Mode, out: &mut Vec<u8>) {
        if self.mode == mode {
            return;
        }
        let sequence: &[u8] = match (self.scheme, mode) {
            (Scheme::Hz, Mode::Ascii) => b"~}",
            (Scheme::Hz, _) => b"~{",
            (Scheme::Iso2022Kr, Mode::Ascii) => &[SHIFT_IN],
            (Scheme::Iso2022Kr, _) => &[SHIFT_OUT],
            (Scheme::Iso2022Jp, Mode::Ascii) => b"\x1b(B",
            (Scheme::Iso2022Jp, Mode::Roman) => b"\x1b(J",
            (Scheme::Iso2022Jp, _) => b"\x1b$B",
        };
        out.extend_from_slice(sequence);
        self.mode = mode;
    }

    /// Writes the character; `false` if the encoding has not got it.
    pub fn put(&mut self, code: u32, out: &mut Vec<u8>) -> bool {
        if self.scheme == Scheme::Iso2022Kr && !self.designated {
            out.extend_from_slice(DESIGNATE_KR);
            self.designated = true;
        }
        if code < 0x80 {
            self.switch(Mode::Ascii, out);
            out.push(code as u8);
            if self.scheme == Scheme::Hz && code == u32::from('~') {
                out.push(b'~');
            }
        } else if self.scheme == Scheme::Iso2022Jp && code == 0xA5 {
            self.switch(Mode::Roman, out);
            out.push(b'\\');
        } else if let Some(pair) = pair_of(self.scheme, code) {
            self.switch(Mode::Double, out);
            out.extend_from_slice(&pair);
        } else {
            return false;
        }
        true
    }

    /// How many bytes `finish` would write.
    fn closing(&self) -> usize {
        match (self.scheme, self.mode) {
            (_, Mode::Ascii) => 0,
            (Scheme::Hz, _) => 2,
            (Scheme::Iso2022Kr, _) => 1,
            (Scheme::Iso2022Jp, _) => 3,
        }
    }

    /// Returns to ASCII, where text ends.
    pub fn finish(&mut self, out: &mut Vec<u8>) {
        self.switch(Mode::Ascii, out);
    }
}

/// What `mb_strcut` keeps or leaves whole: the characters read from one byte,
/// and where the first of the bytes they took is and the last ends.
struct Group {
    characters: Vec<u32>,
    start: usize,
    end: usize,
}

/// The bytes as groups. An unknown escape sequence of ISO-2022-JP gives its
/// error, its own characters and the next one together. An error for bytes cut
/// off at the end is not among them.
fn groups(scheme: Scheme, bytes: &[u8]) -> (Vec<Group>, bool) {
    let mut reader = Reader::new(scheme, bytes);
    let mut groups: Vec<Group> = Vec::new();
    let mut open = false;
    loop {
        let literal = reader.literal > 0;
        let Some(step) = Iterator::next(&mut reader) else { break };
        let character = step.character.filter(|&code| code != BAD || !reader.cut_off);
        match groups.last_mut() {
            // The character after them, if it is of one byte, goes with them.
            Some(group) if open && step.end == step.start + 1 => {
                group.characters.extend(character);
                group.end = step.end;
            }
            _ => groups.push(Group { characters: character.into_iter().collect(), start: step.start, end: step.end }),
        }
        open = literal || reader.literal > 0;
    }
    (groups, reader.cut_off)
}

/// `mb_strcut`: from the character that holds the byte at `from`, as many
/// characters as can be written, whole and closed, in `length` bytes. Errors
/// are dropped from ISO-2022-JP and are question marks in the others.
pub fn cut(scheme: Scheme, bytes: &[u8], from: usize, length: usize) -> Vec<u8> {
    let mut writer = Writer::new(scheme);
    let mut out = Vec::new();
    if length == 0 {
        return out;
    }
    // No more is written than there is input from `from` on.
    let limit = length.min(bytes.len() - from);
    // Whether `from` is within a pair or near the start of an escape sequence,
    // and whether any character is left.
    let (mut within, mut left) = (false, false);
    let (groups, cut_off) = groups(scheme, bytes);
    // Anywhere in a pair or designation that the end cuts off counts as within.
    within |= cut_off && groups.last().is_some_and(|group| group.start < from);
    // A character or designation that the end cuts off is one still left.
    left |= cut_off && groups.last().is_some_and(|group| group.end > from);
    for group in groups {
        within |= group.start < from && from < group.end && from - group.start <= 2;
        if group.end <= from {
            continue;
        }
        let (mode, designated, written) = (writer.mode, writer.designated, out.len());
        for mut code in group.characters {
            if code == BAD {
                if scheme == Scheme::Iso2022Jp {
                    continue;
                }
                code = u32::from('?');
            }
            left = true;
            writer.put(code, &mut out);
        }
        if out.len() + writer.closing() > limit {
            out.truncate(written);
            (writer.mode, writer.designated) = (mode, designated);
            break;
        }
    }
    writer.finish(&mut out);
    // PHP gives the designation of ISO-2022-KR alone in some cases where no
    // character fits behind it.
    let short = limit <= DESIGNATE_KR.len();
    let alone = (within && (left || short)) || (left && !short);
    if out.is_empty() && scheme == Scheme::Iso2022Kr && alone {
        out.extend_from_slice(DESIGNATE_KR);
    }
    out
}
