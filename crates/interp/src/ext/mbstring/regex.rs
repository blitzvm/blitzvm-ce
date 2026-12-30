//! `mb_ereg` and the other regular expression functions, on Oniguruma.
//!
//! A port of php-src `ext/mbstring/php_mbregex.c`, by Tsukada Takuya and
//! others of The PHP Group and Contributors, Modified BSD License
//! (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

use super::encoding;
use super::{argument_error, codec, settings};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_onig::{Groups, Limits, Regex, Syntax, Text};
use blitz_runtime::{Array, Key, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// The encodings the functions take, the first name of each being its own.
/// mbstring has to know one too, which leaves ISO-8859-11 out.
const ENCODINGS: [(&[&str], blitz_onig::Encoding); 27] = {
    use blitz_onig::Encoding as E;
    [
        (&["EUC-JP", "EUCJP", "X-EUC-JP", "UJIS", "EUCJP-WIN"], E::EucJp),
        (&["UTF-8", "UTF8"], E::Utf8),
        (&["UTF-16", "UTF-16BE"], E::Utf16Be),
        (&["UTF-16LE"], E::Utf16Le),
        (&["UCS-4", "UTF-32", "UTF-32BE"], E::Utf32Be),
        (&["UCS-4LE", "UTF-32LE"], E::Utf32Le),
        (&["SJIS", "CP932", "MS932", "SHIFT_JIS", "SJIS-WIN", "WINDOWS-31J"], E::Sjis),
        (&["BIG5", "BIG-5", "BIGFIVE", "CN-BIG5", "BIG-FIVE"], E::Big5),
        (&["EUC-CN", "EUCCN", "EUC_CN", "GB-2312", "GB2312"], E::EucCn),
        (&["EUC-TW", "EUCTW", "EUC_TW"], E::EucTw),
        (&["EUC-KR", "EUCKR", "EUC_KR"], E::EucKr),
        (&["KOI8R", "KOI8-R", "KOI-8R"], E::Koi8R),
        (&["ISO-8859-1", "ISO8859-1"], E::Iso88591),
        (&["ISO-8859-2", "ISO8859-2"], E::Iso88592),
        (&["ISO-8859-3", "ISO8859-3"], E::Iso88593),
        (&["ISO-8859-4", "ISO8859-4"], E::Iso88594),
        (&["ISO-8859-5", "ISO8859-5"], E::Iso88595),
        (&["ISO-8859-6", "ISO8859-6"], E::Iso88596),
        (&["ISO-8859-7", "ISO8859-7"], E::Iso88597),
        (&["ISO-8859-8", "ISO8859-8"], E::Iso88598),
        (&["ISO-8859-9", "ISO8859-9"], E::Iso88599),
        (&["ISO-8859-10", "ISO8859-10"], E::Iso885910),
        (&["ISO-8859-13", "ISO8859-13"], E::Iso885913),
        (&["ISO-8859-14", "ISO8859-14"], E::Iso885914),
        (&["ISO-8859-15", "ISO8859-15"], E::Iso885915),
        (&["ISO-8859-16", "ISO8859-16"], E::Iso885916),
        (&["ASCII", "US-ASCII", "US_ASCII", "ISO646"], E::Ascii),
    ]
};

type Named = (&'static [&'static str], blitz_onig::Encoding);

fn find(name: &[u8]) -> Option<&'static Named> {
    ENCODINGS.iter().find(|(names, _)| names.iter().any(|n| name.eq_ignore_ascii_case(n.as_bytes())))
}

struct State {
    /// What `mb_regex_encoding` set; else the ini setting decides.
    encoding: Option<&'static Named>,
    options: u32,
    syntax: Syntax,
    /// What `mb_ereg_search_init` and the searches after it remember.
    subject: Option<Rc<Text>>,
    position: usize,
    /// With the text it was compiled from.
    pattern: Option<(Vec<u8>, Rc<Regex>)>,
    groups: Option<Groups>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            encoding: None,
            options: blitz_onig::MULTILINE | blitz_onig::SINGLELINE,
            syntax: Syntax::Ruby,
            subject: None,
            position: 0,
            pattern: None,
            groups: None,
        }
    }
}

type Shared = RefCell<State>;

fn current(interp: &Interp) -> &'static Named {
    if let Some(set) = interp.state::<Shared>().borrow().encoding {
        return set;
    }
    let name = settings::setting(interp, &["mbstring.internal_encoding", "internal_encoding", "default_charset"]);
    find(&name).unwrap_or(&ENCODINGS[1])
}

