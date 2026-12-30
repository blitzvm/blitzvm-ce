//! Guessing the encoding of strings, as `mb_guess_encoding` of
//! `ext/mbstring/mbstring.c` in php-src does (Copyright The PHP Group and
//! Contributors), Modified BSD License (BSD-3-Clause). The list of common
//! code points, `common_codepoints.txt`, is taken from the same folder.

use super::codec::{decode, is_valid, BAD};
use super::encoding::{self, Encoding, Kind};
use super::settings::{detect_order, encoding_list};
use super::argument_error;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

const COMMON: &str = include_str!("common_codepoints.txt");

struct Common(Vec<(u32, u32)>);

impl Default for Common {
    fn default() -> Common {
        let hex = |field: &str| u32::from_str_radix(field.trim_start_matches("0x"), 16).ok();
        let ranges = COMMON.lines().filter_map(|line| {
            let mut fields = line.split('#').next()?.split_whitespace();
            Some((hex(fields.next()?)?, hex(fields.next()?)?))
        });
        let mut ranges: Vec<(u32, u32)> = ranges.collect();
        ranges.sort_unstable();
        Common(ranges)
    }
}

impl Common {
    /// How unlikely this character makes the guess.
    fn demerits(&self, code: u32) -> u64 {
        if code > 0xFFFF {
            return 40;
        }
        if (0x21..=0x2F).contains(&code) {
            return 6;
        }
        let after = self.0.partition_point(|&(first, _)| first <= code);
        if after > 0 && code <= self.0[after - 1].1 { 1 } else { 30 }
    }
}

/// The candidate that reads the strings most plausibly. With `strict` they
/// must be well formed in it.
pub fn guess(
    interp: &Interp,
    strings: &[&[u8]],
    candidates: &[&'static Encoding],
    strict: bool,
) -> Option<&'static Encoding> {
    let candidates: Vec<_> = candidates
        .iter()
        .copied()
        .filter(|e| !e.is_transfer() && !matches!(e.kind, Kind::HtmlEntities | Kind::SevenBit | Kind::EightBit))
        .collect();
    if candidates.len() < 2 {
        let only = candidates.first().copied()?;
        return (!strict || strings.iter().all(|s| is_valid(only, s))).then_some(only);
    }
    let order_matters = candidates.len() < encoding::ALL.len() - 7;
    let common = interp.state::<Common>();
    let mut best: Option<(f64, &'static Encoding)> = None;
    'candidates: for (position, &candidate) in candidates.iter().enumerate() {
        let mut demerits = 0;
        // These have a check of their own, stricter than their conversion.
        if matches!(candidate.kind, Kind::Utf8 | Kind::Utf7 | Kind::Utf7Imap) {
            for &string in strings {
                if !is_valid(candidate, string) {
                    if strict {
                        continue 'candidates;
                    }
                    demerits += 500;
                }
            }
        }
        for &string in strings {
            let mark: &[u8] = match candidate.name {
                "UTF-8" => b"\xEF\xBB\xBF",
                "UTF-16BE" => b"\xFE\xFF",
                "UTF-16LE" => b"\xFF\xFE",
                _ => b"",
            };
            let string = string.strip_prefix(mark).unwrap_or(string);
            for code in decode(candidate, string) {
                if code == BAD {
                    if strict {
                        continue 'candidates;
                    }
                    demerits += 1000;
                } else {
                    demerits += common.demerits(code);
                }
            }
        }
        let weight = if order_matters { 1.0 + 0.3 * position as f64 / candidates.len() as f64 } else { 1.0 };
        let demerits = demerits as f64 * weight;
        if best.is_none_or(|(fewest, _)| demerits < fewest) {
            best = Some((demerits, candidate));
        }
    }
    best.map(|(_, encoding)| encoding)
}

pub fn register(table: &mut Table) {
    table.add("mb_detect_encoding", mb_detect_encoding);
}

fn mb_detect_encoding(interp: &Interp, args: &mut Args) -> Result<Value> {
    let candidates = match args.non_null(1) {
        Some(value) => encoding_list(interp, args, 1, &value)?,
        None => detect_order(interp),
    };
    if candidates.is_empty() {
        return Err(argument_error(interp, args, 1, "must specify at least one encoding"));
    }
    let strict = if args.len() > 2 {
        args.bool(2)
    } else {
        interp.ini.get("mbstring.strict_detection").is_some_and(|v| v != b"0" && !v.is_empty())
    };
    let found = guess(interp, &[&args.str(0)], &candidates, strict);
    Ok(found.map_or(Value::Bool(false), |e| Value::str(e.name)))
}
