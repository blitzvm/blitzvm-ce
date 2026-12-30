//! The `grapheme_` functions, which count in grapheme clusters.
//!
//! Ported from php-src `ext/intl/grapheme` (PHP 8.6).
//! Licence: Modified BSD License (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

use super::error::{fail, failed};
use super::argument_value;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::breaks::{count_code_points, Characters, Search, DONE};
use blitz_intl::collator::Collator;
use blitz_intl::{utf16, utf8, Status, ILLEGAL_ARGUMENT_ERROR};
use blitz_runtime::{Array, Value};
use std::ffi::CString;

pub(super) fn register(table: &mut Table) {
    table.add("grapheme_strlen", strlen);
    table.add("grapheme_strpos", |interp, args| position(interp, args, false, false));
    table.add("grapheme_stripos", |interp, args| position(interp, args, true, false));
    table.add("grapheme_strrpos", |interp, args| position(interp, args, false, true));
    table.add("grapheme_strripos", |interp, args| position(interp, args, true, true));
    table.add("grapheme_substr", substr);
    table.add("grapheme_strstr", |interp, args| strstr(interp, args, false));
    table.add("grapheme_stristr", |interp, args| strstr(interp, args, true));
    table.add("grapheme_extract", extract);
    table.add("grapheme_str_split", str_split);
    table.add("grapheme_levenshtein", levenshtein);
    table.add("grapheme_strrev", strrev);
}

/// Whether every character is a byte of its own: ASCII, and no CR before LF.
fn plain(text: &[u8]) -> bool {
    text.is_ascii() && !text.windows(2).any(|pair| pair == b"\r\n")
}

fn count(characters: &mut Characters) -> i64 {
    characters.first();
    std::iter::from_fn(|| Some(characters.next()).filter(|&at| at != DONE)).count() as i64
}

/// The unit position `offset` characters from the start, or from the end when
/// negative; `None` past the other end.
fn offset_of(characters: &mut Characters, mut offset: i64) -> Option<i32> {
    if offset == 0 {
        return Some(0);
    }
    let backwards = offset < 0;
    if backwards {
        characters.last();
    } else {
        characters.first();
    }
    let mut position = 0;
    while position != DONE && offset != 0 {
        position = if backwards { characters.previous() } else { characters.next() };
        if position != DONE {
            offset += if backwards { 1 } else { -1 };
        }
    }
    (offset == 0).then_some(position)
}

fn strlen(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    if plain(&text) {
        return Ok(Value::Int(text.len() as i64));
    }
    match utf16(&text).and_then(Characters::of_utf16) {
        Ok(mut characters) => Ok(Value::Int(count(&mut characters))),
        Err(code) => {
            fail(interp, args, None, code, "Error converting input string to UTF-16")?;
            Ok(Value::Null)
        }
    }
}

/// A locale name given as an argument, which may not hold a NUL.
fn locale(interp: &Interp, args: &Args, index: usize) -> Result<CString> {
    CString::new(args.str(index).to_vec()).map_err(|_| argument_value(interp, args, index, "must not contain any null bytes"))
}

/// What a search found: the number of the character, and the number of code
/// points before it.
struct Found {
    characters: i64,
    code_points: i32,
}

