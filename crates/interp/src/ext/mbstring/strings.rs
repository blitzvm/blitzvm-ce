//! Length, parts, searching, width, trimming and padding, all counted in
//! characters.
//!
//! For `mb_strcut`: Follows `ext/mbstring/mbstring.c` of php-src 8.6, The PHP Group
//! and Contributors; BSD-3-Clause (`PHP_FUNCTION(mb_strcut)`).
//!
//! The other functions also follow `ext/mbstring/mbstring.c` (BSD-3-Clause):
//! `mb_strlen`, `mb_substr`, `mb_str_split`, `mb_find_strpos`,
//! `php_mb_strstr_variants`, `mb_substr_count`, `mb_strimwidth`,
//! `php_do_mb_trim`, `mb_str_pad`, `php_mb_ord` and `php_mb_chr`.

use super::case;
use super::case_tables::WIDE;
use super::code_page::{self, CodePage};
use super::codec::{decode, BAD};
use super::cut;
use super::encoding::{Encoding, Kind, Order};
use super::settings::encode_text;
use super::stateful::{self, Scheme};
use super::{argument_error, encoding_argument};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

pub fn register(table: &mut Table) {
    table.add("mb_strlen", mb_strlen);
    table.add("mb_substr", mb_substr);
    table.add("mb_str_split", mb_str_split);
    table.add("mb_strpos", mb_strpos);
    table.add("mb_stripos", mb_stripos);
    table.add("mb_strrpos", mb_strrpos);
    table.add("mb_strripos", mb_strripos);
    table.add("mb_strstr", mb_strstr);
    table.add("mb_stristr", mb_stristr);
    table.add("mb_strrchr", mb_strrchr);
    table.add("mb_strrichr", mb_strrichr);
    table.add("mb_substr_count", mb_substr_count);
    table.add("mb_strcut", mb_strcut);
    table.add("mb_strwidth", mb_strwidth);
    table.add("mb_strimwidth", mb_strimwidth);
    table.add("mb_trim", mb_trim);
    table.add("mb_ltrim", mb_ltrim);
    table.add("mb_rtrim", mb_rtrim);
    table.add("mb_str_pad", mb_str_pad);
    table.add("mb_ord", mb_ord);
    table.add("mb_chr", mb_chr);
}

/// A string argument as code points.
fn text(args: &Args, index: usize, encoding: &Encoding) -> Vec<u32> {
    decode(encoding, &args.str(index))
}

fn length(encoding: &Encoding, bytes: &[u8]) -> usize {
    match encoding.width() {
        Some(width) => bytes.len() / width,
        None => decode(encoding, bytes).len(),
    }
}

/// What `substr` asks of `length` items: where to start, which may be past the
/// end, and how many.
fn asked(length: usize, start: i64, count: Option<i64>) -> (usize, usize) {
    let total = length as i64;
    let start = if start < 0 { (total + start).max(0) } else { start };
    let count = match count {
        None => i64::MAX,
        Some(count) if count < 0 => (total - start).saturating_add(count).max(0),
        Some(count) => count,
    };
    (start as usize, count as usize)
}

/// `substr` on `length` items: where to start and end.
fn range(length: usize, start: i64, count: Option<i64>) -> (usize, usize) {
    let (start, count) = asked(length, start, count);
    let start = start.min(length);
    (start, start.saturating_add(count).min(length))
}

/// Characters of one width are cut out of the bytes; others are decoded and
/// encoded again.
fn substring(interp: &Interp, encoding: &Encoding, bytes: &[u8], start: i64, count: Option<i64>) -> Vec<u8> {
    match encoding.width() {
        Some(width) => {
            // A cut off last unit comes along if more are asked for than
            // there are whole ones.
            let (start, count) = asked(bytes.len() / width, start, count);
            let start = start.saturating_mul(width).min(bytes.len());
            let end = start.saturating_add(count.saturating_mul(width)).min(bytes.len());
            bytes[start..end].to_vec()
        }
        None => {
            let text = decode(encoding, bytes);
            let (start, end) = range(text.len(), start, count);
            encode_text(interp, encoding, &text[start..end])
        }
    }
}

fn mb_strlen(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 1)?;
    Ok(Value::Int(length(encoding, &args.str(0)) as i64))
}

