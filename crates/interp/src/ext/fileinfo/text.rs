// From libmagic's encoding.c and ascmagic.c:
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

//! What text is: its encoding, and what kind of text it is. The rules follow
//! libmagic's `encoding.c`, `ascmagic.c`, `is_json.c` and `is_csv.c`.
//! `is_json.c`: Copyright (c) 2018 Christos Zoulas; `is_csv.c`: Copyright (c)
//! 2019 Christos Zoulas; both under the two-clause BSD licence, whose text is
//! in THIRD_PARTY_NOTICES.md.

/// Longer lines than this are remarked on.
const LONG_LINE: usize = 300;

#[derive(Clone, Copy, PartialEq)]
pub enum Encoding {
    Ascii,
    Utf8,
    Utf8Bom,
    Utf16Little,
    Utf16Big,
    Utf32Little,
    Utf32Big,
    Latin1,
    Extended,
    Ebcdic,
    InternationalEbcdic,
    Binary,
}

/// `from_ebcdic`: what each EBCDIC byte is in ASCII.
#[rustfmt::skip]
const FROM_EBCDIC: [u8; 256] = [
  0,   1,   2,   3, 156,   9, 134, 127, 151, 141, 142,  11,  12,  13,  14,  15,
 16,  17,  18,  19, 157, 133,   8, 135,  24,  25, 146, 143,  28,  29,  30,  31,
128, 129, 130, 131, 132,  10,  23,  27, 136, 137, 138, 139, 140,   5,   6,   7,
144, 145,  22, 147, 148, 149, 150,   4, 152, 153, 154, 155,  20,  21, 158,  26,
b' ', 160, 161, 162, 163, 164, 165, 166, 167, 168, 213, b'.', b'<', b'(', b'+', b'|',
b'&', 169, 170, 171, 172, 173, 174, 175, 176, 177, b'!', b'$', b'*', b')', b';', b'~',
b'-', b'/', 178, 179, 180, 181, 182, 183, 184, 185, 203, b',', b'%', b'_', b'>', b'?',
186, 187, 188, 189, 190, 191, 192, 193, 194, b'`', b':', b'#', b'@', b'\'',b'=', b'"',
195, b'a', b'b', b'c', b'd', b'e', b'f', b'g', b'h', b'i', 196, 197, 198, 199, 200, 201,
202, b'j', b'k', b'l', b'm', b'n', b'o', b'p', b'q', b'r', b'^', 204, 205, 206, 207, 208,
209, 229, b's', b't', b'u', b'v', b'w', b'x', b'y', b'z', 210, 211, 212, b'[', 214, 215,
216, 217, 218, 219, 220, 221, 222, 223, 224, 225, 226, 227, 228, b']', 230, 231,
b'{', b'A', b'B', b'C', b'D', b'E', b'F', b'G', b'H', b'I', 232, 233, 234, 235, 236, 237,
b'}', b'J', b'K', b'L', b'M', b'N', b'O', b'P', b'Q', b'R', 238, 239, 240, 241, 242, 243,
b'\\',159, b'S', b'T', b'U', b'V', b'W', b'X', b'Y', b'Z', 244, 245, 246, 247, 248, 249,
b'0', b'1', b'2', b'3', b'4', b'5', b'6', b'7', b'8', b'9', 250, 251, 252, 253, 254, 255
];

impl Encoding {
    pub fn is_wide(self) -> bool {
        matches!(self, Encoding::Utf16Little | Encoding::Utf16Big | Encoding::Utf32Little | Encoding::Utf32Big)
    }