/// Whether the bytes are text in the current encoding. The East Asian ones,
/// which mbstring here cannot read, are left to the library.
fn valid(interp: &Interp, bytes: &[u8]) -> bool {
    encoding::find(current(interp).0[0].as_bytes()).is_none_or(|e| codec::is_valid(e, bytes))
}

fn limits(interp: &Interp) -> Limits {
    let limit = |name: &str| {
        let value = interp.ini.get(name)?;
        std::str::from_utf8(&value).ok()?.trim().parse::<u32>().ok()
    };
    Limits { stack: limit("mbstring.regex_stack_limit"), retry: limit("mbstring.regex_retry_limit") }
}

/// The pattern compiled for the current encoding; `None` after a warning.
fn compile(interp: &Interp, args: &Args, pattern: &[u8], options: u32, syntax: Syntax) -> Result<Option<Rc<Regex>>> {
    let (names, encoding) = *current(interp);
    let function = &args.function.name;
    if !valid(interp, pattern) {
        interp.warning(format!("{function}(): Pattern is not valid under {} encoding", names[0]))?;
        return Ok(None);
    }
    match Regex::new(pattern, options, encoding, syntax) {
        Ok(regex) => {
            forget_search_pattern(interp, pattern, &regex);
            Ok(Some(Rc::new(regex)))
        }
        Err(error) => {
            interp.warning(format!("{function}(): mbregex compile err: {}", error.0))?;
            Ok(None)
        }
    }
}

/// PHP keeps one compiled pattern per text: compiling the search's text with
/// other settings takes the search's pattern away.
fn forget_search_pattern(interp: &Interp, text: &[u8], new: &Regex) {
    let state = interp.state::<Shared>();
    let mut state = state.borrow_mut();
    if state.pattern.as_ref().is_some_and(|(of, regex)| of.as_slice() == text && !regex.is_like(new)) {
        state.pattern = None;
        state.groups = None;
    }
}

/// The options and syntax an option string names.
fn parse_options(interp: &Interp, letters: &[u8], mut options: u32) -> Result<(u32, Syntax)> {
    let mut syntax = Syntax::Ruby;
    for &letter in letters {
        match letter {
            b'i' => options |= blitz_onig::IGNORECASE,
            b'x' => options |= blitz_onig::EXTEND,
            b'm' => options |= blitz_onig::MULTILINE,
            b's' => options |= blitz_onig::SINGLELINE,
            b'p' => options |= blitz_onig::MULTILINE | blitz_onig::SINGLELINE,
            b'l' => options |= blitz_onig::FIND_LONGEST,
            b'n' => options |= blitz_onig::FIND_NOT_EMPTY,
            b'j' => syntax = Syntax::Java,
            b'u' => syntax = Syntax::GnuRegex,
            b'g' => syntax = Syntax::Grep,
            b'c' => syntax = Syntax::Emacs,
            b'r' => syntax = Syntax::Ruby,
            b'z' => syntax = Syntax::Perl,
            b'b' => syntax = Syntax::PosixBasic,
            b'd' => syntax = Syntax::PosixExtended,
            _ => {
                let mut message = b"Option \"".to_vec();
                message.push(letter);
                message.extend_from_slice(b"\" is not supported");
                return Err(interp.value_error(message));
            }
        }
    }
    Ok((options, syntax))
}

/// The options of the argument at `index`, else the ones set for the run.
/// `preset` is kept either way.
fn options_argument(interp: &Interp, args: &Args, index: usize, preset: u32) -> Result<(u32, Syntax)> {
    if args.non_null(index).is_some() {
        return parse_options(interp, &args.str(index), preset);
    }
    let state = interp.state::<Shared>();
    let state = state.borrow();
    Ok((preset | state.options, state.syntax))
}