/// PHP's `grapheme_strpos_utf16`: `None` when nothing is found or after an
/// error.
#[allow(clippy::too_many_arguments)]
fn search(
    interp: &Interp,
    args: &Args,
    haystack: &[u8],
    needle: &[u8],
    offset: i64,
    ignore_case: bool,
    last: bool,
    locale: &CString,
) -> Result<Option<Found>> {
    if haystack.is_empty() && !needle.is_empty() {
        return Ok(None);
    }
    let error = |code: Status, message: &str| {
        fail(interp, args, None, code, message)?;
        Ok(None)
    };
    let haystack = match utf16(haystack) {
        Ok(haystack) => haystack,
        Err(code) => return error(code, "Error converting input string to UTF-16"),
    };
    let needle = match utf16(needle) {
        Ok(needle) => needle,
        Err(code) => return error(code, "Error converting needle string to UTF-16"),
    };
    let mut characters = match Characters::of_utf16(haystack) {
        Ok(characters) => characters,
        Err(code) => return error(code, "Failed to get iterator"),
    };
    let outside = || argument_value(interp, args, 2, "must be contained in argument #1 ($haystack)");
    let before = |characters: &mut Characters, position: i32| {
        let mut head = Characters::of_utf16(characters.units()[..position as usize].to_vec()).ok()?;
        Some(count(&mut head))
    };
    if needle.is_empty() {
        let at = offset_of(&mut characters, offset).ok_or_else(outside)?;
        let number = if last && offset >= 0 { Some(count(&mut characters)) } else { before(&mut characters, at) };
        return Ok(number.map(|characters| Found { characters, code_points: -1 }));
    }
    let mut search = match Search::new(needle, locale, &mut characters) {
        Ok(search) => search,
        Err(code) => return error(code, "Error creating search object"),
    };
    if ignore_case && let Err(code) = search.ignore_case() {
        return error(code, "Error setting collation strength");
    }
    let mut start = 0;
    if offset != 0 {
        start = offset_of(search.characters, offset).ok_or_else(outside)?;
        if let Err(code) = search.set_offset(if last { 0 } else { start }) {
            return error(code, "Invalid search offset");
        }
    }
    let found = if !last {
        search.next_match()
    } else if offset >= 0 {
        search.last_match().map(|at| if at < start { DONE } else { at })
    } else {
        // Searching backwards is broken in ICU, so forwards it is.
        let mut previous = DONE;
        loop {
            match search.next_match() {
                Ok(at) if at == DONE || at > start => break Ok(previous),
                Ok(at) => {
                    previous = at;
                    let next = search.characters.following(at);
                    if next == DONE {
                        break Ok(at);
                    }
                    if let Err(code) = search.set_offset(next) {
                        return error(code, "Invalid search offset");
                    }
                }
                Err(code) => break Err(code),
            }
        }
    };
    let at = match found {
        Ok(at) => at,
        Err(code) => return error(code, "Error looking up string"),
    };
    if at == DONE || !search.characters.is_boundary(at) {
        return Ok(None);
    }
    drop(search);
    let code_points = count_code_points(&characters.units()[..at as usize]);
    Ok(before(&mut characters, at).map(|characters| Found { characters, code_points }))
}

/// Where the last occurrence starts, as ext/standard looks for it.
fn last_occurrence(haystack: &[u8], needle: &[u8], offset: i64) -> Option<usize> {
    let length = haystack.len() as i64;
    let size = needle.len() as i64;
    let (first, end) = if offset >= 0 {
        (offset, length - size)
    } else {
        (0, if size > -offset { length - size } else { length + offset })
    };
    (first..=end.min(length - size)).rev().map(|at| at as usize).find(|&at| haystack[at..].starts_with(needle))
}

/// `grapheme_strpos` and its three relatives.
fn position(interp: &Interp, args: &mut Args, ignore_case: bool, last: bool) -> Result<Value> {
    let (haystack, needle, offset) = (args.str(0), args.str(1), args.int_or(2, 0));
    let locale = locale(interp, args, 3)?;
    let length = haystack.len() as i64;
    let too_far = if offset <= 0 { offset < 0 && offset < -length } else { offset > i64::from(i32::MAX) || offset > length };
    if too_far {
        return Err(argument_value(interp, args, 2, "must be contained in argument #1 ($haystack)"));
    }
    // Plain text is searched as bytes, which settles it unless the needle is
    // not plain and nothing was found.
    if plain(&haystack) && (ignore_case || last || offset >= 0) {
        let (text, sought) = if ignore_case {
            (haystack.to_ascii_lowercase(), needle.to_ascii_lowercase())
        } else {
            (haystack.to_vec(), needle.to_vec())
        };
        let found = if last {
            last_occurrence(&text, &sought, offset)
        } else {
            let from = if offset >= 0 { offset } else { length + offset } as usize;
            memchr(&text[from..], &sought).map(|at| from + at)
        };
        if let Some(at) = found {
            return Ok(Value::Int(at as i64));
        }
        if plain(&needle) {
            return Ok(Value::Bool(false));
        }
    }
    let found = search(interp, args, &haystack, &needle, offset, ignore_case, last, &locale)?;
    Ok(found.map_or(Value::Bool(false), |found| Value::Int(found.characters)))
}

fn memchr(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack.windows(needle.len()).position(|window| window == needle)
}

fn strstr(interp: &Interp, args: &mut Args, ignore_case: bool) -> Result<Value> {
    let (haystack, needle, before) = (args.str(0), args.str(1), args.bool(2));
    let locale = locale(interp, args, 3)?;
    let at = if !ignore_case && plain(&haystack) && plain(&needle) {
        let Some(at) = memchr(&haystack, &needle) else { return Ok(Value::Bool(false)) };
        at
    } else {
        let Some(found) = search(interp, args, &haystack, &needle, 0, ignore_case, false, &locale)? else {
            return Ok(Value::Bool(false));
        };
        // That many code points in; for an empty needle PHP counts none.
        let mut starts = (0..haystack.len()).filter(|&at| haystack[at] & 0xc0 != 0x80);
        match found.code_points {
            ..0 => 0,
            points => starts.nth(points as usize).unwrap_or(haystack.len()),
        }
    };
    Ok(Value::str(if before { &haystack[..at] } else { &haystack[at..] }))
}

