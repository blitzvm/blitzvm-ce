//! `mb_convert_kana`: between the halfwidth and fullwidth forms of kana,
//! letters, digits and signs, and between hiragana and katakana.
//!
//! The flags and their messages follow `ext/mbstring/mbstring.c` of php-src 8.6
//! (Copyright The PHP Group and Contributors), Modified BSD License
//! (BSD-3-Clause). Which character becomes which is what PHP itself answers.

use super::codec::{decode, encode};
use super::settings::substitute;
use super::{argument_error, encoding_argument};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("mb_convert_kana", mb_convert_kana);
}

/// The flag letters. Each of the first eight is the opposite of the one eight
/// places further on.
const LETTERS: &[u8; 17] = b"ARNSKHMCarnskhmcV";

/// A set of flags, one bit for each of `LETTERS`.
#[derive(Clone, Copy, Default)]
struct Flags(u32);

impl Flags {
    fn has(self, letter: u8) -> bool {
        LETTERS.iter().position(|&l| l == letter).is_some_and(|bit| self.0 & (1 << bit) != 0)
    }

    /// Adds a letter of a mode string; false if it is none. `A` and `a` take
    /// the letters and digits with them.
    fn add(&mut self, letter: u8) -> bool {
        let letters: &[u8] = match letter {
            b'A' => b"ARN",
            b'a' => b"arn",
            _ => std::slice::from_ref(&letter),
        };
        for letter in letters {
            let Some(bit) = LETTERS.iter().position(|l| l == letter) else {
                return false;
            };
            self.0 |= 1 << bit;
        }
        true
    }

    /// What PHP says of flags that cannot go together.
    fn conflict(self) -> Option<String> {
        let both = |first: u8, second: u8| format!("must not combine '{}' and '{}' flags", first as char, second as char);
        if let Some(bit) = (0..8).find(|bit| self.0 & (self.0 >> 8) & (1 << bit) != 0) {
            // `R` and `N` are named as `A` if that is there too.
            let named = |letter: u8, whole: u8| {
                if matches!(letter.to_ascii_uppercase(), b'R' | b'N') && self.has(whole) { whole } else { letter }
            };
            return Some(both(named(LETTERS[bit], b'A'), named(LETTERS[bit + 8], b'a')));
        }
        [(b'H', b'K'), (b'h', b'C'), (b'h', b'c'), (b'k', b'C'), (b'k', b'c')]
            .into_iter()
            .find(|&(first, second)| self.has(first) && self.has(second))
            .map(|(first, second)| both(first, second))
    }
}

const VOICED_MARK: u32 = 0xFF9E;
const SEMI_VOICED_MARK: u32 = 0xFF9F;

/// The fullwidth forms of U+FF61 to U+FF9F, with katakana for the kana.
/// Printed from PHP itself.
const FULLWIDTH: [u16; 63] = [
    0x3002, 0x300C, 0x300D, 0x3001, 0x30FB, 0x30F2, 0x30A1, 0x30A3,
    0x30A5, 0x30A7, 0x30A9, 0x30E3, 0x30E5, 0x30E7, 0x30C3, 0x30FC,
    0x30A2, 0x30A4, 0x30A6, 0x30A8, 0x30AA, 0x30AB, 0x30AD, 0x30AF,
    0x30B1, 0x30B3, 0x30B5, 0x30B7, 0x30B9, 0x30BB, 0x30BD, 0x30BF,
    0x30C1, 0x30C4, 0x30C6, 0x30C8, 0x30CA, 0x30CB, 0x30CC, 0x30CD,
    0x30CE, 0x30CF, 0x30D2, 0x30D5, 0x30D8, 0x30DB, 0x30DE, 0x30DF,
    0x30E0, 0x30E1, 0x30E2, 0x30E4, 0x30E6, 0x30E8, 0x30E9, 0x30EA,
    0x30EB, 0x30EC, 0x30ED, 0x30EF, 0x30F3, 0x309B, 0x309C,
];

