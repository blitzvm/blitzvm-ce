//! What the scanners share: the rule engine, the errors and the reading of a
//! token.
//
// A close port of `parse_date.re` of timelib, Copyright (c) 2015-2023
// Derick Rethans and contributors, under the MIT License (see
// THIRD_PARTY_NOTICES.md).

use regex_automata::hybrid::dfa::{Cache, DFA};
use regex_automata::nfa::thompson;
use regex_automata::util::syntax;
use regex_automata::{Anchored, MatchKind};

/// One error or warning of a parse.
#[derive(Clone)]
pub struct Message {
    /// The byte position in the text; -1 for "too many".
    pub position: i64,
    /// The byte at that position, 0 for none.
    pub character: u8,
    pub text: &'static str,
}

#[derive(Clone, Default)]
pub struct Messages {
    pub errors: Vec<Message>,
    pub warnings: Vec<Message>,
    pub error_count: usize,
    pub warning_count: usize,
}

const MAX: usize = 16;

fn add(list: &mut Vec<Message>, count: &mut usize, message: Message, too_many: &'static str) {
    if *count == MAX {
        list.push(Message { position: -1, character: 0, text: too_many });
        *count += 1;
    } else if *count < MAX {
        list.push(message);
        *count += 1;
    }
}

impl Messages {
    pub fn error(&mut self, position: usize, character: u8, text: &'static str) {
        let message = Message { position: position as i64, character, text };
        let too_many = "There are more than 16 errors, which are not returned";
        add(&mut self.errors, &mut self.error_count, message, too_many);
    }

    pub fn warning(&mut self, position: usize, character: u8, text: &'static str) {
        let message = Message { position: position as i64, character, text };
        let too_many = "There are more than 16 warnings, which are not returned";
        add(&mut self.warnings, &mut self.warning_count, message, too_many);
    }

    pub fn is_empty(&self) -> bool {
        self.error_count == 0 && self.warning_count == 0
    }
}

/// A list of regular expressions tried at one place: the longest match wins,
/// and of equally long ones the first in the list, as in a re2c scanner.
pub struct Grammar {
    dfa: DFA,
}

impl Grammar {
    /// `definitions` are names that a later definition or a rule can use as
    /// `{name}`.
    pub fn new(definitions: &[(&str, &str)], rules: &[&str]) -> Grammar {
        let mut expanded: Vec<(&str, String)> = Vec::new();
        for (name, pattern) in definitions {
            let pattern = expand(pattern, &expanded);
            expanded.push((name, pattern));
        }
        let patterns: Vec<String> = rules.iter().map(|rule| expand(rule, &expanded)).collect();
        let dfa = DFA::builder()
            .configure(DFA::config().match_kind(MatchKind::All).cache_capacity(8 << 20))
            .syntax(syntax::Config::new().unicode(false).utf8(false))
            .thompson(thompson::Config::new().utf8(false))
            .build_many(&patterns)
            .expect("the date grammar is valid");
        Grammar { dfa }
    }

    pub fn cache(&self) -> Cache {
        self.dfa.create_cache()
    }

    /// The rule that matches at the start of `input` and the length it takes.
    pub fn longest(&self, cache: &mut Cache, input: &[u8]) -> Option<(usize, usize)> {
        let start = regex_automata::util::start::Config::new().anchored(Anchored::Yes);
        let mut state = self.dfa.start_state(cache, &start).ok()?;
        let mut best = None;
        let first = |cache: &Cache, state| {
            (0..self.dfa.match_len(cache, state)).map(|i| self.dfa.match_pattern(cache, state, i).as_usize()).min()
        };
        for (index, &byte) in input.iter().enumerate() {
            state = self.dfa.next_state(cache, state, byte).ok()?;
            // A match shows one byte late.
            if state.is_match() {
                best = first(cache, state).map(|rule| (rule, index));
            } else if state.is_dead() {
                return best;
            }
        }
        state = self.dfa.next_eoi_state(cache, state).ok()?;
        if state.is_match() {
            best = first(cache, state).map(|rule| (rule, input.len()));
        }
        best
    }
}

fn expand(pattern: &str, known: &[(&str, String)]) -> String {
    let mut out = pattern.to_string();
    for (name, value) in known.iter().rev() {
        out = out.replace(&format!("{{{name}}}"), &format!("(?:{value})"));
    }
    out
}

/// A place in a text. Past the end it reads as NUL.
#[derive(Clone, Copy)]
pub struct Cursor<'a> {
    pub text: &'a [u8],
    pub at: usize,
}

