//! Cuts PHP source into the tokens of `token_get_all`. A port of the rules of
//! php-src 8.6 Zend/zend_language_scanner.l.

use super::tokens::*;

pub struct Token<'a> {
    /// A `T_*` number, or the byte of a one-sign token.
    pub id: i64,
    pub text: &'a [u8],
    pub line: i64,
}

#[derive(Clone)]
enum State {
    Initial,
    Scripting,
    DoubleQuotes,
    Backquote,
    Heredoc(Vec<u8>),
    Nowdoc(Vec<u8>),
    /// The closing label comes next; the length covers its indentation.
    EndHeredoc(usize),
    VarOffset,
    LookingForProperty,
    LookingForVarname,
}

struct Lexer<'a> {
    source: &'a [u8],
    at: usize,
    /// The innermost state last.
    states: Vec<State>,
    /// `short_open_tag`: `<?` opens code too.
    short_tags: bool,
}

fn label_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

fn label_byte(byte: u8) -> bool {
    label_start(byte) || byte.is_ascii_digit()
}

fn space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\n' | b'\r' | b'\t')
}

fn starts_with_word(text: &[u8], word: &[u8]) -> bool {
    text.len() >= word.len() && text[..word.len()].eq_ignore_ascii_case(word)
}

/// The length of the label at the start of `text`, 0 if there is none.
fn label(text: &[u8]) -> usize {
    if !text.first().is_some_and(|&b| label_start(b)) {
        return 0;
    }
    text.iter().take_while(|&&b| label_byte(b)).count()
}

/// Digits of one kind with single underscores between them.
fn digits(text: &[u8], is_digit: fn(&u8) -> bool) -> usize {
    let mut length = text.iter().take_while(|b| is_digit(b)).count();
    while length > 0 && text.get(length) == Some(&b'_') && text.get(length + 1).is_some_and(is_digit) {
        length += 1 + text[length + 1..].iter().take_while(|b| is_digit(b)).count();
    }
    length
}

/// A number at the start of `text`: its length and token.
fn number(text: &[u8]) -> Option<(usize, i64)> {
    let prefixed: [(&[u8], fn(&u8) -> bool); 3] = [
        (b"0x", u8::is_ascii_hexdigit),
        (b"0b", |b| matches!(b, b'0' | b'1')),
        (b"0o", |b| matches!(b, b'0'..=b'7')),
    ];
    for (prefix, is_digit) in prefixed {
        if starts_with_word(text, prefix) {
            let length = digits(&text[2..], is_digit);
            if length > 0 {
                let kept: Vec<u8> = text[2..2 + length].iter().copied().filter(|&b| b != b'_').collect();
                let radix = match prefix[1] {
                    b'x' => 16,
                    b'b' => 2,
                    _ => 8,
                };
                let fits = i64::from_str_radix(&String::from_utf8_lossy(&kept), radix).is_ok();
                return Some((2 + length, if fits { T_LNUMBER } else { T_DNUMBER }));
            }
        }
    }
    let whole = digits(text, u8::is_ascii_digit);
    let mut length = whole;
    let mut is_double = false;
    if text.get(length) == Some(&b'.') {
        let fraction = digits(&text[length + 1..], u8::is_ascii_digit);
        if whole > 0 || fraction > 0 {
            length += 1 + fraction;
            is_double = true;
        }
    }
    if length == 0 {
        return None;
    }
    if matches!(text.get(length), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(text.get(length + 1), Some(b'+' | b'-')));
        let exponent = digits(text.get(length + 1 + sign..).unwrap_or_default(), u8::is_ascii_digit);
        if exponent > 0 {
            length += 1 + sign + exponent;
            is_double = true;
        }
    }
    if !is_double {
        let kept: Vec<u8> = text[..length].iter().copied().filter(|&b| b != b'_').collect();
        let radix = if kept[0] == b'0' { 8 } else { 10 };
        let valid: Vec<u8> = kept.iter().copied().take_while(|&b| radix == 10 || b < b'8').collect();
        is_double = i64::from_str_radix(&String::from_utf8_lossy(&valid), radix).is_err();
    }
    Some((length, if is_double { T_DNUMBER } else { T_LNUMBER }))
}