    /// As `FILEINFO_MIME_ENCODING` names it.
    pub fn mime(self) -> &'static str {
        match self {
            Encoding::Ascii => "us-ascii",
            Encoding::Utf8 | Encoding::Utf8Bom => "utf-8",
            Encoding::Utf16Little => "utf-16le",
            Encoding::Utf16Big => "utf-16be",
            Encoding::Utf32Little => "utf-32le",
            Encoding::Utf32Big => "utf-32be",
            Encoding::Latin1 => "iso-8859-1",
            Encoding::Extended => "unknown-8bit",
            Encoding::Ebcdic | Encoding::InternationalEbcdic => "ebcdic",
            Encoding::Binary => "binary",
        }
    }

    fn words(self) -> &'static str {
        match self {
            Encoding::Ascii => "ASCII text",
            Encoding::Utf8 => "Unicode text, UTF-8 text",
            Encoding::Utf8Bom => "Unicode text, UTF-8 (with BOM) text",
            Encoding::Utf16Little => "Unicode text, UTF-16, little-endian text",
            Encoding::Utf16Big => "Unicode text, UTF-16, big-endian text",
            Encoding::Utf32Little => "Unicode text, UTF-32, little-endian text",
            Encoding::Utf32Big => "Unicode text, UTF-32, big-endian text",
            Encoding::Latin1 => "ISO-8859 text",
            Encoding::Extended => "Non-ISO extended-ASCII text",
            Encoding::Ebcdic => "EBCDIC text",
            Encoding::InternationalEbcdic => "International EBCDIC text",
            Encoding::Binary => "data",
        }
    }
}

/// A byte that text of any encoding here can hold.
fn is_text(byte: u8) -> bool {
    matches!(byte, 7..=13 | 26 | 27 | 0x20..=0x7e | 0x80..)
}

pub fn encoding(data: &[u8]) -> Encoding {
    // `looks_ucs32`
    for (mark, encoding) in [(b"\xff\xfe\0\0", Encoding::Utf32Little), (b"\0\0\xfe\xff", Encoding::Utf32Big)] {
        if data.starts_with(mark) {
            return encoding;
        }
    }
    for (mark, encoding) in [(b"\xff\xfe", Encoding::Utf16Little), (b"\xfe\xff", Encoding::Utf16Big)] {
        if data.starts_with(mark) && data.len() >= 4 {
            return encoding;
        }
    }
    if data.is_empty() {
        return Encoding::Binary;
    }
    if !data.iter().all(|&b| is_text(b)) {
        return ebcdic(data);
    }
    if data.is_ascii() {
        return Encoding::Ascii;
    }
    let utf8 = match std::str::from_utf8(data) {
        Ok(_) => true,
        // Only the start of a long file was read.
        Err(error) => error.error_len().is_none(),
    };
    if utf8 {
        return if data.starts_with(b"\xef\xbb\xbf") { Encoding::Utf8Bom } else { Encoding::Utf8 };
    }
    if data.iter().all(|&b| !(0x80..0xa0).contains(&b) || b == 0x85) { Encoding::Latin1 } else { Encoding::Extended }
}

/// Whether there is text to describe: in UTF-32 every number must be a
/// character.
pub fn is_readable(data: &[u8], encoding: Encoding) -> bool {
    match encoding {
        Encoding::Binary => false,
        Encoding::Utf32Little | Encoding::Utf32Big => {
            characters(data, encoding).iter().all(|&c| char::from_u32(c).is_some())
        }
        _ => true,
    }
}

/// The text as UTF-8, which other encodings of Unicode are turned into.
pub fn utf8(data: &[u8], encoding: Encoding) -> std::borrow::Cow<'_, [u8]> {
    if !encoding.is_wide() && !matches!(encoding, Encoding::Ebcdic | Encoding::InternationalEbcdic) {
        return data.into();
    }
    let characters = characters(data, encoding);
    let text: String = characters.iter().filter_map(|&c| char::from_u32(c)).collect();
    text.into_bytes().into()
}

/// The encoding of what is no text as it stands.
fn ebcdic(data: &[u8]) -> Encoding {
    let ascii = |b: u8| (is_text(b) && b < 0x80) || b == 0x85;
    let converted = || data.iter().map(|&b| FROM_EBCDIC[usize::from(b)]);
    if converted().all(ascii) {
        Encoding::Ebcdic
    } else if converted().all(|b| ascii(b) || b >= 0xa0) {
        Encoding::InternationalEbcdic
    } else {
        Encoding::Binary
    }
}