fn substr(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (text, start) = (args.str(0), args.int(1));
    let size = text.len() as i64;
    let length = args.non_null(2).map_or(size, |v| blitz_runtime::convert::to_int(&v));
    locale(interp, args, 3)?;
    for (index, value) in [(1, start), (2, length)] {
        if i32::try_from(value).is_err() {
            return Err(argument_value(interp, args, index, "is too large"));
        }
    }
    if plain(&text) {
        let from = if start < 0 { (size + start).max(0) } else { start.min(size) };
        let take = if length < 0 { (size - from + length).max(0) } else { length.min(size - from) };
        return Ok(Value::str(&text[from as usize..(from + take) as usize]));
    }
    let empty = || Ok(Value::str(""));
    let mut characters = match utf16(&text).and_then(Characters::of_utf16) {
        Ok(characters) => characters,
        Err(code) => return failed(interp, args, None, code, "Error converting input string to UTF-16"),
    };
    let units = characters.units().len() as i32;
    // Moves `count` characters on from where the iterator is, or (negative)
    // back from the end.
    let walk = |characters: &mut Characters, mut count: i64| {
        let backwards = count < 0;
        if backwards {
            characters.last();
        }
        let mut position = 0;
        while count != 0 {
            position = if backwards { characters.previous() } else { characters.next() };
            if position == DONE {
                break;
            }
            count += if backwards { 1 } else { -1 };
        }
        (position, count)
    };
    let (mut from, left) = walk(&mut characters, start);
    if left > 0 {
        return empty();
    }
    if left < 0 {
        from = 0;
        characters.first();
    }
    let to = if length >= size {
        units
    } else if length == 0 {
        return empty();
    } else {
        let (to, left) = walk(&mut characters, length);
        match to {
            DONE if left < 0 => return empty(),
            DONE => units,
            to => to,
        }
    };
    if from > to || from == DONE {
        return empty();
    }
    match utf8(&characters.units()[from as usize..to as usize]) {
        Ok(part) => Ok(Value::str(part)),
        Err(code) => failed(interp, args, None, code, "Error converting output string to UTF-8"),
    }
}

/// The kinds of `grapheme_extract`: a count of characters, of bytes, or of code
/// points.
fn extract_end(characters: &mut Characters, kind: i64, size: i64, text: &[u8]) -> usize {
    let mut end = 0;
    let mut count = 0;
    let mut taken = 0;
    loop {
        if kind == 0 && taken == size {
            break;
        }
        let next = characters.next();
        if next == DONE {
            break;
        }
        match kind {
            0 => taken += 1,
            1 if i64::from(next) > size => break,
            1 => {}
            _ => {
                count += text[end..next as usize].iter().filter(|&&b| b & 0xc0 != 0x80).count() as i64;
                if count > size {
                    break;
                }
            }
        }
        end = next as usize;
    }
    end
}

fn extract(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (text, size, kind) = (args.str(0), args.int(1), args.int_or(2, 0));
    let mut start = args.int_or(3, 0);
    if start < 0 {
        start += text.len() as i64;
    }
    let next = (args.len() > 4).then(|| args.cell(4));
    let set_next = |at: usize| {
        if let Some(cell) = &next {
            let old = cell.replace(Value::Int(at as i64));
            drop(old);
        }
    };
    if let Some(cell) = &next {
        let old = cell.replace(Value::Int(start));
        drop(old);
    }
    if !(0..=2).contains(&kind) {
        let message = "must be one of GRAPHEME_EXTR_COUNT, GRAPHEME_EXTR_MAXBYTES, or GRAPHEME_EXTR_MAXCHARS";
        return Err(argument_value(interp, args, 2, message));
    }
    if start > i64::from(i32::MAX) || start < 0 || start as u64 >= text.len() as u64 {
        return failed(interp, args, None, ILLEGAL_ARGUMENT_ERROR, "start not contained in string");
    }
    if size < 0 {
        return Err(argument_value(interp, args, 1, "must be greater than or equal to 0"));
    }
    if size > i64::from(i32::MAX) {
        return Err(argument_value(interp, args, 1, "is too large"));
    }
    if size == 0 {
        return Ok(Value::str(""));
    }
    let mut start = start as usize;
    // A start inside a character moves on to the next one.
    while text[start] & 0xc0 == 0x80 {
        start += 1;
        if start >= text.len() {
            return failed(interp, args, None, ILLEGAL_ARGUMENT_ERROR, "grapheme_extract: invalid input string");
        }
    }
    let rest = &text[start..];
    let size_in_bytes = (size as usize).min(rest.len());
    if plain(&rest[..(size as usize + 1).min(rest.len())]) {
        set_next(start + size_in_bytes);
        return Ok(Value::str(&rest[..size_in_bytes]));
    }
    let mut characters = match Characters::of_utf8(rest) {
        Ok(characters) => characters,
        Err(code) => return failed(interp, args, None, code, "Error opening UTF-8 text"),
    };
    let end = extract_end(&mut characters, kind, size, rest);
    set_next(start + end);
    Ok(Value::str(&rest[..end]))
}