impl<'a> Cursor<'a> {
    pub fn new(text: &'a [u8]) -> Cursor<'a> {
        Cursor { text, at: 0 }
    }

    pub fn peek(&self) -> u8 {
        self.peek_at(0)
    }

    pub fn peek_at(&self, ahead: usize) -> u8 {
        self.text.get(self.at + ahead).copied().unwrap_or(0)
    }

    pub fn advance(&mut self) {
        self.at += 1;
    }

    pub fn rest(&self) -> &'a [u8] {
        self.text.get(self.at..).unwrap_or_default()
    }

    /// Takes bytes as long as they satisfy `wanted` (never past a NUL).
    pub fn take_while(&mut self, wanted: impl Fn(u8) -> bool) -> &'a [u8] {
        let start = self.at.min(self.text.len());
        while self.peek() != 0 && wanted(self.peek()) {
            self.at += 1;
        }
        self.text.get(start..self.at).unwrap_or_default()
    }

    fn skip_to(&mut self, wanted: impl Fn(u8) -> bool) -> bool {
        while !wanted(self.peek()) {
            if self.peek() == 0 {
                return false;
            }
            self.at += 1;
        }
        true
    }

    /// The next number of at most `max` digits, and how many it had.
    pub fn number_with_length(&mut self, max: usize) -> (i64, usize) {
        if !self.skip_to(|c| c.is_ascii_digit()) {
            return (super::UNSET, 0);
        }
        let mut value: i64 = 0;
        let mut length = 0;
        while self.peek().is_ascii_digit() && length < max {
            value = value.saturating_mul(10).saturating_add(i64::from(self.peek() - b'0'));
            self.at += 1;
            length += 1;
        }
        (value, length)
    }

    pub fn number(&mut self, max: usize) -> i64 {
        self.number_with_length(max).0
    }

    /// The next number with its signs.
    pub fn signed_number(&mut self, max: usize) -> Result<i64, &'static str> {
        const UNEXPECTED: &str = "Found unexpected data";
        if !self.skip_to(|c| c.is_ascii_digit() || c == b'+' || c == b'-') {
            return Err(UNEXPECTED);
        }
        let mut negative = false;
        while matches!(self.peek(), b'+' | b'-') {
            negative ^= self.peek() == b'-';
            self.at += 1;
        }
        if !self.skip_to(|c| c.is_ascii_digit()) {
            return Err(UNEXPECTED);
        }
        let mut value: i128 = 0;
        let mut length = 0;
        while self.peek().is_ascii_digit() && length < max {
            value = value.saturating_mul(10).saturating_add(i128::from(self.peek() - b'0'));
            self.at += 1;
            length += 1;
        }
        i64::try_from(if negative { -value } else { value }).map_err(|_| "Number out of range")
    }

    /// The microseconds of a fraction such as `.25`.
    pub fn fraction(&mut self) -> i64 {
        if !self.skip_to(|c| c.is_ascii_digit() || c == b'.' || c == b':') {
            return super::UNSET;
        }
        let token = self.take_while(|c| c.is_ascii_digit() || c == b'.' || c == b':');
        let digits: String = token[1..].iter().take_while(|c| c.is_ascii_digit()).map(|&c| c as char).collect();
        let value: f64 = digits.parse().unwrap_or(0.0);
        (value * 10f64.powi(7 - token.len() as i32)) as i64
    }

    /// Skips `st`, `nd`, `rd` or `th`.
    pub fn skip_day_suffix(&mut self) {
        let pair = [self.peek().to_ascii_lowercase(), self.peek_at(1).to_ascii_lowercase()];
        if matches!(&pair, b"nd" | b"rd" | b"st" | b"th") {
            self.at += 2;
        }
    }

    /// Spaces, tabs and the two kinds of no-break space.
    pub fn eat_spaces(&mut self) {
        loop {
            if matches!(self.peek(), b' ' | b'\t') {
                self.at += 1;
            } else if self.rest().starts_with("\u{202f}".as_bytes()) {
                self.at += 3;
            } else if self.rest().starts_with("\u{a0}".as_bytes()) {
                self.at += 2;
            } else {
                return;
            }
        }
    }

    pub fn word(&mut self) -> &'a [u8] {
        self.take_while(|c| c.is_ascii_alphabetic())
    }

    /// A month by name or Roman numeral; 0 for none.
    pub fn month(&mut self) -> i64 {
        self.take_while(|c| b" \t-./".contains(&c));
        self.month_word()
    }

    pub fn month_word(&mut self) -> i64 {
        month_number(&self.word().to_ascii_lowercase())
    }

    /// "a.m." and the like: what to add to the hour.
    pub fn meridian(&mut self, hour: i64) -> i64 {
        self.skip_to(|c| b"AaPp".contains(&c));
        let am = matches!(self.peek(), b'a' | b'A');
        self.at += 1;
        for wanted in [b'.', b'm', b'.'] {
            if self.peek().to_ascii_lowercase() == wanted {
                self.at += 1;
            }
        }
        shift(am, hour)
    }

    /// The strict form of the format parser; None if it is not one.
    pub fn meridian_checked(&mut self, hour: i64) -> Option<i64> {
        if !self.skip_to(|c| b"AaPp".contains(&c)) {
            return None;
        }
        let am = matches!(self.peek(), b'a' | b'A');
        self.at += 1;
        if self.peek() == b'.' {
            self.at += 1;
            if self.peek().to_ascii_lowercase() != b'm' || self.peek_at(1) != b'.' {
                return None;
            }
            self.at += 2;
        } else if self.peek().to_ascii_lowercase() == b'm' {
            self.at += 1;
        } else {
            return None;
        }
        Some(shift(am, hour))
    }
}

