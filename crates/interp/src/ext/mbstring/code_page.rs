//! The Japanese, Chinese and Korean code pages of one to four bytes.
//!
//! Their characters are those of encoding_rs, the WHATWG Encoding Standard's
//! tables, changed where PHP differs (`code_page_tables`).

use super::code_page_tables::{self as differences, Differences};
use super::codec::BAD;
use encoding_rs::{BIG5, EUC_JP, EUC_KR, GB18030, GBK, SHIFT_JIS};
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CodePage {
    EucJp,
    Sjis,
    Cp932,
    /// GB18030 as of 2005.
    Gb18030Old,
    /// GB18030-2022.
    Gb18030,
    EucCn,
    Cp936,
    EucKr,
    Big5,
    Cp950,
    Uhc,
}

/// The characters of one to three bytes, the bytes taken as one number.
struct Table {
    decode: HashMap<u32, u32>,
    encode: HashMap<u32, u32>,
}

fn table(page: CodePage) -> &'static Table {
    static TABLES: [OnceLock<Table>; 11] = [const { OnceLock::new() }; 11];
    TABLES[page as usize].get_or_init(|| build(page))
}

fn differences(page: CodePage) -> &'static Differences {
    match page {
        CodePage::EucJp => &differences::EUC_JP,
        CodePage::Sjis => &differences::SJIS,
        CodePage::Cp932 => &differences::CP932,
        CodePage::Gb18030Old => &differences::GB18030_OLD,
        CodePage::Gb18030 => &differences::GB18030,
        CodePage::EucCn => &differences::EUC_CN,
        CodePage::Cp936 => &differences::CP936,
        CodePage::EucKr => &differences::EUC_KR,
        CodePage::Big5 => &differences::BIG5,
        CodePage::Cp950 => &differences::CP950,
        CodePage::Uhc => &differences::UHC,
    }
}

/// The one character encoding_rs reads in the bytes.
fn whatwg(encoding: &'static encoding_rs::Encoding, bytes: &[u8]) -> Option<u32> {
    let text = encoding.decode_without_bom_handling_and_without_replacement(bytes)?;
    let mut characters = text.chars();
    match (characters.next(), characters.next()) {
        (Some(c), None) => Some(c.into()),
        _ => None,
    }
}

/// Whether the page has encoding_rs's character of these bytes, where
/// encoding_rs has more rows than the page.
fn takes(page: CodePage, lead: u8, trail: u8) -> bool {
    let row = (0xA1..=0xFE).contains(&trail);
    match page {
        // JIS X 0208 alone: no vendors' rows.
        CodePage::Sjis => lead <= 0x84 || (0x88..=0xEA).contains(&lead),
        // No NEC row 13 and no IBM rows 89 to 92.
        CodePage::EucJp => lead != 0xAD && !(0xF9..=0xFC).contains(&lead),
        CodePage::EucCn => row && matches!(lead, 0xA1..=0xA9 | 0xB0..=0xF7),
        // No Hong Kong additions.
        CodePage::Big5 => matches!(lead, 0xA1..=0xC7 | 0xC9..=0xF9),
        CodePage::Cp950 => matches!(lead, 0xA1..=0xC6 | 0xC9..=0xF9),
        CodePage::EucKr => row && matches!(lead, 0xA1..=0xAC | 0xB0..=0xC8 | 0xCA..=0xFD),
        _ => true,
    }
}

/// CP950's user-defined characters: private use code points, row by row.
fn user_defined(lead: u8, trail: u8) -> Option<u32> {
    let cell = match trail {
        0x40..=0x7E if lead != 0xC6 => trail - 0x40,
        0xA1..=0xFE => trail - 0x62,
        _ => return None,
    };
    let (first, code) = match lead {
        0xFA..=0xFE => (0xFA, 0xE000),
        0x8E..=0xA0 => (0x8E, 0xE311),
        0x81..=0x8D => (0x81, 0xEEB8),
        0xC6..=0xC8 => (0xC6, 0xF672),
        _ => return None,
    };
    Some(code + u32::from(lead - first) * 157 + u32::from(cell))
}