/// The byte positions at which the characters of a string end.
fn ends(text: &[u8]) -> std::result::Result<Vec<usize>, Status> {
    let mut characters = Characters::of_utf8(text)?;
    Ok(std::iter::from_fn(|| Some(characters.next()).filter(|&at| at != DONE)).map(|at| at as usize).collect())
}

fn str_split(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (text, length) = (args.str(0), args.int_or(1, 1));
    const MAX: i64 = (u32::MAX / 4) as i64;
    if length <= 0 || length > MAX {
        return Err(argument_value(interp, args, 1, &format!("must be greater than 0 and less than or equal to {MAX}")));
    }
    let ends = match ends(&text) {
        Ok(ends) => ends,
        Err(code) => return failed(interp, args, None, code, "Error opening UTF-8 text"),
    };
    let mut parts = Array::new();
    let mut from = 0;
    for chunk in ends.chunks(length as usize) {
        let to = chunk.last().copied().unwrap_or(from);
        parts.push(Value::str(&text[from..to]));
        from = to;
    }
    Ok(Value::array(parts))
}

fn strrev(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let ends = match ends(&text) {
        Ok(ends) => ends,
        Err(code) => return failed(interp, args, None, code, "Error opening UTF-8 text"),
    };
    let starts = std::iter::once(0).chain(ends.iter().copied());
    let parts: Vec<&[u8]> = starts.zip(&ends).map(|(from, &to)| &text[from..to]).collect();
    Ok(Value::str(parts.into_iter().rev().collect::<Vec<_>>().concat()))
}

fn levenshtein(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (mut first, mut second) = (args.str(0), args.str(1));
    let (insert, replace, delete) = (args.int_or(2, 1), args.int_or(3, 1), args.int_or(4, 1));
    let locale = locale(interp, args, 5)?;
    const MAX: i64 = (u32::MAX / 4) as i64;
    for (index, cost) in [(2, insert), (3, replace), (4, delete)] {
        if cost <= 0 || cost > MAX {
            let message = format!("must be greater than 0 and less than or equal to {MAX}");
            return Err(argument_value(interp, args, index, &message));
        }
    }
    // With equal costs the distance is symmetric: the shorter gives the rows.
    if first.len() < second.len() && insert == replace && replace == delete {
        std::mem::swap(&mut first, &mut second);
    }
    // PHP holds both texts in UTF-16 and two rows of distances.
    interp.check_allocation(2 * (first.len() + second.len()) + 16 * second.len())?;
    let split = |text: &[u8]| -> std::result::Result<Vec<Vec<u16>>, Status> {
        let mut characters = Characters::of_utf16(utf16(text)?)?;
        let mut parts = Vec::new();
        loop {
            let from = characters.current();
            let to = characters.next();
            if to == DONE {
                return Ok(parts);
            }
            parts.push(characters.units()[from as usize..to as usize].to_vec());
        }
    };
    let (first, second) = match split(&first).and_then(|first| Ok((first, split(&second)?))) {
        Ok(parts) => parts,
        Err(code) => return failed(interp, args, None, code, "Error converting input string to UTF-16"),
    };
    if first.is_empty() {
        return Ok(Value::Int(second.len() as i64 * insert));
    }
    if second.is_empty() {
        return Ok(Value::Int(first.len() as i64 * delete));
    }
    let collator = match Collator::open(&locale) {
        Ok(collator) => collator,
        Err(code) => return failed(interp, args, None, code, "Error on ucol_open"),
    };
    let mut row: Vec<i64> = (0..=second.len() as i64).map(|i| i * insert).collect();
    let mut next = row.clone();
    for a in &first {
        next[0] = row[0] + delete;
        for (i, b) in second.iter().enumerate() {
            let same = collator.compare(a, b).is_eq();
            let kept = if same { row[i] } else { row[i] + replace };
            next[i + 1] = kept.min(row[i + 1] + delete).min(next[i] + insert);
        }
        std::mem::swap(&mut row, &mut next);
    }
    Ok(Value::Int(row[second.len()]))
}