/// The length of the white space and comments at the start of `text`.
fn blank(text: &[u8]) -> usize {
    let mut at = 0;
    loop {
        let rest = &text[at..];
        if rest.first().is_some_and(|&b| space(b)) {
            at += 1;
        } else if rest.starts_with(b"/*") {
            match rest[2..].windows(2).position(|w| w == b"*/") {
                Some(end) => at += end + 4,
                None => return at,
            }
        } else if rest.starts_with(b"//") || (rest.starts_with(b"#") && !rest.starts_with(b"#[")) {
            match rest.iter().position(|&b| b == b'\n' || b == b'\r') {
                Some(end) => at += end + 1,
                None => return at,
            }
        } else {
            return at;
        }
    }
}

/// Where the text of a quoted string stops: before the closing quote or
/// before something that is put in.
fn plain_text(text: &[u8], quote: u8) -> usize {
    let mut at = 0;
    while at < text.len() {
        let next = text.get(at + 1).copied().unwrap_or(0);
        match text[at] {
            b if b == quote => return at,
            b'$' if label_start(next) || next == b'{' => return at,
            b'{' if next == b'$' => return at,
            b'\\' => at += 1,
            _ => {}
        }
        at += 1;
    }
    text.len()
}

/// The length of the indentation of a line starting at `text` and whether the
/// label `end` follows it.
fn closing_label(text: &[u8], end: &[u8]) -> (usize, bool) {
    let indentation = text.iter().take_while(|&&b| b == b' ' || b == b'\t').count();
    let rest = &text[indentation..];
    let found = rest.starts_with(end) && !rest.get(end.len()).is_some_and(|&b| label_byte(b));
    (indentation, found)
}

