//! `parse_ini_string` and `parse_ini_file`: a port by hand of the scanner and
//! grammar in `Zend/zend_ini_scanner.l` and `Zend/zend_ini_parser.y` of
//! php-src (see THIRD_PARTY_NOTICES).

use super::file::{environment_value, read_file};
use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_runtime::numeric::{self, Number};
use blitz_runtime::{Array, Key, Value};

pub fn register(table: &mut Table) {
    table.add("parse_ini_string", parse_ini_string);
    table.add("parse_ini_file", parse_ini_file);
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Normal,
    Raw,
    Typed,
}

/// Where in a line the scanner is, which decides what a token is.
#[derive(Clone, Copy, PartialEq)]
enum State {
    Section,
    Offset,
    Value,
    Fallback,
}

#[derive(Clone, Copy, PartialEq)]
enum Word {
    Constant,
    Number,
    Text,
}

enum Token {
    /// The end of the line, or a comment before it.
    End,
    Operator(u8),
    /// Characters of the value.
    Word(Word, Vec<u8>),
    Quote,
    DollarCurly,
    /// The `]` or `}` that ends the state.
    Close(u8),
    /// `true`, `false` or `null` in one of their spellings.
    Keyword(&'static str),
}

impl Token {
    /// The token as the error message names it.
    fn name(&self) -> String {
        match self {
            Token::End => "END_OF_LINE".to_string(),
            Token::Operator(c) | Token::Close(c) => format!("'{}'", *c as char),
            Token::Word(Word::Constant, _) => "TC_CONSTANT".to_string(),
            Token::Word(Word::Number, _) => "TC_NUMBER".to_string(),
            Token::Word(Word::Text, _) => "TC_STRING".to_string(),
            Token::Quote => "'\"'".to_string(),
            Token::DollarCurly => "TC_DOLLAR_CURLY".to_string(),
            Token::Keyword(name) => name.to_string(),
        }
    }
}

enum Stop {
    /// What was found where it may not be.
    Syntax(String),
    Unwind(Unwind),
}

impl From<Unwind> for Stop {
    fn from(unwind: Unwind) -> Stop {
        Stop::Unwind(unwind)
    }
}

type Parsed<T> = std::result::Result<T, Stop>;

/// A value as far as it is read; `number` if it began with a number.
struct Term {
    value: Value,
    number: bool,
}

/// What may not be part of the name of a setting.
const NOT_IN_LABEL: &[u8] = b"=\n\r\t;&|^$~(){}!\"[]\0";

struct Parser<'a> {
    interp: &'a Interp,
    text: &'a [u8],
    at: usize,
    line: u32,
    mode: Mode,
    sections: bool,
    result: Array,
    /// The section entries go into.
    section: Option<(Key, Array)>,
    /// The value was ended by a comment that no newline ends.
    cut_off: bool,
}

fn blank(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

fn trim(mut text: &[u8]) -> &[u8] {
    while let [b' ' | b'\t' | b'\n' | b'\r', rest @ ..] = text {
        text = rest;
    }
    while let [rest @ .., b' ' | b'\t' | b'\n' | b'\r'] = text {
        text = rest;
    }
    text
}

fn keyword(word: &[u8]) -> Option<&'static str> {
    match word.to_ascii_lowercase().as_slice() {
        b"true" | b"on" | b"yes" => Some("BOOL_TRUE"),
        b"false" | b"off" | b"no" | b"none" => Some("BOOL_FALSE"),
        b"null" => Some("NULL_NULL"),
        _ => None,
    }
}

fn number_word(word: &[u8]) -> bool {
    let digits = |part: &[u8]| part.iter().all(u8::is_ascii_digit);
    match word.iter().position(|&b| b == b'.') {
        Some(dot) => word.len() > 1 && digits(&word[..dot]) && digits(&word[dot + 1..]),
        None => {
            let unsigned = word.strip_prefix(b"-").unwrap_or(word);
            !unsigned.is_empty() && digits(unsigned)
        }
    }
}

fn kind_of(word: &[u8]) -> Word {
    let name = word.first().is_some_and(|&b| b.is_ascii_alphabetic() || b == b'_')
        && word.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'_');
    if name {
        Word::Constant
    } else if number_word(word) {
        Word::Number
    } else {
        Word::Text
    }
}

