//! The sound of an English word as consonants ("metaphone").
//!
//! Close translation of PHP 8.6's `ext/standard/metaphone.c`. Source: php-src; authors:
//! The PHP Group and Contributors, Thies C. Arntzen; licence: Modified BSD
//! (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.
//! Based on CPAN's Text-Metaphone by Michael G. Schwern.

/// "sh" and "th" are written with these.
const SH: u8 = b'X';
const TH: u8 = b'0';

fn is_vowel(c: u8) -> bool {
    matches!(c, b'A' | b'E' | b'I' | b'O' | b'U')
}

/// C and G are soft before these.
fn makes_soft(c: u8) -> bool {
    matches!(c, b'E' | b'I' | b'Y')
}

/// These form one sound with a following H.
fn affects_h(c: u8) -> bool {
    matches!(c, b'C' | b'G' | b'P' | b'S' | b'T')
}

/// These keep a following GH from sounding as F.
fn silences_gh(c: u8) -> bool {
    matches!(c, b'B' | b'D' | b'H')
}

/// `max_phonemes` 0 means no limit.
pub fn metaphone(word: &[u8], max_phonemes: usize) -> Vec<u8> {
    // The word ends at a zero byte.
    let word = word.split(|&b| b == 0).next().unwrap_or_default();
    // The letter at `i` in upper case; 0 beyond the end.
    let at = |i: usize| word.get(i).map_or(0, u8::to_ascii_uppercase);
    let mut out = Vec::new();

    let Some(mut i) = word.iter().position(u8::is_ascii_alphabetic) else {
        return out;
    };

    // The first letter has rules of its own.
    let first = at(i);
    let next = at(i + 1);
    let (sound, used) = match first {
        b'A' if next == b'E' => (Some(b'E'), 2),
        b'G' | b'K' | b'P' if next == b'N' => (Some(b'N'), 2),
        b'W' if next == b'R' => (Some(b'R'), 2),
        b'W' if next == b'H' || is_vowel(next) => (Some(b'W'), 2),
        b'X' => (Some(b'S'), 1),
        b'A' | b'E' | b'I' | b'O' | b'U' => (Some(first), 1),
        _ => (None, 0),
    };
    out.extend(sound);
    i += used;

    while i < word.len() && (max_phonemes == 0 || out.len() < max_phonemes) {
        let letter = at(i);
        let previous = if i >= 1 { at(i - 1) } else { 0 };
        let next = at(i + 1);
        let after_next = if next != 0 { at(i + 2) } else { 0 };
        let back = |n: usize| if i >= n { at(i - n) } else { 0 };
        // Letters already used by this sound.
        let mut skip = 0;

        // Doubled letters sound once, except CC.
        if letter.is_ascii_alphabetic() && !(letter == previous && letter != b'C') {
            match letter {
                b'B' if previous != b'M' => out.push(b'B'),
                b'C' => {
                    if makes_soft(next) {
                        if next == b'I' && after_next == b'A' {
                            out.push(SH);
                        } else if previous != b'S' {
                            out.push(b'S');
                        }
                    } else if next == b'H' {
                        out.push(SH);
                        skip = 1;
                    } else {
                        out.push(b'K');
                    }
                }
                b'D' => {
                    if next == b'G' && makes_soft(after_next) {
                        out.push(b'J');
                        skip = 1;
                    } else {
                        out.push(b'T');
                    }
                }
                b'G' => {
                    if next == b'H' {
                        if !(silences_gh(back(3)) || back(4) == b'H') {
                            out.push(b'F');
                            skip = 1;
                        }
                    } else if next == b'N' {
                        // Silent at the end of a word and in "-GNED".
                        let dropped = !after_next.is_ascii_alphabetic() || (after_next == b'E' && at(i + 3) == b'D');
                        if !dropped {
                            out.push(b'K');
                        }
                    } else if makes_soft(next) && previous != b'G' {
                        out.push(b'J');
                    } else {
                        out.push(b'K');
                    }
                }
                b'H' if is_vowel(next) && !affects_h(previous) => out.push(b'H'),
                b'K' if previous != b'C' => out.push(b'K'),
                b'P' => out.push(if next == b'H' { b'F' } else { b'P' }),
                b'Q' => out.push(b'K'),
                b'S' => {
                    if next == b'I' && matches!(after_next, b'O' | b'A') {
                        out.push(SH);
                    } else if next == b'H' {
                        out.push(SH);
                        skip = 1;
                    } else {
                        out.push(b'S');
                    }
                }
                b'T' => {
                    if next == b'I' && matches!(after_next, b'O' | b'A') {
                        out.push(SH);
                    } else if next == b'H' {
                        out.push(TH);
                        skip = 1;
                    } else if !(next == b'C' && after_next == b'H') {
                        out.push(b'T');
                    }
                }
                b'V' => out.push(b'F'),
                b'W' | b'Y' if is_vowel(next) => out.push(letter),
                b'X' => out.extend_from_slice(b"KS"),
                b'Z' => out.push(b'S'),
                b'F' | b'J' | b'L' | b'M' | b'N' | b'R' => out.push(letter),
                _ => {}
            }
        }
        i += 1 + skip;
    }
    out
}