impl<'a> Lexer<'a> {
    fn rest(&self) -> &'a [u8] {
        &self.source[self.at..]
    }

    fn state(&self) -> State {
        self.states.last().cloned().unwrap_or(State::Scripting)
    }

    fn switch(&mut self, state: State) {
        if let Some(last) = self.states.last_mut() {
            *last = state;
        }
    }

    fn pop(&mut self) {
        if self.states.len() > 1 {
            self.states.pop();
        }
    }

    /// The next token's number and length.
    fn scan(&mut self) -> (i64, usize) {
        loop {
            let rest = self.rest();
            match self.state() {
                State::Initial => return self.inline_html(),
                State::Scripting => return self.scripting(),
                State::DoubleQuotes => return self.quoted(b'"'),
                State::Backquote => return self.quoted(b'`'),
                State::Heredoc(end) => return self.heredoc(&end, true),
                State::Nowdoc(end) => return self.heredoc(&end, false),
                State::EndHeredoc(length) => {
                    self.switch(State::Scripting);
                    return (T_END_HEREDOC, length);
                }
                State::VarOffset => return self.var_offset(),
                State::LookingForProperty => {
                    if let Some(found) = self.property() {
                        return found;
                    }
                    self.pop();
                }
                State::LookingForVarname => {
                    let length = label(rest);
                    let named = length > 0 && matches!(rest.get(length), Some(b'[' | b'}'));
                    self.switch(State::Scripting);
                    if named {
                        return (T_STRING_VARNAME, length);
                    }
                }
            }
        }
    }

    fn inline_html(&mut self) -> (i64, usize) {
        let rest = self.rest();
        let short_tags = self.short_tags;
        let opens = |text: &[u8]| {
            short_tags && text.starts_with(b"<?")
                || text.starts_with(b"<?=")
                || (starts_with_word(text, b"<?php") && text.get(5).is_none_or(|&b| space(b)))
        };
        if opens(rest) {
            self.switch(State::Scripting);
            if rest.starts_with(b"<?=") {
                return (T_OPEN_TAG_WITH_ECHO, 3);
            }
            if !(starts_with_word(rest, b"<?php") && rest.get(5).is_none_or(|&b| space(b))) {
                return (T_OPEN_TAG, 2);
            }
            let newline = if rest[5..].starts_with(b"\r\n") { 2 } else { usize::from(rest.len() > 5) };
            return (T_OPEN_TAG, 5 + newline);
        }
        let length = (1..rest.len()).find(|&i| opens(&rest[i..])).unwrap_or(rest.len());
        (T_INLINE_HTML, length)
    }

    /// Whitespace and comments, which two states have.
    fn comment(rest: &[u8]) -> Option<(i64, usize)> {
        let first = *rest.first()?;
        if space(first) {
            return Some((T_WHITESPACE, rest.iter().take_while(|&&b| space(b)).count()));
        }
        if rest.starts_with(b"//") || (first == b'#' && !rest.starts_with(b"#[")) {
            let end = (0..rest.len())
                .find(|&i| matches!(rest[i], b'\n' | b'\r') || rest[i..].starts_with(b"?>"))
                .unwrap_or(rest.len());
            return Some((T_COMMENT, end));
        }
        if rest.starts_with(b"/*") {
            let length = rest[2..].windows(2).position(|w| w == b"*/").map_or(rest.len(), |end| end + 4);
            let is_doc = rest.get(2) == Some(&b'*') && rest.get(3).is_some_and(|&b| space(b));
            return Some((if is_doc { T_DOC_COMMENT } else { T_COMMENT }, length));
        }
        None
    }

    fn property(&mut self) -> Option<(i64, usize)> {
        let rest = self.rest();
        if rest.starts_with(b"->") {
            return Some((T_OBJECT_OPERATOR, 2));
        }
        if rest.starts_with(b"?->") {
            return Some((T_NULLSAFE_OBJECT_OPERATOR, 3));
        }
        let length = label(rest);
        if length > 0 {
            self.pop();
            return Some((T_STRING, length));
        }
        Self::comment(rest)
    }

    fn variable(rest: &[u8]) -> Option<(i64, usize)> {
        if rest.first() != Some(&b'$') {
            return None;
        }
        let length = label(&rest[1..]);
        (length > 0).then_some((T_VARIABLE, 1 + length))
    }

    fn var_offset(&mut self) -> (i64, usize) {
        let rest = self.rest();
        if let Some(found) = Self::variable(rest) {
            return found;
        }
        if rest[0].is_ascii_digit()
            && let Some((length, _)) = number(rest)
        {
            return (T_NUM_STRING, length);
        }
        let length = label(rest);
        if length > 0 {
            return (T_STRING, length);
        }
        match rest[0] {
            b']' => self.pop(),
            b' ' | b'\n' | b'\r' | b'\t' | b'\\' | b'\'' | b'#' => {
                self.pop();
                return (T_ENCAPSED_AND_WHITESPACE, 0);
            }
            b if b.is_ascii_punctuation() => {}
            _ => return (T_BAD_CHARACTER, 1),
        }
        (i64::from(rest[0]), 1)
    }

    /// Something put into a string: `$name`, `{$`, `${`.
    fn interpolation(&mut self) -> Option<(i64, usize)> {
        let rest = self.rest();
        if let Some((id, length)) = Self::variable(rest) {
            let after = &rest[length..];
            let arrow = if after.starts_with(b"->") { 2 } else if after.starts_with(b"?->") { 3 } else { 0 };
            if arrow > 0 && after.get(arrow).is_some_and(|&b| label_start(b)) {
                self.states.push(State::LookingForProperty);
            } else if after.starts_with(b"[") {
                self.states.push(State::VarOffset);
            }
            return Some((id, length));
        }
        if rest.starts_with(b"${") {
            self.states.push(State::LookingForVarname);
            return Some((T_DOLLAR_OPEN_CURLY_BRACES, 2));
        }
        if rest.starts_with(b"{$") {
            self.states.push(State::Scripting);
            return Some((T_CURLY_OPEN, 1));
        }
        None
    }

    fn quoted(&mut self, quote: u8) -> (i64, usize) {
        if self.rest()[0] == quote {
            self.switch(State::Scripting);
            return (i64::from(quote), 1);
        }
        if let Some(found) = self.interpolation() {
            return found;
        }
        let rest = self.rest();
        // The first byte is text whatever it is.
        let skip = if rest[0] == b'\\' { 2.min(rest.len()) } else { 1 };
        (T_ENCAPSED_AND_WHITESPACE, skip + plain_text(&rest[skip..], quote))
    }

    fn heredoc(&mut self, end: &[u8], interpolates: bool) -> (i64, usize) {
        if interpolates && let Some(found) = self.interpolation() {
            return found;
        }
        let rest = self.rest();
        let mut at = 0;
        while at < rest.len() {
            let next = rest.get(at + 1).copied().unwrap_or(0);
            match rest[at] {
                b'\n' | b'\r' => {
                    at += if rest[at..].starts_with(b"\r\n") { 2 } else { 1 };
                    let (indentation, found) = closing_label(&rest[at..], end);
                    if found {
                        self.switch(State::EndHeredoc(indentation + end.len()));
                        return (T_ENCAPSED_AND_WHITESPACE, at);
                    }
                    continue;
                }
                b'$' if interpolates && at > 0 && (label_start(next) || next == b'{') => break,
                b'{' if interpolates && at > 0 && next == b'$' => break,
                // An escaped newline still ends a line.
                b'\\' if interpolates && !matches!(next, b'\n' | b'\r') => at += 1,
                _ => {}
            }
            at += 1;
        }
        (T_ENCAPSED_AND_WHITESPACE, at.min(rest.len()))
    }

    /// `<<<LABEL` and its newline.
    fn start_heredoc(&mut self) -> Option<(i64, usize)> {
        let rest = self.rest();
        let prefix = usize::from(matches!(rest.first(), Some(b'b' | b'B')));
        let text = rest[prefix..].strip_prefix(b"<<<")?;
        let mut at = text.iter().take_while(|&&b| b == b' ' || b == b'\t').count();
        let quote = text.get(at).copied().filter(|&b| b == b'\'' || b == b'"');
        at += usize::from(quote.is_some());
        let length = label(&text[at..]);
        if length == 0 {
            return None;
        }
        let end = text[at..at + length].to_vec();
        at += length;
        if let Some(quote) = quote {
            if text.get(at) != Some(&quote) {
                return None;
            }
            at += 1;
        }
        at += match text.get(at..)? {
            [b'\r', b'\n', ..] => 2,
            [b'\n' | b'\r', ..] => 1,
            _ => return None,
        };
        let (indentation, found) = closing_label(&text[at..], &end);
        self.switch(match quote {
            _ if found => State::EndHeredoc(indentation + end.len()),
            Some(b'\'') => State::Nowdoc(end),
            _ => State::Heredoc(end),
        });
        Some((T_START_HEREDOC, prefix + 3 + at))
    }

    fn cast(rest: &[u8]) -> Option<(i64, usize)> {
        let blanks = |at: usize| rest[at..].iter().take_while(|&&b| b == b' ' || b == b'\t').count();
        let start = 1 + blanks(1);
        let word = &rest[start..start + label(&rest[start..])];
        let (_, id) = CASTS.iter().find(|(name, _)| word.eq_ignore_ascii_case(name))?;
        let end = start + word.len() + blanks(start + word.len());
        (rest.get(end) == Some(&b')')).then_some((*id, end + 1))
    }

    fn word(&mut self) -> (i64, usize) {
        let rest = self.rest();
        let first = label(rest);
        let mut length = first;
        while rest.get(length) == Some(&b'\\') && label(&rest[length + 1..]) > 0 {
            length += 1 + label(&rest[length + 1..]);
        }
        let word = &rest[..first];
        if length > first {
            let relative = word.eq_ignore_ascii_case(b"namespace");
            return (if relative { T_NAME_RELATIVE } else { T_NAME_QUALIFIED }, length);
        }
        for (name, id) in SET_VISIBILITY {
            if starts_with_word(rest, name) {
                return (*id, name.len());
            }
        }
        let after = first + blank(&rest[first..]);
        if word.eq_ignore_ascii_case(b"yield")
            && after > first
            && starts_with_word(&rest[after..], b"from")
            && !rest.get(after + 4).is_some_and(|&b| label_byte(b))
        {
            return (T_YIELD_FROM, after + 4);
        }
        // `enum` is a keyword only before the name of one.
        if word.eq_ignore_ascii_case(b"enum") && after > first {
            let next = &rest[after..after + label(&rest[after..])];
            let is_name = !next.is_empty()
                && !next.eq_ignore_ascii_case(b"extends")
                && !next.eq_ignore_ascii_case(b"implements");
            return (if is_name { T_ENUM } else { T_STRING }, first);
        }
        let keyword = KEYWORDS.iter().find(|(name, _)| word.eq_ignore_ascii_case(name));
        (keyword.map_or(T_STRING, |(_, id)| *id), first)
    }

    fn scripting(&mut self) -> (i64, usize) {
        let rest = self.rest();
        if rest.starts_with(b"#[") {
            return (T_ATTRIBUTE, 2);
        }
        if let Some(found) = Self::comment(rest) {
            return found;
        }
        if let Some(found) = self.start_heredoc() {
            return found;
        }
        let first = rest[0];
        let prefix = usize::from(matches!(first, b'b' | b'B') && matches!(rest.get(1), Some(b'"' | b'\'')));
        match rest.get(prefix) {
            Some(b'\'') => {
                let mut at = prefix + 1;
                while at < rest.len() {
                    match rest[at] {
                        b'\'' => return (T_CONSTANT_ENCAPSED_STRING, at + 1),
                        b'\\' => at += 2,
                        _ => at += 1,
                    }
                }
                return (T_ENCAPSED_AND_WHITESPACE, rest.len());
            }
            Some(b'"') => {
                let length = prefix + 1 + plain_text(&rest[prefix + 1..], b'"');
                if rest.get(length) == Some(&b'"') {
                    return (T_CONSTANT_ENCAPSED_STRING, length + 1);
                }
                self.switch(State::DoubleQuotes);
                return (i64::from(b'"'), prefix + 1);
            }
            _ => {}
        }
        if let Some(found) = Self::variable(rest) {
            return found;
        }
        if label_start(first) {
            return self.word();
        }
        if first == b'\\' {
            let mut length = 0;
            while rest.get(length) == Some(&b'\\') && label(&rest[length + 1..]) > 0 {
                length += 1 + label(&rest[length + 1..]);
            }
            return if length > 0 { (T_NAME_FULLY_QUALIFIED, length) } else { (T_NS_SEPARATOR, 1) };
        }
        if let Some((length, id)) = number(rest) {
            return (id, length);
        }
        if rest.starts_with(b"?>") {
            self.switch(State::Initial);
            let newline = if rest[2..].starts_with(b"\r\n") {
                2
            } else {
                usize::from(matches!(rest.get(2), Some(b'\n' | b'\r')))
            };
            return (T_CLOSE_TAG, 2 + newline);
        }
        if first == b'('
            && let Some(found) = Self::cast(rest)
        {
            return found;
        }
        if let Some((sign, id)) = SIGNS.iter().find(|(sign, _)| rest.starts_with(sign)) {
            if matches!(*id, T_OBJECT_OPERATOR | T_NULLSAFE_OBJECT_OPERATOR) {
                self.states.push(State::LookingForProperty);
            }
            return (*id, sign.len());
        }
        match first {
            b'&' => {
                let after = &rest[1 + blank(&rest[1..])..];
                let followed = after.starts_with(b"$") || after.starts_with(b"...");
                let id = if followed {
                    T_AMPERSAND_FOLLOWED_BY_VAR_OR_VARARG
                } else {
                    T_AMPERSAND_NOT_FOLLOWED_BY_VAR_OR_VARARG
                };
                return (id, 1);
            }
            b'{' => self.states.push(State::Scripting),
            b'}' => self.pop(),
            b'`' => self.switch(State::Backquote),
            _ => {}
        }
        if b";:,.|^+-/*=%!~$<>?@[](){}`".contains(&first) {
            (i64::from(first), 1)
        } else {
            (T_BAD_CHARACTER, 1)
        }
    }
}