/// The backslash escapes of a double quoted string.
fn unescape(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut bytes = text.iter();
    while let Some(&b) = bytes.next() {
        if b != b'\\' {
            out.push(b);
            continue;
        }
        match bytes.next() {
            Some(&escaped @ (b'"' | b'\\' | b'$')) => out.push(escaped),
            Some(&other) => out.extend_from_slice(&[b'\\', other]),
            None => out.push(b'\\'),
        }
    }
    out
}

impl Parser<'_> {
    fn peek(&self, ahead: usize) -> u8 {
        self.text.get(self.at + ahead).copied().unwrap_or(0)
    }

    fn done(&self) -> bool {
        self.at >= self.text.len()
    }

    fn blanks(&self, from: usize) -> usize {
        self.text[from.min(self.text.len())..].iter().take_while(|&&b| blank(b)).count()
    }

    fn skip_blanks(&mut self) {
        self.at += self.blanks(self.at);
    }

    /// Passes a newline, if one is next.
    fn newline(&mut self) -> bool {
        let length = match (self.peek(0), self.peek(1)) {
            (b'\r', b'\n') => 2,
            (b'\n' | b'\r', _) => 1,
            _ => return false,
        };
        self.at += length;
        self.line += 1;
        true
    }

    /// Passes the rest of a comment and its newline.
    fn comment(&mut self) {
        while !self.done() && !matches!(self.peek(0), b'\n' | b'\r') {
            self.at += 1;
        }
        self.newline();
    }

    /// How many bytes at the position belong to a word in this state.
    fn word_length(&self, state: State) -> usize {
        let excluded: &[u8] = match state {
            State::Value => b"= \t\n\r;&|^~()!\"'\0",
            State::Fallback => b"\n\r;\"'}\\\0",
            State::Section | State::Offset => b"\n\r;\"']\\\0",
        };
        let mut at = self.at;
        while let Some(&b) = self.text.get(at) {
            let next = self.text.get(at + 1).copied();
            if b == b'$' {
                match next {
                    Some(b'{') | None => break,
                    Some(b'\\') if at + 2 < self.text.len() => at += 3,
                    Some(_) => at += 2,
                }
            } else if b == b'\\' && state != State::Value && next.is_some() {
                at += 2;
            } else if excluded.contains(&b) {
                break;
            } else {
                at += 1;
            }
        }
        at - self.at
    }

    fn token(&mut self, state: State) -> Parsed<Token> {
        let spaces = self.blanks(self.at);
        let after = self.peek(spaces);
        if self.done() {
            return Ok(Token::End);
        }
        if after == b'"' {
            self.at += spaces + 1;
            return Ok(Token::Quote);
        }
        match state {
            State::Value if matches!(after, b'\n' | b'\r' | b';') => {
                self.at += spaces;
                if self.peek(0) == b';' {
                    self.cut_off = !self.text[self.at..].iter().any(|&b| matches!(b, b'\n' | b'\r'));
                    self.comment();
                } else {
                    self.newline();
                }
                return Ok(Token::End);
            }
            State::Offset if after == b']' => {
                self.at += spaces + 1;
                return Ok(Token::Close(b']'));
            }
            _ => {}
        }
        let first = self.peek(0);
        if first == b'$' && self.peek(1) == b'{' {
            self.at += 2;
            return Ok(Token::DollarCurly);
        }
        match (state, first) {
            (State::Value, b'=') => return Ok(Token::End),
            (State::Value, b'&' | b'|' | b'^' | b'~' | b'(' | b')' | b'!') => {
                self.at += 1;
                self.skip_blanks();
                return Ok(Token::Operator(first));
            }
            (State::Section, b']') => {
                self.at += 1;
                self.skip_blanks();
                self.newline();
                return Ok(Token::Close(b']'));
            }
            (State::Fallback, b'}') => {
                self.at += 1;
                return Ok(Token::Close(b'}'));
            }
            (_, b'\'') => {
                let rest = &self.text[self.at + 1..];
                if let Some(length) = rest.iter().position(|&b| b == b'\'').filter(|&n| n > 0) {
                    let word = rest[..length].to_vec();
                    self.at += length + 2;
                    return Ok(Token::Word(Word::Text, word));
                }
                // A quote that nothing closes runs off the end of the text.
                if !rest.contains(&b'\'') {
                    return Err(Stop::Syntax("end of file".to_string()));
                }
            }
            _ => {}
        }
        if spaces > 0 {
            let word = self.text[self.at..self.at + spaces].to_vec();
            self.at += spaces;
            return Ok(Token::Word(Word::Text, word));
        }
        let length = self.word_length(state);
        if length == 0 {
            // Nothing else can follow: the value ends here.
            if state == State::Value {
                self.at += 1;
                return Ok(Token::End);
            }
            // For the scanner this is the end of the text, and it names what
            // would close the state it is in.
            let close = if state == State::Fallback { '}' } else { ']' };
            return Err(Stop::Syntax(format!("end of file, expecting '{close}'")));
        }
        let word = self.text[self.at..self.at + length].to_vec();
        self.at += length;
        if state == State::Value
            && let Some(name) = keyword(&word)
        {
            self.skip_blanks();
            return Ok(Token::Keyword(name));
        }
        Ok(Token::Word(kind_of(&word), word))
    }

    /// The name in `${name}` or `${name:-fallback}`, and what it stands for.
    fn variable(&mut self) -> Parsed<Vec<u8>> {
        const NOT_IN_NAME: &[u8] = b"=\n\r\t;&|^$~(){}!\"[]";
        let expecting = |found: &str| Err(Stop::Syntax(format!("{found}, expecting TC_VARNAME")));
        let fallback_next = |at: usize| self.peek(at) == b':' && self.peek(at + 1) == b'-';
        if self.done() || NOT_IN_NAME.contains(&self.peek(0)) {
            return expecting(if self.peek(0) == b'}' { "'}'" } else { "end of file" });
        }
        // PHP loses a name of one byte that a fallback follows.
        if fallback_next(0) || fallback_next(1) {
            return expecting("TC_FALLBACK");
        }
        let start = self.at;
        while !self.done() {
            let b = self.peek(0);
            if NOT_IN_NAME.contains(&b) || (b == b':' && self.peek(1) == b'-') {
                break;
            }
            self.at += 1;
        }
        let name = trim(&self.text[start..self.at]).to_vec();
        let mut fallback = None;
        if self.peek(0) == b':' {
            self.at += 2;
            let mut term = Term { value: Value::from(""), number: false };
            let token = self.token(State::Fallback)?;
            let token = self.list(State::Fallback, token, &mut term)?;
            if !matches!(token, Token::Close(b'}')) {
                return Err(Stop::Syntax("end of file, expecting '}'".to_string()));
            }
            fallback = Some(self.interp.to_string(&term.value)?.to_vec());
        } else if self.peek(0) == b'}' {
            self.at += 1;
        } else {
            return Err(Stop::Syntax("end of file, expecting TC_FALLBACK or '}'".to_string()));
        }
        let setting = std::str::from_utf8(&name).ok().and_then(|name| self.interp.ini.configured(name));
        Ok(setting.or_else(|| environment_value(self.interp, &name)).or(fallback).unwrap_or_default())
    }

    /// The inside of a double quoted string, up to the closing quote.
    fn quoted(&mut self) -> Parsed<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            if self.done() {
                let expected = "end of file, expecting TC_DOLLAR_CURLY or TC_QUOTED_STRING or '\"'";
                return Err(Stop::Syntax(expected.to_string()));
            }
            if self.peek(0) == b'"' {
                self.at += 1;
                self.skip_blanks();
                return Ok(out);
            }
            if self.peek(0) == b'$' && self.peek(1) == b'{' {
                self.at += 2;
                out.extend(self.variable()?);
                continue;
            }
            let start = self.at;
            while !self.done() && self.peek(0) != b'"' && !(self.peek(0) == b'$' && self.peek(1) == b'{') {
                if self.peek(0) == b'\\' {
                    // A Windows path may end `\"` at the end of a line.
                    let path_end = self.peek(1) == b'"' && matches!(self.peek(2), 0 | b'\n' | b'\r');
                    self.at += 1;
                    if path_end {
                        break;
                    }
                }
                if self.peek(0) == b'\n' {
                    self.line += 1;
                }
                self.at = (self.at + 1).min(self.text.len());
            }
            out.extend(unescape(&self.text[start..self.at]));
        }
    }

    /// Joins the pieces of a value, starting at `token`; returns the token
    /// that is no piece.
    fn list(&mut self, state: State, mut token: Token, term: &mut Term) -> Parsed<Token> {
        let mut first = true;
        loop {
            let piece = match token {
                Token::Word(Word::Constant, name) if state != State::Section => {
                    match self.interp.find_constant(&name).filter(|_| !name.contains(&b':')) {
                        Some(value) => self.interp.to_string(&value)?.to_vec(),
                        None => name,
                    }
                }
                Token::Word(kind, word) => {
                    term.number |= first && kind == Word::Number;
                    word
                }
                Token::Quote => self.quoted()?,
                Token::DollarCurly => self.variable()?,
                other => return Ok(other),
            };
            let mut joined = self.interp.to_string(&term.value)?.to_vec();
            joined.extend(piece);
            term.value = Value::str(joined);
            first = false;
            token = self.token(state)?;
        }
    }

    /// An operand of the operators, starting at `token`.
    fn operand(&mut self, token: Token) -> Parsed<(Term, Token)> {
        match token {
            Token::Operator(operator @ (b'~' | b'!')) => {
                let next = self.token(State::Value)?;
                let (term, next) = self.operand(next)?;
                let number = self.integer(&term.value)?;
                let result = if operator == b'~' { !number } else { i32::from(number == 0) };
                Ok((self.computed(result), next))
            }
            Token::Operator(b'(') => {
                let next = self.token(State::Value)?;
                let (term, next) = self.expression(next)?;
                if !matches!(next, Token::Operator(b')')) {
                    let expected = "expecting '^' or '|' or '&' or ')'";
                    return Err(Stop::Syntax(format!("{}, {expected}", next.name())));
                }
                Ok((term, self.token(State::Value)?))
            }
            Token::Word(..) | Token::Quote | Token::DollarCurly => {
                let mut term = Term { value: Value::from(""), number: false };
                let next = self.list(State::Value, token, &mut term)?;
                Ok((term, next))
            }
            Token::End if self.cut_off => Err(Stop::Syntax("end of file".to_string())),
            other => Err(Stop::Syntax(other.name())),
        }
    }

    fn expression(&mut self, token: Token) -> Parsed<(Term, Token)> {
        let (mut term, mut token) = self.operand(token)?;
        while let Token::Operator(operator @ (b'|' | b'&' | b'^')) = token {
            let next = self.token(State::Value)?;
            let (right, next) = self.operand(next)?;
            let (a, b) = (self.integer(&term.value)?, self.integer(&right.value)?);
            term = self.computed(match operator {
                b'|' => a | b,
                b'&' => a & b,
                _ => a ^ b,
            });
            token = next;
        }
        Ok((term, token))
    }

    /// An operand of an operator, read as C's `atoi` reads it.
    fn integer(&self, value: &Value) -> Parsed<i32> {
        if let Value::Int(i) = value {
            return Ok(*i as i32);
        }
        let text = self.interp.to_string(value)?;
        let text = text.trim_ascii_start();
        let (negative, digits) = match text {
            [b'-', rest @ ..] => (true, rest),
            [b'+', rest @ ..] => (false, rest),
            rest => (false, rest),
        };
        let number = digits
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .fold(0i64, |n, b| n.wrapping_mul(10).wrapping_add(i64::from(b - b'0')));
        Ok(if negative { number.wrapping_neg() } else { number } as i32)
    }

    fn computed(&self, result: i32) -> Term {
        let value = match self.mode {
            Mode::Typed => Value::Int(i64::from(result)),
            _ => Value::from(result.to_string().as_str()),
        };
        Term { value, number: false }
    }

    /// What follows `=`.
    fn value(&mut self) -> Parsed<Value> {
        self.skip_blanks();
        if self.mode == Mode::Raw {
            return Ok(Value::str(self.raw_value()?));
        }
        self.cut_off = false;
        let token = self.token(State::Value)?;
        match token {
            Token::End if self.cut_off => Err(Stop::Syntax("end of file".to_string())),
            Token::End => Ok(Value::from("")),
            Token::Keyword(name) => {
                let next = self.token(State::Value)?;
                if !matches!(next, Token::End) {
                    return Err(Stop::Syntax(next.name()));
                }
                Ok(match (self.mode, name) {
                    (Mode::Typed, "NULL_NULL") => Value::Null,
                    (Mode::Typed, _) => Value::Bool(name == "BOOL_TRUE"),
                    (_, "BOOL_TRUE") => Value::from("1"),
                    _ => Value::from(""),
                })
            }
            token => {
                let (term, next) = self.expression(token)?;
                if !matches!(next, Token::End) {
                    return Err(Stop::Syntax(next.name()));
                }
                if self.mode == Mode::Typed
                    && term.number
                    && let Value::String(text) = &term.value
                {
                    // An integer too large to be one stays text.
                    match numeric::parse(text) {
                        Some(Number::Int(i)) => return Ok(Value::Int(i)),
                        Some(Number::Float(f)) if text.contains(&b'.') => return Ok(Value::Float(f)),
                        _ => {}
                    }
                }
                Ok(term.value)
            }
        }
    }

    /// The rest of the line as written, without quotes around it.
    fn raw_value(&mut self) -> Parsed<Vec<u8>> {
        let start = self.at;
        let mut comment = None;
        while !self.done() && !matches!(self.peek(0), b'\n' | b'\r') {
            match self.peek(0) {
                b';' => comment = comment.or(Some(self.at)),
                b'"' if self.text[start] == b'"' => comment = None,
                _ => {}
            }
            self.at += 1;
        }
        let value = trim(&self.text[start..comment.unwrap_or(self.at)]);
        // A comment that no newline ends is no value.
        if !self.newline() && value.is_empty() && comment.is_some() {
            return Err(Stop::Syntax("end of file".to_string()));
        }
        Ok(match value {
            [b'"', middle @ .., b'"'] => middle.to_vec(),
            _ => value.to_vec(),
        })
    }

    fn close_section(&mut self) {
        if let Some((name, entries)) = self.section.take() {
            self.result.set(name, Value::array(entries));
        }
    }

    fn open_section(&mut self) -> Parsed<()> {
        let mut term = Term { value: Value::from(""), number: false };
        if self.mode == Mode::Raw {
            let start = self.at;
            while !self.done() && !matches!(self.peek(0), b']' | b'\n' | b'\r') {
                self.at += 1;
            }
            term.value = Value::str(self.text[start..self.at].to_vec());
        }
        let token = self.token(State::Section)?;
        let token = self.list(State::Section, token, &mut term)?;
        if !matches!(token, Token::Close(b']')) {
            return Err(Stop::Syntax("end of file, expecting ']'".to_string()));
        }
        if self.sections {
            self.close_section();
            let name = Key::from_bytes(&self.interp.to_string(&term.value)?);
            // The section takes its place among the entries where it opens.
            self.result.set(name.clone(), Value::array(Array::new()));
            self.section = Some((name, Array::new()));
        }
        Ok(())
    }

    /// Stores `name = value`, or `name[offset] = value`.
    fn store(&mut self, name: &[u8], offset: Option<Vec<u8>>, value: Value) {
        let entries = match &mut self.section {
            Some((_, entries)) => entries,
            None => &mut self.result,
        };
        let key = Key::from_bytes(name);
        let Some(offset) = offset else {
            entries.set(key, value);
            return;
        };
        let mut list = match entries.get(&key) {
            Some(Value::Array(list)) => (*list).clone(),
            _ => Array::new(),
        };
        if offset.is_empty() {
            list.push(value);
        } else {
            list.set(Key::from_bytes(&offset), value);
        }
        entries.set(key, Value::array(list));
    }

    /// One statement: a section, an entry or nothing.
    fn statement(&mut self) -> Parsed<()> {
        let indent = self.blanks(self.at);
        match self.peek(indent) {
            b';' => {
                self.comment();
                return Ok(());
            }
            b'\n' | b'\r' => {
                self.at += indent;
                self.newline();
                return Ok(());
            }
            b'[' if indent == 0 => {
                self.at += 1;
                return self.open_section();
            }
            _ => {}
        }
        let start = self.at;
        while !self.done() && !NOT_IN_LABEL.iter().any(|&b| b == self.peek(0) && b != b'\t') {
            self.at += 1;
        }
        let label = &self.text[start..self.at];
        let name = trim(label).to_vec();
        if self.peek(0) == b'[' && !label.is_empty() {
            self.at += 1;
            self.skip_blanks();
            let mut term = Term { value: Value::from(""), number: false };
            let token = self.token(State::Offset)?;
            let token = self.list(State::Offset, token, &mut term)?;
            if !matches!(token, Token::Close(b']')) {
                return Err(Stop::Syntax("end of file, expecting ']'".to_string()));
            }
            self.skip_blanks();
            if self.peek(0) != b'=' {
                return Err(Stop::Syntax(format!("{}, expecting '='", self.found())));
            }
            self.at += 1;
            let offset = self.interp.to_string(&term.value)?.to_vec();
            let value = self.value()?;
            self.store(&name, Some(offset), value);
            return Ok(());
        }
        if name.is_empty() {
            if self.done() {
                return Ok(());
            }
            return Err(Stop::Syntax(self.found()));
        }
        if indent == 0
            && let Some(word) = keyword(&name)
        {
            return Err(Stop::Syntax(word.to_string()));
        }
        match self.peek(0) {
            b'=' => {
                self.at += 1;
                let value = self.value()?;
                self.store(&name, None, value);
                Ok(())
            }
            // A name alone on its line says nothing.
            b'\n' | b'\r' | b';' => Ok(()),
            _ if self.done() => Ok(()),
            _ => Err(Stop::Syntax(self.found())),
        }
    }

    /// The character at the position, as an error message names it.
    fn found(&mut self) -> String {
        if self.newline() {
            "END_OF_LINE".to_string()
        } else if self.done() {
            "end of file".to_string()
        } else {
            format!("'{}'", self.peek(0) as char)
        }
    }

    fn run(&mut self) -> Parsed<()> {
        while !self.done() {
            self.statement()?;
        }
        self.close_section();
        Ok(())
    }
}