fn option_string(options: u32, syntax: Syntax) -> String {
    let has = |flag| options & flag != 0;
    let mut letters = String::new();
    let mut add = |wanted: bool, letter: char| {
        if wanted {
            letters.push(letter);
        }
    };
    add(has(blitz_onig::IGNORECASE), 'i');
    add(has(blitz_onig::EXTEND), 'x');
    let (multiline, singleline) = (has(blitz_onig::MULTILINE), has(blitz_onig::SINGLELINE));
    add(multiline && singleline, 'p');
    add(multiline && !singleline, 'm');
    add(singleline && !multiline, 's');
    add(has(blitz_onig::FIND_LONGEST), 'l');
    add(has(blitz_onig::FIND_NOT_EMPTY), 'n');
    add(
        true,
        match syntax {
            Syntax::Java => 'j',
            Syntax::GnuRegex => 'u',
            Syntax::Grep => 'g',
            Syntax::Emacs => 'c',
            Syntax::Ruby => 'r',
            Syntax::Perl => 'z',
            Syntax::PosixBasic => 'b',
            Syntax::PosixExtended => 'd',
        },
    );
    letters
}

/// The text of a group, or `false` for one that matched nothing.
fn group_value(subject: &[u8], group: Option<(usize, usize)>, empty_is_text: bool) -> Value {
    match group {
        Some((from, to)) if from < to || empty_is_text => Value::str(&subject[from..to]),
        _ => Value::Bool(false),
    }
}

/// Adds an entry for each name the pattern gives a group.
fn add_named(array: &mut Array, regex: &Regex, subject: &[u8], groups: &Groups) {
    for name in regex.group_names() {
        let group = regex.named_group(&name, groups).and_then(|n| *groups.get(n)?);
        array.set(Key::from_bytes(&name), group_value(subject, group, false));
    }
}

/// The groups of a match by number and by name.
fn group_array(regex: &Regex, subject: &[u8], groups: &Groups, empty_is_text: bool) -> Array {
    let mut array = Array::new();
    for &group in groups {
        array.push(group_value(subject, group, empty_is_text));
    }
    add_named(&mut array, regex, subject, groups);
    array
}

fn ereg(interp: &Interp, args: &mut Args, extra: u32) -> Result<Value> {
    let pattern = args.str(0);
    if pattern.is_empty() {
        return Err(argument_error(interp, args, 0, "must not be empty"));
    }
    let matches = (args.len() > 2).then(|| args.cell(2));
    if let Some(cell) = &matches {
        drop(cell.replace(Value::array(Array::new())));
    }
    let subject = args.str(1);
    if !valid(interp, &subject) {
        return Ok(Value::Bool(false));
    }
    let (options, syntax) = options_argument(interp, args, usize::MAX, extra)?;
    let Some(regex) = compile(interp, args, &pattern, options, syntax)? else {
        return Ok(Value::Bool(false));
    };
    let subject = Text::new(&subject);
    let Ok(Some(groups)) = regex.search(&subject, 0, limits(interp)) else {
        return Ok(Value::Bool(false));
    };
    if let Some(cell) = &matches {
        let array = group_array(&regex, subject.as_bytes(), &groups, false);
        drop(cell.replace(Value::array(array)));
    }
    Ok(Value::Bool(true))
}

/// How many bytes the character starting here takes, as far as the first one
/// says.
fn character_length(encoding: blitz_onig::Encoding, rest: &[u8]) -> usize {
    use blitz_onig::Encoding as E;
    let Some(&first) = rest.first() else { return 1 };
    let length = match encoding {
        E::Utf8 => match first {
            0xC2..=0xDF => 2,
            0xE0..=0xEF => 3,
            0xF0..=0xF4 => 4,
            _ => 1,
        },
        E::Utf16Be => if (0xD8..=0xDB).contains(&first) { 4 } else { 2 },
        E::Utf16Le => if rest.get(1).is_some_and(|b| (0xD8..=0xDB).contains(b)) { 4 } else { 2 },
        E::Utf32Be | E::Utf32Le => 4,
        E::Sjis => if matches!(first, 0x81..=0x9F | 0xE0..=0xFC) { 2 } else { 1 },
        E::EucJp => match first {
            0x8F => 3,
            0x8E | 0xA1..=0xFE => 2,
            _ => 1,
        },
        E::Big5 | E::EucCn | E::EucTw | E::EucKr => if first >= 0x81 { 2 } else { 1 },
        _ => 1,
    };
    length.min(rest.len())
}

