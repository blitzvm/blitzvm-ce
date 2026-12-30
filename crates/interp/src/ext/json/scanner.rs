//! Splits JSON text into tokens, following php-src
//! ext/json/json_scanner.re.

use super::{JsonError, BIGINT_AS_STRING, INVALID_UTF8_IGNORE, INVALID_UTF8_SUBSTITUTE};

pub enum Token {
    BeginObject,
    EndObject,
    BeginArray,
    EndArray,
    Colon,
    Comma,
    Null,
    Bool(bool),
    Int(i64),
    Double(f64),
    String(Vec<u8>),
    End,
}

pub struct Scanner<'a> {
    text: &'a [u8],
    position: usize,
    options: i64,
    line: u64,
    line_start: usize,
    /// Where the last token began, for the location in error messages.
    token_start: usize,
}

impl<'a> Scanner<'a> {
    pub fn new(text: &'a [u8], options: i64) -> Scanner<'a> {
        Scanner { text, position: 0, options, line: 1, line_start: 0, token_start: 0 }
    }

    /// Line and column of the last token; the column counts characters.
    pub fn location(&self) -> (u64, u64) {
        let before = &self.text[self.line_start..self.token_start.max(self.line_start)];
        let characters = before.iter().filter(|&&b| b & 0xc0 != 0x80).count();
        (self.line, characters as u64 + 1)
    }

    pub fn next(&mut self) -> Result<Token, JsonError> {
        while let Some(&b @ (b' ' | b'\t' | b'\r' | b'\n')) = self.text.get(self.position) {
            self.position += 1;
            if b == b'\n' {
                self.line += 1;
                self.line_start = self.position;
            }
        }
        self.token_start = self.position;
        let Some(&first) = self.text.get(self.position) else {
            return Ok(Token::End);
        };
        self.position += 1;
        Ok(match first {
            b'{' => Token::BeginObject,
            b'}' => Token::EndObject,
            b'[' => Token::BeginArray,
            b']' => Token::EndArray,
            b':' => Token::Colon,
            b',' => Token::Comma,
            b'"' => Token::String(self.string()?),
            b'-' | b'0'..=b'9' => self.number()?,
            0..=0x1f => return Err(JsonError::ControlCharacter),
            _ => self.word()?,
        })
    }

    /// `null`, `true`, `false`, or else the error for a stray character.
    fn word(&mut self) -> Result<Token, JsonError> {
        let rest = &self.text[self.token_start..];
        for (word, token) in [("null", Token::Null), ("true", Token::Bool(true)), ("false", Token::Bool(false))] {
            if rest.starts_with(word.as_bytes()) {
                self.position = self.token_start + word.len();
                return Ok(token);
            }
        }
        Err(if character_length(rest).is_some() { JsonError::Syntax } else { JsonError::Utf8 })
    }

    fn peek(&self) -> Option<u8> {
        self.text.get(self.position).copied()
    }

    /// Skips digits and says how many there were.
    fn digits(&mut self) -> usize {
        let start = self.position;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.position += 1;
        }
        self.position - start
    }

    fn number(&mut self) -> Result<Token, JsonError> {
        self.position = self.token_start;
        if self.peek() == Some(b'-') {
            self.position += 1;
        }
        // No leading zeros: "01" is the two numbers 0 and 1.
        match self.peek() {
            Some(b'0') => self.position += 1,
            Some(b'1'..=b'9') => {
                self.digits();
            }
            _ => return Err(JsonError::Syntax),
        }
        let mut is_double = false;
        let integer_end = self.position;
        if self.peek() == Some(b'.') {
            self.position += 1;
            if self.digits() > 0 {
                is_double = true;
            } else {
                self.position = integer_end;
            }
        }
        let mantissa_end = self.position;
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.position += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.position += 1;
            }
            if self.digits() > 0 {
                is_double = true;
            } else {
                self.position = mantissa_end;
            }
        }
        let text = std::str::from_utf8(&self.text[self.token_start..self.position]).map_err(|_| JsonError::Syntax)?;
        if !is_double {
            match text.parse::<i64>() {
                Ok(i) => return Ok(Token::Int(i)),
                Err(_) if self.options & BIGINT_AS_STRING != 0 => return Ok(Token::String(text.as_bytes().to_vec())),
                Err(_) => {}
            }
        }
        text.parse().map(Token::Double).map_err(|_| JsonError::Syntax)
    }

    /// The rest of a string, after its opening quote.
    fn string(&mut self) -> Result<Vec<u8>, JsonError> {
        let mut out = Vec::new();
        loop {
            // Unterminated: a syntax error, unlike a raw control character.
            let Some(byte) = self.peek() else {
                return Err(JsonError::Syntax);
            };
            match byte {
                b'"' => {
                    self.position += 1;
                    return Ok(out);
                }
                b'\\' => self.escape(&mut out)?,
                0..=0x1f => return Err(JsonError::ControlCharacter),
                _ => match character_length(&self.text[self.position..]) {
                    Some(length) => {
                        out.extend_from_slice(&self.text[self.position..self.position + length]);
                        self.position += length;
                    }
                    None => {
                        if self.options & INVALID_UTF8_SUBSTITUTE != 0 {
                            out.extend_from_slice("\u{fffd}".as_bytes());
                        } else if self.options & INVALID_UTF8_IGNORE == 0 {
                            return Err(JsonError::Utf8);
                        }
                        self.position += 1;
                    }
                },
            }
        }
    }

    fn hex4(&self, at: usize) -> Option<u32> {
        let digits = self.text.get(at..at + 4)?;
        digits.iter().try_fold(0, |value, &b| Some(value * 16 + char::from(b).to_digit(16)?))
    }

    fn escape(&mut self, out: &mut Vec<u8>) -> Result<(), JsonError> {
        let letter = self.text.get(self.position + 1).copied();
        self.position += 2;
        let byte = match letter {
            Some(b @ (b'"' | b'\\' | b'/')) => b,
            Some(b'b') => 0x08,
            Some(b'f') => 0x0c,
            Some(b'n') => b'\n',
            Some(b'r') => b'\r',
            Some(b't') => b'\t',
            Some(b'u') => return self.unicode_escape(out),
            _ => return Err(JsonError::Syntax),
        };
        out.push(byte);
        Ok(())
    }

    /// The four digits after ``u`, or two such escapes for a surrogate pair.
    fn unicode_escape(&mut self, out: &mut Vec<u8>) -> Result<(), JsonError> {
        let unit = self.hex4(self.position).ok_or(JsonError::Syntax)?;
        self.position += 4;
        let mut code = unit;
        if (0xd800..0xe000).contains(&unit) {
            let low = self.text[self.position..]
                .starts_with(b"\\u")
                .then(|| self.hex4(self.position + 2))
                .flatten()
                .filter(|low| unit < 0xdc00 && (0xdc00..0xe000).contains(low))
                .ok_or(JsonError::Utf16)?;
            self.position += 6;
            code = 0x10000 + ((unit & 0x3ff) << 10) + (low & 0x3ff);
        }
        let c = char::from_u32(code).ok_or(JsonError::Utf16)?;
        out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        Ok(())
    }
}

/// The length of the UTF-8 character `bytes` starts with, if it is one.
fn character_length(bytes: &[u8]) -> Option<usize> {
    let head = &bytes[..bytes.len().min(4)];
    let valid = match std::str::from_utf8(head) {
        Ok(text) => text,
        Err(e) => std::str::from_utf8(&head[..e.valid_up_to()]).ok()?,
    };
    valid.chars().next().map(char::len_utf8)
}