fn build(page: CodePage) -> Table {
    let source = match page {
        CodePage::Sjis | CodePage::Cp932 => SHIFT_JIS,
        CodePage::EucJp => EUC_JP,
        CodePage::Big5 | CodePage::Cp950 => BIG5,
        CodePage::EucKr | CodePage::Uhc => EUC_KR,
        _ => GBK,
    };
    let mut decode = HashMap::new();
    for lead in 0x80..=0xFFu8 {
        if let Some(code) = whatwg(source, &[lead]) {
            decode.insert(lead.into(), code);
        }
        for trail in 0..=0xFFu8 {
            let bytes = u32::from(u16::from_be_bytes([lead, trail]));
            if takes(page, lead, trail)
                && let Some(code) = whatwg(source, &[lead, trail])
            {
                decode.insert(bytes, code);
            }
            if page == CodePage::Cp950
                && let Some(code) = user_defined(lead, trail)
            {
                decode.insert(bytes, code);
            }
            if page == CodePage::EucJp
                && let Some(code) = whatwg(source, &[0x8F, lead, trail])
            {
                decode.insert(0x8F_0000 | bytes, code);
            }
        }
    }
    let differences = differences(page);
    for &(bytes, count) in differences.absent {
        for bytes in bytes..bytes + count {
            decode.remove(&bytes);
        }
    }
    for &(bytes, code, count) in differences.decode {
        decode.extend((0..count).map(|i| (bytes + i, code + i)));
    }

    // A character with several forms is written as the lowest of them; CP932
    // passes over NEC's copy of IBM's characters (rows ED and EE).
    let mut forms: Vec<u32> = decode.keys().copied().collect();
    let copy = |bytes: u32| page == CodePage::Cp932 && (0xED00..0xEF00).contains(&bytes);
    forms.sort_unstable_by_key(|&bytes| (copy(bytes), bytes));
    let mut encode = HashMap::new();
    for bytes in forms {
        encode.entry(decode[&bytes]).or_insert(bytes);
    }
    for &(code, bytes, count) in differences.encode {
        encode.extend((0..count).map(|i| (code + i, bytes + i)));
    }
    Table { decode, encode }
}

fn is_gb18030(page: CodePage) -> bool {
    matches!(page, CodePage::Gb18030 | CodePage::Gb18030Old)
}

/// The number of four-byte forms before the first code point past U+FFFF, and
/// the number of that code point's form.
const FOUR_IN_BMP: u32 = 39420;
const FOUR_PAST_BMP: u32 = 189_000;

/// The character of the four-byte form with this number in order.
fn four_byte_character(page: CodePage, number: u32) -> Option<u32> {
    let own = if page == CodePage::Gb18030 { differences::GB18030_FOUR } else { differences::GB18030_OLD_FOUR };
    if let Some(&(_, code)) = own.iter().find(|&&(n, _)| n == number) {
        return Some(code);
    }
    let bytes = [number / 12600 + 0x81, number / 1260 % 10 + 0x30, number / 10 % 126 + 0x81, number % 10 + 0x30];
    whatwg(GB18030, &bytes.map(|b| b as u8))
}

/// The number of the four-byte form of a character without a shorter one.
fn four_byte_number(page: CodePage, code: u32) -> Option<u32> {
    static NUMBERS: [OnceLock<HashMap<u32, u32>>; 2] = [const { OnceLock::new() }; 2];
    if let Some(above) = code.checked_sub(0x10000) {
        return (code <= 0x10FFFF).then_some(FOUR_PAST_BMP + above);
    }
    let numbers = NUMBERS[usize::from(page == CodePage::Gb18030)].get_or_init(|| {
        (0..FOUR_IN_BMP).filter_map(|number| Some((four_byte_character(page, number)?, number))).collect()
    });
    numbers.get(&code).copied()
}

/// Writes the character; `false` if the page has not got it.
pub fn encode(page: CodePage, code: u32, out: &mut Vec<u8>) -> bool {
    if code < 0x80 {
        out.push(code as u8);
        return true;
    }
    if let Some(&bytes) = table(page).encode.get(&code) {
        let length = if bytes > 0xFFFF {
            3
        } else if bytes > 0xFF {
            2
        } else {
            1
        };
        out.extend_from_slice(&bytes.to_be_bytes()[4 - length..]);
        return true;
    }
    if is_gb18030(page)
        && let Some(number) = four_byte_number(page, code)
    {
        let bytes = [number / 12600 + 0x81, number / 1260 % 10 + 0x30, number / 10 % 126 + 0x81, number % 10 + 0x30];
        out.extend(bytes.map(|b| b as u8));
        return true;
    }
    false
}

/// How many bytes are read as one character or one error when `lead`, a byte
/// above ASCII, comes before `next`.
fn sequence(page: CodePage, lead: u8, next: Option<u8>) -> usize {
    let trail = next.unwrap_or(0);
    let pair = match page {
        CodePage::Sjis => matches!(lead, 0x81..=0x9F | 0xE0..=0xEF),
        CodePage::Cp932 => matches!(lead, 0x81..=0x9F | 0xE0..=0xFC),
        CodePage::EucJp if lead == 0x8F => return 3,
        CodePage::EucJp => matches!(lead, 0x8E | 0xA1..=0xFE),
        CodePage::Gb18030 | CodePage::Gb18030Old | CodePage::Cp936 | CodePage::Cp950 => {
            matches!(lead, 0x81..=0xFE)
        }
        // Two lead bytes without characters stand alone before a byte that
        // could follow them.
        CodePage::Big5 => matches!(lead, 0xA1..=0xF9) && !(lead == 0xC8 && matches!(trail, 0x40..=0x7E | 0xA1..=0xFE)),
        CodePage::Uhc => matches!(lead, 0x81..=0xFD) && !(lead == 0xC9 && matches!(trail, 0x41..=0xFE)),
        CodePage::EucKr => matches!(lead, 0xA1..=0xAC | 0xB0..=0xC8 | 0xCA..=0xFD),
        CodePage::EucCn => matches!(lead, 0xA1..=0xA9 | 0xB0..=0xF7),
    };
    if pair {
        2
    } else {
        1
    }
}