fn mb_substr(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 3)?;
    let count = args.non_null(2).map(|_| args.int(2));
    for (index, value) in [(1, Some(args.int(1))), (2, count)] {
        if value == Some(i64::MIN) {
            let text = format!("must be between {} and {}", i64::MIN + 1, i64::MAX);
            return Err(argument_error(interp, args, index, text));
        }
    }
    Ok(Value::str(substring(interp, encoding, &args.str(0), args.int(1), count)))
}

fn mb_str_split(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 2)?;
    let bytes = args.str(0);
    let size = args.int_or(1, 1);
    if size <= 0 {
        return Err(argument_error(interp, args, 1, "must be greater than 0"));
    }
    if size > i64::from(i32::MAX / 4) {
        return Err(argument_error(interp, args, 1, "is too large"));
    }
    let size = size as usize;
    let parts: Vec<Vec<u8>> = if let Some(width) = encoding.width() {
        bytes.chunks(width * size).map(<[u8]>::to_vec).collect()
    } else if encoding.kind == Kind::Utf8 {
        split_utf8(&bytes, size)
    } else if let Kind::CodePage(page) = encoding.kind
        // A character of GB18030 takes more than its first byte to measure,
        // and PHP reads those and writes them again.
        && !matches!(page, CodePage::Gb18030 | CodePage::Gb18030Old)
    {
        code_page::split(page, &bytes, size)
    } else {
        decode(encoding, &bytes).chunks(size).map(|part| encode_text(interp, encoding, part)).collect()
    };
    Ok(Value::array(Array::from_values(parts.into_iter().map(Value::str))))
}

/// UTF-8 is split by the lengths the first bytes give, so that the bytes stay
/// as they are.
fn split_utf8(bytes: &[u8], size: usize) -> Vec<Vec<u8>> {
    let step = |b: u8| match b {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => 1,
    };
    let mut parts = Vec::new();
    let mut start = 0;
    while start < bytes.len() {
        let mut end = start;
        for _ in 0..size {
            if end < bytes.len() {
                end = (end + step(bytes[end])).min(bytes.len());
            }
        }
        parts.push(bytes[start..end].to_vec());
        start = end;
    }
    parts
}

/// What a search compares: the characters, folded for a caseless one.
fn comparable(args: &Args, index: usize, encoding: &Encoding, caseless: bool) -> Vec<u32> {
    let text = text(args, index, encoding);
    let text = text.into_iter().map(|c| if c == BAD { u32::from('?') } else { c });
    if caseless {
        text.map(case::fold_simple).collect()
    } else {
        text.collect()
    }
}

fn find(haystack: &[u32], needle: &[u32], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return (from <= haystack.len()).then_some(from);
    }
    haystack.get(from..)?.windows(needle.len()).position(|w| w == needle).map(|p| p + from)
}

/// The last match that starts at or before `last`.
fn find_last(haystack: &[u32], needle: &[u32], first: usize, last: usize) -> Option<usize> {
    let last = last.min(haystack.len().checked_sub(needle.len())?);
    (first..=last).rev().find(|&i| haystack[i..].starts_with(needle))
}

/// The position of the needle, searched from the offset on, forwards or
/// backwards.
fn position(interp: &Interp, args: &Args, reverse: bool, caseless: bool) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 3)?;
    // UTF-8 is searched byte by byte as it stands, valid or not.
    if !caseless && encoding.name.eq_ignore_ascii_case("UTF-8") {
        return utf8_position(interp, args, reverse);
    }
    let haystack = comparable(args, 0, encoding, caseless);
    let needle = comparable(args, 1, encoding, caseless);
    let offset = args.int(2);
    let total = haystack.len() as i64;
    if offset > total || offset < -total {
        return Err(argument_error(interp, args, 2, "must be contained in argument #1 ($haystack)"));
    }
    let from = if offset < 0 { (total + offset) as usize } else { offset as usize };
    let found = match reverse {
        false => find(&haystack, &needle, from),
        // A negative offset limits where a match may start.
        true if offset < 0 => find_last(&haystack, &needle, 0, from),
        true => find_last(&haystack, &needle, from, haystack.len()),
    };
    Ok(found.map_or(Value::Bool(false), |p| Value::Int(p as i64)))
}