/// The halfwidth forms of the katakana U+30A1 to U+30F4: a character and the
/// sound mark that follows it, or 0. Printed from PHP itself.
const HALFWIDTH: [(u16, u16); 84] = [
    (0xFF67, 0), (0xFF71, 0), (0xFF68, 0), (0xFF72, 0), (0xFF69, 0), (0xFF73, 0),
    (0xFF6A, 0), (0xFF74, 0), (0xFF6B, 0), (0xFF75, 0), (0xFF76, 0), (0xFF76, 0xFF9E),
    (0xFF77, 0), (0xFF77, 0xFF9E), (0xFF78, 0), (0xFF78, 0xFF9E), (0xFF79, 0), (0xFF79, 0xFF9E),
    (0xFF7A, 0), (0xFF7A, 0xFF9E), (0xFF7B, 0), (0xFF7B, 0xFF9E), (0xFF7C, 0), (0xFF7C, 0xFF9E),
    (0xFF7D, 0), (0xFF7D, 0xFF9E), (0xFF7E, 0), (0xFF7E, 0xFF9E), (0xFF7F, 0), (0xFF7F, 0xFF9E),
    (0xFF80, 0), (0xFF80, 0xFF9E), (0xFF81, 0), (0xFF81, 0xFF9E), (0xFF6F, 0), (0xFF82, 0),
    (0xFF82, 0xFF9E), (0xFF83, 0), (0xFF83, 0xFF9E), (0xFF84, 0), (0xFF84, 0xFF9E), (0xFF85, 0),
    (0xFF86, 0), (0xFF87, 0), (0xFF88, 0), (0xFF89, 0), (0xFF8A, 0), (0xFF8A, 0xFF9E),
    (0xFF8A, 0xFF9F), (0xFF8B, 0), (0xFF8B, 0xFF9E), (0xFF8B, 0xFF9F), (0xFF8C, 0), (0xFF8C, 0xFF9E),
    (0xFF8C, 0xFF9F), (0xFF8D, 0), (0xFF8D, 0xFF9E), (0xFF8D, 0xFF9F), (0xFF8E, 0), (0xFF8E, 0xFF9E),
    (0xFF8E, 0xFF9F), (0xFF8F, 0), (0xFF90, 0), (0xFF91, 0), (0xFF92, 0), (0xFF93, 0),
    (0xFF6C, 0), (0xFF94, 0), (0xFF6D, 0), (0xFF95, 0), (0xFF6E, 0), (0xFF96, 0),
    (0xFF97, 0), (0xFF98, 0), (0xFF99, 0), (0xFF9A, 0), (0xFF9B, 0), (0xFF9C, 0),
    (0xFF9C, 0), (0xFF72, 0), (0xFF74, 0), (0xFF66, 0), (0xFF9D, 0), (0xFF73, 0xFF9E),
];

/// The fullwidth kana for a halfwidth one, taking in the sound mark after it
/// if the two make one character and `V` asks for that. The flag says whether
/// the mark was taken.
fn widen_kana(code: u32, next: Option<u32>, flags: Flags) -> (u32, bool) {
    let hiragana = flags.has(b'H');
    let mut wide = u32::from(FULLWIDTH[(code - 0xFF61) as usize]);
    let mut taken = false;
    if flags.has(b'V') {
        // In fullwidth the voiced kana follows the plain one, and the semi-voiced
        // one follows that.
        let step = match (code, next) {
            (0xFF76..=0xFF84 | 0xFF8A..=0xFF8E, Some(VOICED_MARK)) => Some(1),
            (0xFF8A..=0xFF8E, Some(SEMI_VOICED_MARK)) => Some(2),
            _ => None,
        };
        if let Some(step) = step {
            wide += step;
            taken = true;
        } else if code == 0xFF73 && next == Some(VOICED_MARK) && !hiragana {
            // U+30F4 is apart from U+30A6, and there is no hiragana for it here.
            wide = 0x30F4;
            taken = true;
        }
    }
    if hiragana && matches!(wide, 0x30A1..=0x30F3) {
        wide -= 0x60;
    }
    (wide, taken)
}

/// The halfwidth form of a katakana or of a sign that goes with kana.
fn narrow_kana(code: u32) -> Option<(u32, Option<u32>)> {
    let sign = match code {
        0x3001 => 0xFF64,
        0x3002 => 0xFF61,
        0x300C => 0xFF62,
        0x300D => 0xFF63,
        0x309B => VOICED_MARK,
        0x309C => SEMI_VOICED_MARK,
        0x30FB => 0xFF65,
        0x30FC => 0xFF70,
        0x30A1..=0x30F4 => {
            let (narrow, mark) = HALFWIDTH[(code - 0x30A1) as usize];
            return Some((u32::from(narrow), (mark != 0).then_some(u32::from(mark))));
        }
        _ => return None,
    };
    Some((sign, None))
}