/// Parses `text`, naming `file` in what is wrong with it.
fn parse(interp: &Interp, mode: i64, sections: bool, text: &[u8], file: &str) -> Result<Value> {
    let mode = match mode {
        0 => Mode::Normal,
        1 => Mode::Raw,
        2 => Mode::Typed,
        _ => {
            interp.warning("Invalid scanner mode")?;
            return Ok(Value::Bool(false));
        }
    };
    // The scanner stops at a null byte.
    let text = text.split(|&b| b == 0).next().unwrap_or_default();
    let mut parser = Parser {
        interp,
        text,
        at: 0,
        line: 1,
        mode,
        sections,
        result: Array::new(),
        section: None,
        cut_off: false,
    };
    match parser.run() {
        Ok(()) => Ok(Value::array(parser.result)),
        Err(Stop::Unwind(unwind)) => Err(unwind),
        Err(Stop::Syntax(found)) => {
            interp.warning(format!("syntax error, unexpected {found} in {file} on line {}\n", parser.line))?;
            Ok(Value::Bool(false))
        }
    }
}

/// The sections of `text`, their values taken as written; `None` if it is not
/// a settings file.
pub(super) fn raw_sections(interp: &Interp, text: &[u8]) -> Result<Option<Array>> {
    Ok(match parse(interp, 1, true, text, "browscap.ini")? {
        Value::Array(sections) => Some((*sections).clone()),
        _ => None,
    })
}

fn parse_ini_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    parse(interp, args.int_or(2, 0), args.bool(1), &text, "Unknown")
}

fn parse_ini_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let path = args.str(0);
    if path.is_empty() {
        return Err(interp.value_error("parse_ini_file(): Argument #1 ($filename) must not be empty"));
    }
    // The file is looked for on the include path.
    let Some(text) = read_file(interp, "parse_ini_file", &path, true)? else {
        return Ok(Value::Bool(false));
    };
    let file = String::from_utf8_lossy(&path).into_owned();
    parse(interp, args.int_or(2, 0), args.bool(1), &text, &file)
}