/// `mb_find_strpos` on UTF-8.
fn utf8_position(interp: &Interp, args: &Args, reverse: bool) -> Result<Value> {
    let (haystack, needle) = (args.str(0), args.str(1));
    let offset = args.int(2);
    // A truncated last character may put the offset past the end.
    let Some(start) = utf8_pointer(&haystack, 0, offset).map(|at| at.min(haystack.len())) else {
        return Err(argument_error(interp, args, 2, "must be contained in argument #1 ($haystack)"));
    };
    let matches = |at: &usize| haystack[*at..].starts_with(&needle);
    let found = match reverse {
        _ if haystack.len() < needle.len() => None,
        false => (start..=haystack.len() - needle.len()).find(matches),
        true if offset >= 0 => (start..=haystack.len() - needle.len()).rev().find(matches),
        // A negative offset limits where a match may start.
        true => {
            let length = utf8_count(&needle) as i64;
            let end = utf8_pointer(&haystack, start, length).map_or(haystack.len(), |end| end.min(haystack.len()));
            end.checked_sub(needle.len()).and_then(|last| (0..=last).rev().find(matches))
        }
    };
    Ok(found.map_or(Value::Bool(false), |at| Value::Int(utf8_count(&haystack[..at]) as i64)))
}

fn utf8_count(text: &[u8]) -> usize {
    text.iter().filter(|&&byte| byte & 0xc0 != 0x80).count()
}

/// The byte `offset` characters after `from`, or before the end if negative.
fn utf8_pointer(text: &[u8], from: usize, offset: i64) -> Option<usize> {
    if offset < 0 {
        let mut at = text.len();
        for _ in 0..offset.unsigned_abs() {
            at = (from..at).rev().find(|&i| text[i] & 0xc0 != 0x80)?;
        }
        return Some(at);
    }
    let mut at = from;
    for _ in 0..offset {
        if at >= text.len() {
            return None;
        }
        at += match text[at] {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => 1,
        };
    }
    Some(at)
}

fn mb_strpos(interp: &Interp, args: &mut Args) -> Result<Value> {
    position(interp, args, false, false)
}

fn mb_stripos(interp: &Interp, args: &mut Args) -> Result<Value> {
    position(interp, args, false, true)
}

fn mb_strrpos(interp: &Interp, args: &mut Args) -> Result<Value> {
    position(interp, args, true, false)
}

fn mb_strripos(interp: &Interp, args: &mut Args) -> Result<Value> {
    position(interp, args, true, true)
}

/// The haystack from the match on, or the part before it.
fn part(interp: &Interp, args: &Args, reverse: bool, caseless: bool) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 3)?;
    let haystack = comparable(args, 0, encoding, caseless);
    let needle = comparable(args, 1, encoding, caseless);
    let found = if reverse { find_last(&haystack, &needle, 0, haystack.len()) } else { find(&haystack, &needle, 0) };
    let Some(found) = found else {
        return Ok(Value::Bool(false));
    };
    let (start, count) = if args.bool(2) { (0, Some(found as i64)) } else { (found as i64, None) };
    Ok(Value::str(substring(interp, encoding, &args.str(0), start, count)))
}

fn mb_strstr(interp: &Interp, args: &mut Args) -> Result<Value> {
    part(interp, args, false, false)
}

fn mb_stristr(interp: &Interp, args: &mut Args) -> Result<Value> {
    part(interp, args, false, true)
}

fn mb_strrchr(interp: &Interp, args: &mut Args) -> Result<Value> {
    part(interp, args, true, false)
}

fn mb_strrichr(interp: &Interp, args: &mut Args) -> Result<Value> {
    part(interp, args, true, true)
}

fn mb_substr_count(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.str(1).is_empty() {
        return Err(argument_error(interp, args, 1, "must not be empty"));
    }
    let encoding = encoding_argument(interp, args, 2)?;
    let haystack = comparable(args, 0, encoding, false);
    let needle = comparable(args, 1, encoding, false);
    interp.check_growth(haystack.len().max(needle.len()))?;
    // A needle of no characters, such as an escape sequence alone.
    if needle.is_empty() {
        return Err(argument_error(interp, args, 1, "must not be empty"));
    }
    let mut count = 0;
    let mut from = 0;
    while let Some(found) = find(&haystack, &needle, from) {
        count += 1;
        from = found + needle.len();
    }
    Ok(Value::Int(count))
}

/// The start of the character that holds the byte at `at`, for UTF-8 and the
/// code pages; other encodings have no characters to keep whole this way.
fn boundary(encoding: &Encoding, bytes: &[u8], mut at: usize) -> usize {
    match encoding.kind {
        Kind::CodePage(page) => code_page::boundary(page, bytes, at),
        Kind::Utf8 if at < bytes.len() => {
            while at > 0 && bytes[at] & 0xC0 == 0x80 {
                at -= 1;
            }
            at
        }
        _ => at.min(bytes.len()),
    }
}