/// Appends the replacement, with `\1` and `\k<name>` standing for groups.
fn substitute(
    out: &mut Vec<u8>,
    replacement: &[u8],
    subject: &[u8],
    regex: &Regex,
    groups: &Groups,
    encoding: blitz_onig::Encoding,
) {
    let length = |at: usize| character_length(encoding, &replacement[at..]);
    let mut at = 0;
    while at < replacement.len() {
        let width = length(at);
        if width != 1 || replacement[at] != b'\\' {
            out.extend_from_slice(&replacement[at..at + width]);
            at += width;
            continue;
        }
        let backslash = at;
        at += 1;
        if at == replacement.len() || length(at) != 1 {
            out.extend_from_slice(&replacement[backslash..at]);
            continue;
        }
        let number = match replacement[at] {
            b'0' => {
                at += 1;
                Some(0)
            }
            digit @ b'1'..=b'9' if regex.numbered_groups_capture() => {
                at += 1;
                Some(usize::from(digit - b'0'))
            }
            b'1'..=b'9' => {
                at += 1;
                None
            }
            b'k' => named_reference(replacement, &mut at, regex, groups, &length),
            _ => None,
        };
        match number.and_then(|n| groups.get(n)) {
            Some(&Some((from, to))) => out.extend_from_slice(&subject[from..to]),
            Some(None) => {}
            None => out.extend_from_slice(&replacement[backslash..at]),
        }
    }
}

/// Reads `k<name>` or `k'name'` from `at`, which is left after it.
fn named_reference(
    replacement: &[u8],
    at: &mut usize,
    regex: &Regex,
    groups: &Groups,
    length: &dyn Fn(usize) -> usize,
) -> Option<usize> {
    let end = replacement.len();
    *at += 1;
    if *at == end {
        return None;
    }
    let close = match replacement[*at] {
        b'<' if length(*at) == 1 => b'>',
        b'\'' if length(*at) == 1 => b'\'',
        _ => {
            *at = (*at + length(*at)).min(end);
            return None;
        }
    };
    let name = *at + 1;
    let mut name_end = name;
    let mut digits = true;
    while name_end < end {
        let width = length(name_end);
        if width != 1 {
            name_end += width;
            digits = false;
            continue;
        }
        if replacement[name_end] == close {
            break;
        }
        digits &= replacement[name_end].is_ascii_digit();
        name_end += 1;
    }
    if name_end <= name || name_end >= end {
        *at = (name_end + 1).min(end);
        return None;
    }
    *at = name_end + 1;
    let name = &replacement[name..name_end];
    if !digits {
        return regex.named_group(name, groups);
    }
    if !regex.numbered_groups_capture() {
        return None;
    }
    std::str::from_utf8(name).ok()?.parse().ok()
}

enum Replacement {
    Template(Vec<u8>),
    Callback(Value),
}

fn replace(interp: &Interp, args: &mut Args, preset: u32, callback: bool) -> Result<Value> {
    let pattern = args.str(0);
    let replacement = if callback {
        Replacement::Callback(args.get(1))
    } else {
        Replacement::Template(args.str(1).to_vec())
    };
    let subject = args.str(2);
    if !valid(interp, &subject) {
        return Ok(Value::Null);
    }
    let (options, syntax) = options_argument(interp, args, 3, preset)?;
    let encoding = current(interp).1;
    let Some(regex) = compile(interp, args, &pattern, options, syntax)? else {
        return Ok(Value::Bool(false));
    };
    let subject = Text::new(&subject);
    let bytes = subject.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at <= bytes.len() {
        let groups = match regex.search(&subject, at, limits(interp)) {
            Ok(Some(groups)) => groups,
            Ok(None) => {
                out.extend_from_slice(&bytes[at..]);
                break;
            }
            Err(error) => {
                let function = &args.function.name;
                interp.warning(format!(
                    "{function}(): mbregex search failure in php_mbereg_replace_exec(): {}",
                    error.0
                ))?;
                return Ok(Value::Bool(false));
            }
        };
        let (from, to) = groups.first().copied().flatten().unwrap_or((at, at));
        out.extend_from_slice(&bytes[at.min(from)..from]);
        match &replacement {
            Replacement::Template(template) => {
                substitute(&mut out, template, bytes, &regex, &groups, encoding);
            }
            Replacement::Callback(callable) => {
                let mut array = Array::new();
                for &group in &groups {
                    let (from, to) = group.unwrap_or((0, 0));
                    array.push(Value::str(&bytes[from..to]));
                }
                add_named(&mut array, &regex, bytes, &groups);
                let result = interp.call_value(callable, vec![Value::array(array)])?;
                out.extend_from_slice(&interp.to_string(&result)?);
            }
        }
        if at < to {
            at = to;
        } else {
            out.extend(bytes.get(at));
            at += 1;
        }
    }
    Ok(Value::str(out))
}