fn shift(am: bool, hour: i64) -> i64 {
    match (am, hour) {
        (true, 12) => -12,
        (false, 12) | (true, _) => 0,
        (false, _) => 12,
    }
}

const MONTHS: [&str; 12] = [
    "january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november",
    "december",
];
const ROMAN: [&str; 12] = ["i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x", "xi", "xii"];

fn month_number(word: &[u8]) -> i64 {
    if word == b"sept" {
        return 9;
    }
    let index = MONTHS.iter().position(|m| word == m.as_bytes() || word == &m.as_bytes()[..3]);
    let index = index.or_else(|| ROMAN.iter().position(|r| word == r.as_bytes()));
    index.map_or(0, |i| i as i64 + 1)
}

/// A unit of relative time.
#[derive(Clone, Copy)]
pub enum Unit {
    Microsecond(i64),
    Second,
    Minute,
    Hour,
    Day(i64),
    Month,
    Year,
    Weekday(i64),
    Weekdays,
}

fn unit(word: &str) -> Option<Unit> {
    Some(match word {
        "ms" | "msec" | "msecs" | "millisecond" | "milliseconds" => Unit::Microsecond(1000),
        "µs" | "usec" | "usecs" | "µsec" | "µsecs" | "microsecond" | "microseconds" => Unit::Microsecond(1),
        "sec" | "secs" | "second" | "seconds" => Unit::Second,
        "min" | "mins" | "minute" | "minutes" => Unit::Minute,
        "hour" | "hours" => Unit::Hour,
        "day" | "days" => Unit::Day(1),
        "week" | "weeks" => Unit::Day(7),
        "fortnight" | "fortnights" | "forthnight" | "forthnights" => Unit::Day(14),
        "month" | "months" => Unit::Month,
        "year" | "years" => Unit::Year,
        "mondays" | "monday" | "mon" => Unit::Weekday(1),
        "tuesdays" | "tuesday" | "tue" => Unit::Weekday(2),
        "wednesdays" | "wednesday" | "wed" => Unit::Weekday(3),
        "thursdays" | "thursday" | "thu" => Unit::Weekday(4),
        "fridays" | "friday" | "fri" => Unit::Weekday(5),
        "saturdays" | "saturday" | "sat" => Unit::Weekday(6),
        "sundays" | "sunday" | "sun" => Unit::Weekday(0),
        "weekday" | "weekdays" => Unit::Weekdays,
        _ => return None,
    })
}

impl Cursor<'_> {
    pub fn unit(&mut self) -> Option<Unit> {
        let word = self.take_while(|c| !b" ,\t;:/.-()".contains(&c));
        unit(&String::from_utf8_lossy(word).to_ascii_lowercase())
    }

    /// "next", "third", "last": the amount, and 1 for "this".
    pub fn relative_text(&mut self) -> (i64, i64) {
        self.take_while(|c| b" \t-/".contains(&c));
        const WORDS: [&str; 12] = [
            "next", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth", "tenth", "eleventh",
            "twelfth",
        ];
        match self.word().to_ascii_lowercase().as_slice() {
            b"first" => (1, 0),
            b"eight" => (8, 0),
            b"last" | b"previous" => (-1, 0),
            b"this" => (0, 1),
            word => (WORDS.iter().position(|w| w.as_bytes() == word).map_or(0, |i| i as i64 + 1), 0),
        }
    }
}