/// `mb_strcut` in UTF-16: whole units, and no high surrogate at the end. A byte
/// order mark is left out where it tells the order.
fn cut_utf16(order: Order, bytes: &[u8], from: usize, length: usize) -> Vec<u8> {
    let length = length.min(bytes.len() - from) & !1;
    let mut start = from & !1;
    let mut little = order == Order::Little;
    if order == Order::Marked && matches!(bytes, [0xFF, 0xFE, ..] | [0xFE, 0xFF, ..]) {
        little = bytes[0] == 0xFF;
        start = start.max(2);
    }
    let mut end = (start + length).min(bytes.len() & !1);
    let high = usize::from(!little);
    if end > start && (0xD8..=0xDB).contains(&bytes[end - 2 + 1 - high]) {
        end -= 2;
    }
    bytes[start..end.max(start)].to_vec()
}

/// The bytes `mb_strcut` gives for a start within the bytes and a length.
fn cut_bytes(encoding: &Encoding, bytes: &[u8], from: usize, length: usize) -> Vec<u8> {
    let rest = bytes.len() - from;
    if let Some(width) = encoding.width() {
        let from = from - from % width;
        let length = length.min(bytes.len() - from);
        return bytes[from..from + length - length % width].to_vec();
    }
    match encoding.kind {
        Kind::Stateful(scheme) => return stateful::cut(scheme, bytes, from, length),
        Kind::Utf16(order) => return cut_utf16(order, bytes, from, length),
        _ => {}
    }
    if let Some(out) = cut::cut(encoding.kind, bytes, from, length.min(rest)) {
        return out;
    }
    // GB18030 counts the length from the start as it was given.
    let gb18030 = matches!(encoding.kind, Kind::CodePage(CodePage::Gb18030 | CodePage::Gb18030Old));
    let length = if gb18030 { length.min(rest) } else { length };
    let start = boundary(encoding, bytes, from);
    let end = match length >= bytes.len() - start {
        true => bytes.len(),
        false => boundary(encoding, bytes, start + length),
    };
    bytes[start..end].to_vec()
}

/// Like `substr` on bytes, without cutting a character in two.
fn mb_strcut(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 3)?;
    let bytes = args.str(0);
    let total = bytes.len() as i64;
    let mut from = args.int(1);
    let mut length = match args.non_null(2) {
        Some(_) => args.int(2),
        None => total,
    };
    if from < 0 {
        from = (total + from).max(0);
    }
    if length < 0 {
        length = (total - from).saturating_add(length).max(0);
    }
    if from > total || length == 0 {
        return Ok(Value::str(Vec::new()));
    }
    Ok(Value::str(cut_bytes(encoding, &bytes, from as usize, length as usize)))
}

fn width(code: u32) -> usize {
    let wide = WIDE
        .binary_search_by(|&(first, last)| {
            if last < code {
                std::cmp::Ordering::Less
            } else if first > code {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok();
    if wide {
        2
    } else {
        1
    }
}

fn text_width(text: &[u32]) -> usize {
    text.iter().map(|&c| width(c)).sum()
}

fn mb_strwidth(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 1)?;
    Ok(Value::Int(text_width(&text(args, 0, encoding)) as i64))
}

fn mb_strimwidth(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 4)?;
    let text_ = text(args, 0, encoding);
    let marker = text(args, 3, encoding);
    let from = args.int(1);
    let total = text_.len() as i64;
    if from > total || from < -total {
        return Err(argument_error(interp, args, 1, "is out of range"));
    }
    let from = if from < 0 { total + from } else { from } as usize;
    let rest = &text_[from..];
    let mut limit = args.int(2);
    if limit < 0 {
        interp.deprecated("mb_strimwidth(): passing a negative integer to argument #3 ($width) is deprecated")?;
        limit += text_width(rest) as i64;
        if limit < 0 {
            return Err(argument_error(interp, args, 2, "is out of range"));
        }
    }
    let limit = limit as usize;
    if text_width(rest) <= limit {
        return Ok(Value::str(encode_text(interp, encoding, rest)));
    }
    let room = limit.saturating_sub(text_width(&marker));
    let mut used = 0;
    let kept: Vec<u32> = rest
        .iter()
        .copied()
        .take_while(|&c| {
            used += width(c);
            used <= room
        })
        .collect();
    // The marker is put behind as it was given, well formed or not.
    let mut out = encode_text(interp, encoding, &kept);
    out.extend_from_slice(&args.str(3));
    Ok(Value::str(out))
}

/// What `mb_trim` takes away when no characters are named.
const BLANKS: [u32; 27] = [
    0x20, 0x0C, 0x0A, 0x0D, 0x09, 0x0B, 0x00, 0xA0, 0x1680, 0x2000, 0x2001, 0x2002, 0x2003, 0x2004, 0x2005, 0x2006,
    0x2007, 0x2008, 0x2009, 0x200A, 0x2028, 0x2029, 0x202F, 0x205F, 0x3000, 0x85, 0x180E,
];

fn trim(interp: &Interp, args: &Args, left: bool, right: bool) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 2)?;
    let text_ = text(args, 0, encoding);
    let characters = match args.non_null(1) {
        Some(_) => text(args, 1, encoding),
        None => BLANKS.to_vec(),
    };
    let mut kept = &text_[..];
    while left && kept.first().is_some_and(|c| characters.contains(c)) {
        kept = &kept[1..];
    }
    while right && kept.last().is_some_and(|c| characters.contains(c)) {
        kept = &kept[..kept.len() - 1];
    }
    if kept.len() == text_.len() {
        return Ok(Value::String(args.str(0)));
    }
    Ok(Value::str(encode_text(interp, encoding, kept)))
}