fn split(interp: &Interp, args: &mut Args) -> Result<Value> {
    let pattern = args.str(0);
    let subject = args.str(1);
    // A limit of pieces; a negative one does not run out.
    let mut left = args.int_or(2, -1) as u64;
    // The limit counts the last piece too.
    left = left.saturating_sub(1);
    if !valid(interp, &subject) {
        return Ok(Value::Bool(false));
    }
    let (options, syntax) = options_argument(interp, args, usize::MAX, 0)?;
    let Some(regex) = compile(interp, args, &pattern, options, syntax)? else {
        return Ok(Value::Bool(false));
    };
    let subject = Text::new(&subject);
    let bytes = subject.as_bytes();
    let mut pieces = Array::new();
    let (mut chunk, mut at) = (0, 0);
    let mut failure = None;
    while left != 0 && at < bytes.len() {
        let groups = match regex.search(&subject, at, limits(interp)) {
            Ok(Some(groups)) => groups,
            Ok(None) => break,
            Err(error) => {
                failure = Some(error.0);
                break;
            }
        };
        let (from, to) = groups.first().copied().flatten().unwrap_or((at, at));
        if at >= to {
            at += 1;
        } else if from < bytes.len() && from >= chunk {
            pieces.push(Value::str(&bytes[chunk..from]));
            left -= 1;
            chunk = to;
            at = to;
        } else {
            // What PHP makes of an empty match at the very end.
            failure = Some(blitz_onig::describe(-2));
            break;
        }
    }
    if let Some(failure) = failure {
        let function = &args.function.name;
        interp.warning(format!("{function}(): mbregex search failure in mbsplit(): {failure}"))?;
        return Ok(Value::Bool(false));
    }
    pieces.push(Value::str(&bytes[chunk..]));
    Ok(Value::array(pieces))
}

fn ereg_match(interp: &Interp, args: &mut Args) -> Result<Value> {
    let pattern = args.str(0);
    let subject = args.str(1);
    let (options, syntax) = options_argument(interp, args, 2, 0)?;
    if !valid(interp, &subject) {
        return Ok(Value::Bool(false));
    }
    let Some(regex) = compile(interp, args, &pattern, options, syntax)? else {
        return Ok(Value::Bool(false));
    };
    let found = regex.match_at(&Text::new(&subject), 0, limits(interp));
    Ok(Value::Bool(matches!(found, Ok(Some(_)))))
}

fn search_init(interp: &Interp, args: &mut Args) -> Result<Value> {
    let subject = args.str(0);
    if args.non_null(1).is_some() && args.str(1).is_empty() {
        return Err(argument_error(interp, args, 1, "must not be empty"));
    }
    let (options, syntax) = options_argument(interp, args, 2, 0)?;
    let state = interp.state::<Shared>();
    if args.non_null(1).is_some() {
        let text = args.str(1);
        let pattern = compile(interp, args, &text, options, syntax)?;
        let found = pattern.is_some();
        state.borrow_mut().pattern = pattern.map(|regex| (text.to_vec(), regex));
        if !found {
            return Ok(Value::Bool(false));
        }
    }
    let good = valid(interp, &subject);
    let mut state = state.borrow_mut();
    state.position = if good { 0 } else { subject.len() };
    state.subject = Some(Rc::new(Text::new(&subject)));
    state.groups = None;
    Ok(Value::Bool(good))
}

/// What a search gives back.
#[derive(Clone, Copy)]
enum Found {
    Yes,
    Position,
    Groups,
}

