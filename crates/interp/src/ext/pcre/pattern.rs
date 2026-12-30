//! Reading `/pattern/modifiers`, compiling it, and matching it over a
//! subject.
//!
//! Follows `ext/pcre/php_pcre.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::PregError;
use crate::control::Result;
use crate::interp::Interp;
use blitz_pcre2 as pcre2;
use blitz_runtime::Str;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

/// What pcre keeps for the request.
#[derive(Default)]
pub struct State {
    pub last_error: Cell<PregError>,
    /// Compiled patterns by their source with delimiters and modifiers.
    cache: RefCell<HashMap<Vec<u8>, Rc<Pattern>>>,
    context: RefCell<pcre2::MatchContext>,
    /// The last long subject found to be valid UTF-8. A weak handle no longer
    /// opens once the string is changed or freed (PHP flags the string,
    /// IS_STR_VALID_UTF8).
    valid_utf8: RefCell<Weak<Vec<u8>>>,
}

/// Shorter subjects are cheap to check again.
const REMEMBERED_SUBJECT: usize = 1024;

impl State {
    /// Whether `subject` is known to be valid and `offset` is not inside one
    /// of its characters.
    pub fn known_valid(&self, subject: &Str, offset: usize) -> bool {
        self.valid_utf8.borrow().upgrade().is_some_and(|known| Rc::ptr_eq(&known, subject))
            && subject.get(offset).is_none_or(|&b| b & 0xc0 != 0x80)
    }

    pub fn remember_valid(&self, subject: &Str) {
        if subject.len() >= REMEMBERED_SUBJECT {
            *self.valid_utf8.borrow_mut() = Rc::downgrade(subject);
        }
    }
}

pub struct Pattern {
    code: pcre2::Code,
    pub utf: bool,
    /// The name of each group that has one; group 0 is the whole match.
    pub names: Vec<Option<Str>>,
}

impl Pattern {
    /// The number of groups with the whole match.
    pub fn groups(&self) -> usize {
        self.names.len()
    }
}

const CACHE_SIZE: usize = 4096;

/// The compiled form of a pattern, or `None` after a warning.
pub fn compile(interp: &Interp, function: &str, source: &[u8]) -> Result<Option<Rc<Pattern>>> {
    let state = interp.state::<State>();
    if let Some(found) = state.cache.borrow().get(source) {
        return Ok(Some(found.clone()));
    }
    match parse_and_compile(source) {
        Ok((code, utf)) => {
            if interp.ini.get_bool("pcre.jit") {
                code.jit_compile();
            }
            let mut names = vec![None; code.capture_count() + 1];
            for (number, name) in code.names() {
                names[number] = Some(Rc::new(name));
            }
            let pattern = Rc::new(Pattern { code, utf, names });
            let mut cache = state.cache.borrow_mut();
            if cache.len() >= CACHE_SIZE {
                cache.clear();
            }
            cache.insert(source.to_vec(), pattern.clone());
            Ok(Some(pattern))
        }
        Err(message) => {
            let mut text = format!("{function}(): ").into_bytes();
            text.extend(message);
            state.last_error.set(PregError::Internal);
            interp.warning(text)?;
            Ok(None)
        }
    }
}

/// The compiled code and whether /u was given; the error is the warning.
fn parse_and_compile(source: &[u8]) -> std::result::Result<(pcre2::Code, bool), Vec<u8>> {
    let (body, modifiers) = split_delimiters(source)?;
    let mut options = 0;
    let mut extra = 0;
    for &modifier in modifiers {
        match modifier {
            b'i' => options |= pcre2::PCRE2_CASELESS,
            b'm' => options |= pcre2::PCRE2_MULTILINE,
            b'n' => options |= pcre2::PCRE2_NO_AUTO_CAPTURE,
            b's' => options |= pcre2::PCRE2_DOTALL,
            b'x' => options |= pcre2::PCRE2_EXTENDED,
            b'A' => options |= pcre2::PCRE2_ANCHORED,
            b'D' => options |= pcre2::PCRE2_DOLLAR_ENDONLY,
            b'r' => extra |= pcre2::PCRE2_EXTRA_CASELESS_RESTRICT,
            b'S' | b'X' => {}
            b'U' => options |= pcre2::PCRE2_UNGREEDY,
            b'u' => options |= pcre2::PCRE2_UTF | pcre2::PCRE2_UCP | pcre2::PCRE2_NEVER_BACKSLASH_C,
            b'J' => options |= pcre2::PCRE2_DUPNAMES,
            b' ' | b'\n' | b'\r' => {}
            0 => return Err(b"NUL byte is not a valid modifier".to_vec()),
            other => {
                let mut message = b"Unknown modifier '".to_vec();
                message.extend([other, b'\'']);
                return Err(message);
            }
        }
    }
    let code = pcre2::Code::compile(body, options, extra).map_err(|error| {
        // PHP words this one itself.
        let reason = if error.code == pcre2::PCRE2_ERROR_BACKSLASH_C_CALLER_DISABLED {
            "using \\C is incompatible with the 'u' modifier".to_string()
        } else {
            pcre2::error_message(error.code)
        };
        format!("Compilation failed: {reason} at offset {}", error.offset).into_bytes()
    })?;
    // `(*UTF)` in the pattern turns the mode on too, where `\C` would split
    // characters.
    let utf = code.options() & pcre2::PCRE2_UTF != 0;
    if utf && code.has_backslash_c() {
        return Err(b"Compilation failed: using \\C is incompatible with UTF-8 mode".to_vec());
    }
    Ok((code, utf))
}