fn mb_trim(interp: &Interp, args: &mut Args) -> Result<Value> {
    trim(interp, args, true, true)
}

fn mb_ltrim(interp: &Interp, args: &mut Args) -> Result<Value> {
    trim(interp, args, true, false)
}

fn mb_rtrim(interp: &Interp, args: &mut Args) -> Result<Value> {
    trim(interp, args, false, true)
}

fn mb_str_pad(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 4)?;
    let input = args.str(0);
    let target = args.int(1);
    let pad = match args.non_null(2) {
        Some(_) => text(args, 2, encoding),
        None => vec![u32::from(' ')],
    };
    let kind = args.int_or(3, 1);
    let have = length(encoding, &input) as i64;
    // A pad of too few bytes for one character is empty too.
    if pad.is_empty() || (args.non_null(2).is_some() && length(encoding, &args.str(2)) == 0) {
        return Err(argument_error(interp, args, 2, "must not be empty"));
    }
    if !(0..=2).contains(&kind) {
        return Err(argument_error(interp, args, 3, "must be STR_PAD_LEFT, STR_PAD_RIGHT, or STR_PAD_BOTH"));
    }
    if target <= have {
        return Ok(Value::String(input));
    }
    let missing = usize::try_from(target - have).unwrap_or(0);
    interp.check_allocation(missing)?;
    let left = match kind {
        0 => missing,
        1 => 0,
        _ => missing / 2,
    };
    let padding = |count: usize| {
        let characters: Vec<u32> = pad.iter().copied().cycle().take(count).collect();
        encode_text(interp, encoding, &characters)
    };
    let mut out = padding(left);
    out.extend_from_slice(&input);
    out.extend(padding(missing - left));
    Ok(Value::str(out))
}

fn mb_ord(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 1)?;
    let bytes = args.str(0);
    if bytes.is_empty() {
        return Err(argument_error(interp, args, 0, "must not be empty"));
    }
    supports_code_points(interp, encoding)?;
    Ok(match decode(encoding, &bytes).first() {
        Some(&code) if code != BAD => Value::Int(code.into()),
        _ => Value::Bool(false),
    })
}

fn mb_chr(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 1)?;
    supports_code_points(interp, encoding)?;
    let code = u32::try_from(args.int(0)).ok().and_then(char::from_u32);
    let Some(code) = code.map(u32::from) else {
        return Ok(Value::Bool(false));
    };
    let mut illegal = 0;
    let bytes = super::codec::encode(encoding, &[code], super::codec::Substitute::Nothing, &mut illegal);
    Ok(if illegal == 0 { Value::str(bytes) } else { Value::Bool(false) })
}

fn supports_code_points(interp: &Interp, encoding: &Encoding) -> Result<()> {
    let unsupported =
        matches!(encoding.kind, Kind::HtmlEntities | Kind::Utf7 | Kind::Utf7Imap | Kind::Stateful(Scheme::Iso2022Jp));
    if encoding.is_transfer() || unsupported {
        let function = super::function_name(interp);
        return Err(interp.value_error(format!("{function}() does not support the \"{}\" encoding", encoding.name)));
    }
    Ok(())
}