fn search(interp: &Interp, args: &mut Args, wanted: Found) -> Result<Value> {
    let (options, syntax) = options_argument(interp, args, 1, 0)?;
    let state = interp.state::<Shared>();
    state.borrow_mut().groups = None;
    if args.non_null(0).is_some() {
        let text = args.str(0);
        let pattern = compile(interp, args, &text, options, syntax)?;
        let found = pattern.is_some();
        state.borrow_mut().pattern = pattern.map(|regex| (text.to_vec(), regex));
        if !found {
            return Ok(Value::Bool(false));
        }
    }
    let (pattern, subject, position) = {
        let state = state.borrow();
        (state.pattern.as_ref().map(|(_, regex)| Rc::clone(regex)), state.subject.clone(), state.position)
    };
    let Some(pattern) = pattern else {
        return Err(interp.error("No pattern was provided"));
    };
    let Some(subject) = subject else {
        return Err(interp.error("No string was provided"));
    };
    let groups = match pattern.search(&subject, position, limits(interp)) {
        Ok(Some(groups)) => groups,
        Ok(None) => {
            state.borrow_mut().position = subject.len();
            return Ok(Value::Bool(false));
        }
        Err(error) => {
            let function = &args.function.name;
            interp.warning(format!("{function}(): mbregex search failure in mbregex_search(): {}", error.0))?;
            return Ok(Value::Bool(false));
        }
    };
    let (from, to) = groups.first().copied().flatten().unwrap_or((position, position));
    let value = match wanted {
        Found::Yes => Value::Bool(true),
        Found::Position => {
            let mut array = Array::new();
            array.push(Value::Int(from as i64));
            array.push(Value::Int((to - from) as i64));
            Value::array(array)
        }
        Found::Groups => Value::array(group_array(&pattern, subject.as_bytes(), &groups, true)),
    };
    let mut state = state.borrow_mut();
    state.position = if position <= to { to } else { position + 1 };
    state.groups = Some(groups);
    Ok(value)
}

fn search_getregs(interp: &Interp, _: &mut Args) -> Result<Value> {
    let state = interp.state::<Shared>();
    let state = state.borrow();
    Ok(match (&state.groups, &state.subject, &state.pattern) {
        (Some(groups), Some(subject), Some((_, pattern))) => {
            Value::array(group_array(pattern, subject.as_bytes(), groups, true))
        }
        _ => Value::Bool(false),
    })
}

fn search_getpos(interp: &Interp, _: &mut Args) -> Result<Value> {
    Ok(Value::Int(interp.state::<Shared>().borrow().position as i64))
}

fn search_setpos(interp: &Interp, args: &mut Args) -> Result<Value> {
    let state = interp.state::<Shared>();
    let length = state.borrow().subject.as_ref().map(|s| s.len() as i64);
    let mut position = args.int(0);
    if position < 0 {
        position = position.saturating_add(length.unwrap_or(0));
    }
    if position < 0 || length.is_some_and(|length| position > length) {
        return Err(argument_error(interp, args, 0, "is out of range"));
    }
    state.borrow_mut().position = position as usize;
    Ok(Value::Bool(true))
}

fn regex_encoding(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.non_null(0).is_none() {
        return Ok(Value::str(current(interp).0[0]));
    }
    let name = args.str(0);
    let Some(found) = find(&name) else {
        return Err(super::invalid_encoding(interp, args, 0, &name));
    };
    interp.state::<Shared>().borrow_mut().encoding = Some(found);
    Ok(Value::Bool(true))
}

fn set_options(interp: &Interp, args: &mut Args) -> Result<Value> {
    let new = if args.non_null(0).is_some() {
        Some(parse_options(interp, &args.str(0), 0)?)
    } else {
        None
    };
    let state = interp.state::<Shared>();
    let mut state = state.borrow_mut();
    let previous = option_string(state.options, state.syntax);
    if let Some((options, syntax)) = new {
        state.options = options;
        state.syntax = syntax;
    }
    Ok(Value::str(previous))
}

pub fn register(table: &mut Table) {
    table.add("mb_ereg", |interp, args| ereg(interp, args, 0));
    table.add("mb_eregi", |interp, args| ereg(interp, args, blitz_onig::IGNORECASE));
    table.add("mb_ereg_replace", |interp, args| replace(interp, args, 0, false));
    table.add("mb_eregi_replace", |interp, args| replace(interp, args, blitz_onig::IGNORECASE, false));
    table.add("mb_ereg_replace_callback", |interp, args| replace(interp, args, 0, true));
    table.add("mb_split", split);
    table.add("mb_ereg_match", ereg_match);
    table.add("mb_ereg_search_init", search_init);
    table.add("mb_ereg_search", |interp, args| search(interp, args, Found::Yes));
    table.add("mb_ereg_search_pos", |interp, args| search(interp, args, Found::Position));
    table.add("mb_ereg_search_regs", |interp, args| search(interp, args, Found::Groups));
    table.add("mb_ereg_search_getregs", search_getregs);
    table.add("mb_ereg_search_getpos", search_getpos);
    table.add("mb_ereg_search_setpos", search_setpos);
    table.add("mb_regex_encoding", regex_encoding);
    table.add("mb_regex_set_options", set_options);
}