/// What a character that is not widened kana becomes, with a second one if it
/// takes two.
fn convert_character(code: u32, flags: Flags) -> (u32, Option<u32>) {
    // A hiragana is narrowed as the katakana of the same sound.
    if flags.has(b'h')
        && matches!(code, 0x3041..=0x3093)
        && let Some(narrow) = narrow_kana(code + 0x60)
    {
        return narrow;
    }
    // The signs are narrowed by `h` and `k` alike, the katakana by `k` only.
    if (flags.has(b'k') || (flags.has(b'h') && !matches!(code, 0x30A1..=0x30F4)))
        && let Some(narrow) = narrow_kana(code)
    {
        return narrow;
    }

    let becomes = match code {
        // ASCII and its fullwidth forms, without the quotes, `\` and `~`.
        0x21..=0x7D if flags.has(b'A') && !matches!(code, 0x22 | 0x27 | 0x5C) => code + 0xFEE0,
        0xFF01..=0xFF5D if flags.has(b'a') && !matches!(code, 0xFF02 | 0xFF07 | 0xFF3C) => code - 0xFEE0,
        0x2212 if flags.has(b'a') => 0x2D,
        0x41..=0x5A | 0x61..=0x7A if flags.has(b'R') => code + 0xFEE0,
        0xFF21..=0xFF3A | 0xFF41..=0xFF5A if flags.has(b'r') => code - 0xFEE0,
        0x30..=0x39 if flags.has(b'N') => code + 0xFEE0,
        0xFF10..=0xFF19 if flags.has(b'n') => code - 0xFEE0,
        0x20 if flags.has(b'S') => 0x3000,
        0x3000 if flags.has(b's') => 0x20,
        // Hiragana and katakana, with their iteration marks.
        0x3041..=0x3093 | 0x309D..=0x309E if flags.has(b'C') => code + 0x60,
        0x30A1..=0x30F3 | 0x30FD..=0x30FE if flags.has(b'c') => code - 0x60,
        // The signs that `A` and `a` leave alone.
        0x22 if flags.has(b'M') => 0x201D,
        0x27 if flags.has(b'M') => 0x2019,
        0x5C | 0xA5 if flags.has(b'M') => 0xFFE5,
        0x7E | 0x203E if flags.has(b'M') => 0xFFE3,
        0x201C | 0x201D if flags.has(b'm') => 0x22,
        0x2018 | 0x2019 if flags.has(b'm') => 0x27,
        0xFF3C | 0xFFE5 if flags.has(b'm') => 0x5C,
        0x203E | 0xFFE3 if flags.has(b'm') => 0x7E,
        _ => code,
    };
    (becomes, None)
}

fn convert_text(text: &[u32], flags: Flags) -> Vec<u32> {
    let widens = flags.has(b'K') || flags.has(b'H');
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    while let Some(&code) = text.get(at) {
        at += 1;
        if widens && matches!(code, 0xFF61..=0xFF9F) {
            let (wide, taken) = widen_kana(code, text.get(at).copied(), flags);
            out.push(wide);
            at += usize::from(taken);
        } else {
            let (first, second) = convert_character(code, flags);
            out.push(first);
            out.extend(second);
        }
    }
    out
}

fn mb_convert_kana(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let mut flags = Flags::default();
    if args.len() > 1 {
        for &letter in args.str(1).iter() {
            if !flags.add(letter) {
                let mut message = b"contains invalid flag: '".to_vec();
                message.extend([letter, b'\'']);
                return Err(argument_error(interp, args, 1, message));
            }
        }
        if let Some(message) = flags.conflict() {
            return Err(argument_error(interp, args, 1, message));
        }
    } else {
        flags.add(b'K');
        flags.add(b'V');
    }
    let encoding = encoding_argument(interp, args, 2)?;

    let converted = convert_text(&decode(encoding, &text), flags);
    // What cannot be written is not counted among the illegal characters.
    let mut illegal = 0;
    Ok(Value::str(encode(encoding, &converted, substitute(interp), &mut illegal)))
}