/// The tokens `token_get_all` gives.
pub fn tokenize(source: &[u8], short_tags: bool) -> Vec<Token<'_>> {
    lex(source, true, short_tags)
}

/// With `halts`, the text after `__halt_compiler();` is one inline piece.
pub fn lex(source: &[u8], halts: bool, short_tags: bool) -> Vec<Token<'_>> {
    let mut lexer = Lexer { source, at: 0, states: vec![State::Initial], short_tags };
    let mut tokens = Vec::new();
    let mut line = 1;
    // After `__halt_compiler` three more tokens count; the rest is not PHP.
    let mut needed = None;
    while lexer.at < source.len() {
        let pos = lexer.at;
        let (id, length) = lexer.scan();
        let text = &source[pos..(pos + length).min(source.len())];
        lexer.at = pos + text.len();
        tokens.push(Token { id, text, line });
        line += (0..text.len())
            .filter(|&i| text[i] == b'\n' || (text[i] == b'\r' && source.get(pos + i + 1) != Some(&b'\n')))
            .count() as i64;
        match &mut needed {
            None if halts && id == T_HALT_COMPILER => needed = Some(3),
            Some(left) if !matches!(id, T_WHITESPACE | T_OPEN_TAG | T_COMMENT | T_DOC_COMMENT) => {
                *left -= 1;
                if *left == 0 {
                    if lexer.at < source.len() {
                        let text = &source[lexer.at..];
                        tokens.push(Token { id: T_INLINE_HTML, text, line });
                    }
                    break;
                }
            }
            _ => {}
        }
    }
    tokens
}