/// One character of GB18030 at the start of `bytes`, which is above ASCII, and
/// how many bytes it took.
fn gb18030(page: CodePage, bytes: &[u8]) -> (Option<u32>, usize) {
    let lead = bytes[0];
    let lookup = |number: u32| table(page).decode.get(&number).copied();
    let Some(&second) = bytes.get(1).filter(|_| (0x81..=0xFE).contains(&lead)) else {
        return (lookup(lead.into()), 1);
    };
    if !second.is_ascii_digit() {
        return (lookup(u32::from(u16::from_be_bytes([lead, second]))), 2);
    }
    // Only these lead bytes begin forms of four.
    if !matches!(lead, 0x81..=0x84 | 0x90..=0xE3) {
        return (None, 2);
    }
    match bytes.get(2..4.min(bytes.len())).unwrap_or_default() {
        &[third @ 0x81..=0xFE, fourth] => {
            let character = fourth.is_ascii_digit().then(|| {
                let number = ((u32::from(lead - 0x81) * 10 + u32::from(second - b'0')) * 126 + u32::from(third - 0x81))
                    * 10
                    + u32::from(fourth - b'0');
                match number.checked_sub(FOUR_PAST_BMP) {
                    Some(above) => (above <= 0xFFFFF).then_some(0x10000 + above),
                    None if number < FOUR_IN_BMP => four_byte_character(page, number),
                    None => None,
                }
            });
            (character.flatten(), 4)
        }
        [_, ..] => (None, 3),
        [] => (None, 2),
    }
}

pub fn decode(page: CodePage, bytes: &[u8]) -> Vec<u32> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let lead = bytes[at];
        if lead < 0x80 {
            out.push(lead.into());
            at += 1;
            continue;
        }
        let (character, length) = if is_gb18030(page) {
            gb18030(page, &bytes[at..])
        } else {
            // A cut off sequence is one error.
            let length = sequence(page, lead, bytes.get(at + 1).copied());
            let form = bytes.get(at..at + length);
            let number = form.map(|form| form.iter().fold(0, |n, &b| n << 8 | u32::from(b)));
            (number.and_then(|number| table(page).decode.get(&number).copied()), length)
        };
        out.push(character.unwrap_or(BAD));
        at += length;
    }
    out
}

/// The length of a character as `mb_str_split` and `mb_strcut` measure it, by
/// its first bytes alone, well formed or not.
fn length(page: CodePage, bytes: &[u8]) -> usize {
    match (page, bytes[0]) {
        (CodePage::Sjis, 0x81..=0x9F | 0xE0..=0xEF) => 2,
        (CodePage::Cp932, 0x81..=0x9F | 0xE0..=0xFF) => 2,
        (CodePage::EucJp, 0x8E | 0xA1..=0xFE) => 2,
        (CodePage::EucJp, 0x8F) => 3,
        (CodePage::Sjis | CodePage::Cp932 | CodePage::EucJp, _) => 1,
        (CodePage::EucKr | CodePage::EucCn, 0xA1..=0xFE) => 2,
        (CodePage::EucKr | CodePage::EucCn, _) => 1,
        (_, 0x81..=0xFE) if is_gb18030(page) && bytes.get(1).is_some_and(u8::is_ascii_digit) => 4,
        (_, 0x81..=0xFE) => 2,
        _ => 1,
    }
}

/// Parts of `size` characters, the bytes as they are.
pub fn split(page: CodePage, bytes: &[u8], size: usize) -> Vec<Vec<u8>> {
    let mut parts = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        let mut end = start;
        for _ in 0..size {
            if end >= bytes.len() {
                break;
            }
            end += length(page, &bytes[end..]);
        }
        end = end.min(bytes.len());
        parts.push(bytes[start..end].to_vec());
        start = end;
    }
    parts
}

/// The start of the character that holds the byte at `at`. At the end of the
/// bytes it is the end, or the start of a last character that is cut off.
pub fn boundary(page: CodePage, bytes: &[u8], at: usize) -> usize {
    let mut start = 0;
    while start < bytes.len() {
        let next = start + length(page, &bytes[start..]);
        if next > at {
            break;
        }
        start = next;
    }
    start.min(bytes.len())
}
