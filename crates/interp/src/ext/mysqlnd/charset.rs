// Escaping for the character sets whose multi-byte characters can hide a
// quote or a backslash. A close port of `ext/mysqlnd/mysqlnd_charset.c` of
// php-src 8.6, Copyright (c) The PHP Group and Contributors, Modified BSD
// License (see THIRD_PARTY_NOTICES.md). Authors: Andrey Hristov, Ulf Wendel,
// Georg Richter.

/// The character-set families that differ in how they are escaped.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cset {
    Single,
    Big5,
    EucJp,
    Sjis,
    EucKr,
    Gb2312,
    Gbk,
    Ucs2,
    Utf16,
    Utf32,
    Gb18030,
}

/// Whether the client has a character set of this name
/// (`mysqlnd_find_charset_name`).
pub fn known(name: &[u8]) -> bool {
    const NAMES: &str = "armscii8 ascii big5 binary cp1250 cp1251 cp1256 cp1257 cp850 cp852 cp866 cp932 dec8 \
        eucjpms euckr gb18030 gb2312 gbk geostd8 greek hebrew hp8 keybcs2 koi8r koi8u latin1 latin2 latin5 latin7 \
        macce macroman sjis swe7 tis620 ucs2 ujis utf16 utf16le utf32 utf8 utf8mb3 utf8mb4";
    NAMES.split_whitespace().any(|known| name.eq_ignore_ascii_case(known.as_bytes()))
}

impl Cset {
    /// `mysqlnd_find_charset_name` for the escaping families: case-insensitive, trimmed.
    pub fn from_name(name: &str) -> Cset {
        let name = name.trim();
        let names: [(&str, Cset); 13] = [
            ("big5", Cset::Big5),
            ("ujis", Cset::EucJp),
            ("eucjpms", Cset::EucJp),
            ("sjis", Cset::Sjis),
            ("cp932", Cset::Sjis),
            ("euckr", Cset::EucKr),
            ("gb2312", Cset::Gb2312),
            ("gbk", Cset::Gbk),
            ("ucs2", Cset::Ucs2),
            ("utf16", Cset::Utf16),
            ("utf16le", Cset::Utf16),
            ("utf32", Cset::Utf32),
            ("gb18030", Cset::Gb18030),
        ];
        let mut i = 0;
        while i < names.len() {
            if name.eq_ignore_ascii_case(names[i].0) {
                return names[i].1;
            }
            i += 1;
        }
        Cset::Single
    }

    /// The first byte that can start a multi-byte character (`lowest_mb_byte`).
    fn lowest(self) -> u8 {
        match self {
            Cset::Single => 0xFF,
            Cset::Big5 | Cset::Gb2312 => 0xA1,
            Cset::Ucs2 | Cset::Utf16 | Cset::Utf32 | Cset::Gb18030 => 0,
            _ => 0x80,
        }
    }