/// The pattern between the delimiters, and the modifiers after them.
fn split_delimiters(source: &[u8]) -> std::result::Result<(&[u8], &[u8]), Vec<u8>> {
    let is_space = |b: &u8| matches!(b, b' ' | b'\t'..=b'\r');
    let Some(start) = source.iter().position(|b| !is_space(b)) else {
        return Err(b"Empty regular expression".to_vec());
    };
    let open = source[start];
    if open.is_ascii_alphanumeric() || open == b'\\' || open == 0 {
        return Err(b"Delimiter must not be alphanumeric, backslash, or NUL byte".to_vec());
    }
    let close = match open {
        b'(' => b')',
        b'[' => b']',
        b'{' => b'}',
        b'<' => b'>',
        other => other,
    };
    let body_start = start + 1;
    let mut position = body_start;
    let mut depth = 1;
    while position < source.len() {
        let b = source[position];
        if b == b'\\' && position + 1 < source.len() {
            position += 1;
        } else if b == close {
            depth -= 1;
            if depth == 0 || open == close {
                return Ok((&source[body_start..position], &source[position + 1..]));
            }
        } else if b == open {
            depth += 1;
        }
        position += 1;
    }
    let mut message = if open == close {
        b"No ending delimiter '".to_vec()
    } else {
        b"No ending matching delimiter '".to_vec()
    };
    message.push(close);
    message.extend_from_slice(b"' found");
    Err(message)
}

/// The matches of a pattern in a subject, one after the other. After an empty
/// match the next one may not be empty at the same place; failing that, the
/// search goes on one character further.
pub struct Search<'a> {
    pub pattern: Rc<Pattern>,
    pub subject: &'a [u8],
    data: pcre2::MatchData,
    /// Where the first search starts.
    offset: usize,
    started: bool,
    /// The subject needs no UTF-8 check.
    checked: bool,
}

impl<'a> Search<'a> {
    pub fn new(pattern: Rc<Pattern>, subject: &'a [u8], offset: usize) -> Search<'a> {
        let data = pattern.code.match_data();
        Search { pattern, subject, data, offset, started: false, checked: false }
    }

    pub fn skip_utf_check(&mut self) {
        self.checked = true;
    }

    /// Start and end of group `index` of the current match.
    pub fn pair(&self, index: usize) -> (usize, usize) {
        self.data.pair(index)
    }

    pub fn range(&self, index: usize) -> Option<(usize, usize)> {
        let (start, end) = self.data.pair(index);
        (start != pcre2::PCRE2_UNSET).then_some((start, end))
    }

    pub fn mark(&self) -> Option<&[u8]> {
        self.data.mark()
    }

    fn exec(&mut self, interp: &Interp, start: usize, options: u32) -> std::result::Result<Option<usize>, PregError> {
        let state = interp.state::<State>();
        let mut context = state.context.borrow_mut();
        let limit = |name: &str| interp.ini.get_int(name) as u32;
        context.set_limits(limit("pcre.backtrack_limit"), limit("pcre.recursion_limit"));
        context.use_jit_stack(interp.ini.get_bool("pcre.jit"));
        match self.pattern.code.exec(self.subject, start, options, &mut self.data, &mut context) {
            Ok(count) => Ok(Some(count)),
            Err(pcre2::PCRE2_ERROR_NOMATCH) => Ok(None),
            Err(code) => Err(PregError::from_code(code)),
        }
    }

    /// The next match: the number of pairs it sets, trailing unmatched groups
    /// left out.
    pub fn next(&mut self, interp: &Interp) -> std::result::Result<Option<usize>, PregError> {
        if !self.started {
            self.started = true;
            // The subject is checked for UTF-8 once.
            let options = if self.pattern.utf && !self.checked { 0 } else { pcre2::PCRE2_NO_UTF_CHECK };
            return self.exec(interp, self.offset, options);
        }
        let (match_start, mut start) = self.data.pair(0);
        if start == match_start {
            let options = pcre2::PCRE2_NO_UTF_CHECK | pcre2::PCRE2_NOTEMPTY_ATSTART | pcre2::PCRE2_ANCHORED;
            if let Some(count) = self.exec(interp, start, options)? {
                return Ok(Some(count));
            }
            if start >= self.subject.len() {
                return Ok(None);
            }
            start += self.character_length(start);
        }
        self.exec(interp, start, pcre2::PCRE2_NO_UTF_CHECK)
    }

    fn character_length(&self, at: usize) -> usize {
        if !self.pattern.utf {
            return 1;
        }
        1 + self.subject[at + 1..].iter().take_while(|&&b| b & 0xc0 == 0x80).count()
    }
}