/// The text as characters, for looking at its lines.
fn characters(data: &[u8], encoding: Encoding) -> Vec<u32> {
    match encoding {
        Encoding::Utf16Little | Encoding::Utf16Big => data[2..]
            .chunks_exact(2)
            .map(|pair| {
                let pair = [pair[0], pair[1]];
                u32::from(match encoding {
                    Encoding::Utf16Little => u16::from_le_bytes(pair),
                    _ => u16::from_be_bytes(pair),
                })
            })
            .collect(),
        Encoding::Utf32Little | Encoding::Utf32Big => data[4..]
            .chunks_exact(4)
            .map(|c| {
                let bytes = [c[0], c[1], c[2], c[3]];
                match encoding {
                    Encoding::Utf32Little => u32::from_le_bytes(bytes),
                    _ => u32::from_be_bytes(bytes),
                }
            })
            .collect(),
        Encoding::Utf8 | Encoding::Utf8Bom => String::from_utf8_lossy(data).chars().map(u32::from).collect(),
        Encoding::Ebcdic | Encoding::InternationalEbcdic => {
            data.iter().map(|&b| u32::from(FROM_EBCDIC[usize::from(b)])).collect()
        }
        _ => data.iter().map(|&b| u32::from(b)).collect(),
    }
}

/// "ASCII text" with what is to be said about its lines.
pub fn describe(data: &[u8], encoding: Encoding, executable: bool) -> String {
    let (mut crlf, mut lf, mut cr, mut nel) = (0, 0, 0, 0);
    let (mut line_start, mut longest) = (0, 0);
    let (mut escapes, mut backspaces) = (false, false);
    let mut after_cr = false;
    for (at, &c) in characters(data, encoding).iter().enumerate() {
        if after_cr && c != 10 {
            cr += 1;
        }
        match c {
            10 if after_cr => crlf += 1,
            10 => lf += 1,
            0x85 => nel += 1,
            27 => escapes = true,
            8 => backspaces = true,
            _ => {}
        }
        after_cr = c == 13;
        if matches!(c, 10 | 13 | 0x85) {
            line_start = at + 1;
        } else if at - line_start + 1 > LONG_LINE {
            longest = longest.max(at - line_start + 1);
        }
    }
    let mut text = encoding.words().to_string();
    if executable {
        text.push_str(" executable");
    }
    if longest > 0 {
        text.push_str(&format!(", with very long lines ({longest})"));
    }
    let endings: Vec<&str> =
        [(crlf, "CRLF"), (cr, "CR"), (lf, "LF"), (nel, "NEL")].iter().filter(|e| e.0 > 0).map(|e| e.1).collect();
    if crlf + cr + lf + nel == 0 {
        text.push_str(", with no line terminators");
    } else if endings != ["LF"] {
        text.push_str(&format!(", with {} line terminators", endings.join(", ")));
    }
    if escapes {
        text.push_str(", with escape sequences");
    }
    if backspaces {
        text.push_str(", with overstriking");
    }
    text
}

/// Two or more lines with the same number, two or more, of fields; libmagic
/// looks at ten.
pub fn is_csv(data: &[u8]) -> bool {
    let mut quoted = false;
    let (mut commas, mut first, mut lines) = (0, 0, 0);
    for &byte in data {
        match byte {
            b'"' => quoted = !quoted,
            b',' if !quoted => commas += 1,
            b'\n' if !quoted => {
                lines += 1;
                if lines == 1 {
                    first = commas;
                } else if commas != first {
                    return false;
                }
                if lines == 10 {
                    break;
                }
                commas = 0;
            }
            _ => {}
        }
    }
    first > 0 && lines >= 2
}