    /// The `check_mb_*` function: the length of the valid character at the start of `s`, or 0.
    /// Never more than `s.len()`.
    fn valid_len(self, s: &[u8]) -> usize {
        let at = |i: usize| s.get(i).copied();
        let tail_in = |i: usize, ranges: &[(u8, u8)]| at(i).is_some_and(|b| ranges.iter().any(|r| b >= r.0 && b <= r.1));
        let c = s[0];
        match self {
            Cset::Single => 0,
            Cset::Big5 => ((0xA1..=0xF9).contains(&c) && tail_in(1, &[(0x40, 0x7E), (0xA1, 0xFE)])) as usize * 2,
            Cset::Sjis => (((0x81..=0x9F).contains(&c) || (0xE0..=0xFC).contains(&c)) && tail_in(1, &[(0x40, 0x7E), (0x80, 0xFC)])) as usize * 2,
            Cset::EucKr => (c >= 0x80 && tail_in(1, &[(0xA1, 0xFE)])) as usize * 2,
            Cset::Gb2312 => ((0xA1..=0xF7).contains(&c) && tail_in(1, &[(0xA1, 0xFE)])) as usize * 2,
            Cset::Gbk => ((0x81..=0xFE).contains(&c) && tail_in(1, &[(0x40, 0x7E), (0x80, 0xFE)])) as usize * 2,
            Cset::EucJp => {
                if c < 0x80 {
                    0
                } else if (0xA1..=0xFE).contains(&c) && tail_in(1, &[(0xA1, 0xFE)]) {
                    2
                } else if c == 0x8E && tail_in(1, &[(0xA1, 0xDF)]) {
                    2
                } else if c == 0x8F && tail_in(1, &[(0xA1, 0xFE)]) && tail_in(2, &[(0xA1, 0xFE)]) {
                    3
                } else {
                    0
                }
            }
            Cset::Ucs2 => {
                if s.len() >= 2 {
                    2
                } else {
                    0
                }
            }
            Cset::Utf32 => {
                if s.len() >= 4 {
                    4
                } else {
                    0
                }
            }
            Cset::Utf16 => {
                if s.len() < 2 || c & 0xFC == 0xDC {
                    0
                } else if c & 0xFC == 0xD8 {
                    if s.len() >= 4 && s[2] & 0xFC == 0xDC {
                        4
                    } else {
                        0
                    }
                } else {
                    2
                }
            }
            Cset::Gb18030 => {
                if !(0x81..=0xFE).contains(&c) || s.len() < 2 {
                    0
                } else if tail_in(1, &[(0x40, 0x7E), (0x80, 0xFE)]) {
                    2
                } else if s.len() > 3 && tail_in(1, &[(0x30, 0x39)]) && tail_in(2, &[(0x81, 0xFE)]) && tail_in(3, &[(0x30, 0x39)]) {
                    4
                } else {
                    0
                }
            }
        }
    }

    /// The `mysqlnd_mbcharlen_*` test: is `c` a lead byte of a multi-byte character.
    fn is_lead(self, c: u8) -> bool {
        match self {
            Cset::Single => false,
            Cset::Big5 => (0xA1..=0xF9).contains(&c),
            Cset::Sjis => (0x81..=0x9F).contains(&c) || (0xE0..=0xFC).contains(&c),
            Cset::EucKr => (0xA1..=0xFE).contains(&c),
            Cset::Gb2312 => (0xA1..=0xF7).contains(&c),
            Cset::Gbk | Cset::Gb18030 => (0x81..=0xFE).contains(&c),
            Cset::EucJp => (0xA1..=0xFE).contains(&c) || c == 0x8E || c == 0x8F,
            Cset::Ucs2 | Cset::Utf16 | Cset::Utf32 => true,
        }
    }
}

/// `mysql_real_escape_string_quote(conn, to, from, len, '\'')`: with NO_BACKSLASH_ESCAPES only the
/// quote doubles (`mysqlnd_cset_escape_quotes`), otherwise the backslash escapes of
/// `mysqlnd_cset_escape_slashes`. A valid multi-byte character is copied as it is; with
/// backslashes a lead byte that starts no valid character gets a backslash.
pub fn escape_into(out: &mut Vec<u8>, raw: &[u8], cset: Cset, no_backslash: bool) {
    let lowest = cset.lowest();
    let mut i = 0;
    while i < raw.len() {
        let b = raw[i];
        let mut esc = 0u8;
        if cset != Cset::Single && b >= lowest {
            let len = cset.valid_len(&raw[i..]);
            if len != 0 {
                out.extend_from_slice(&raw[i..i + len]);
                i += len;
                continue;
            }
            if !no_backslash && cset.is_lead(b) {
                esc = b;
            }
        }
        if no_backslash {
            if b == b'\'' {
                out.push(b'\'');
            }
            out.push(b);
            i += 1;
            continue;
        }
        if esc == 0 {
            esc = match b {
                0 => b'0',
                b'\n' => b'n',
                b'\r' => b'r',
                b'\\' | b'\'' | b'"' => b,
                0x1a => b'Z',
                _ => 0,
            };
        }
        if esc != 0 {
            out.push(b'\\');
            out.push(esc);
        } else {
            out.push(b);
        }
        i += 1;
    }
}

