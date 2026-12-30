//! PHP's numeric strings: optional whitespace, a sign, a decimal integer or
//! float, optional trailing whitespace. No hexadecimal, no "inf".

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Number {
    Int(i64),
    Float(f64),
}

impl Number {
    pub fn to_f64(self) -> f64 {
        match self {
            Number::Int(i) => i as f64,
            Number::Float(f) => f,
        }
    }
}

pub fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// The number at the start of `bytes`, and how many bytes it took.
pub fn number_prefix(bytes: &[u8]) -> Option<(Number, usize)> {
    let digits = |from: usize| bytes[from.min(bytes.len())..].iter().take_while(|b| b.is_ascii_digit()).count();
    let mut start = 0;
    while start < bytes.len() && is_space(bytes[start]) {
        start += 1;
    }
    let mut end = start;
    if matches!(bytes.get(end), Some(b'+' | b'-')) {
        end += 1;
    }
    let whole = digits(end);
    end += whole;
    let mut is_float = false;
    let mut fraction = 0;
    if bytes.get(end) == Some(&b'.') {
        fraction = digits(end + 1);
        if whole > 0 || fraction > 0 {
            is_float = true;
            end += 1 + fraction;
        }
    }
    if whole == 0 && fraction == 0 {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exponent = end + 1;
        if matches!(bytes.get(exponent), Some(b'+' | b'-')) {
            exponent += 1;
        }
        let count = digits(exponent);
        if count > 0 {
            is_float = true;
            end = exponent + count;
        }
    }
    let text = std::str::from_utf8(&bytes[start..end]).ok()?;
    let number = match text.parse::<i64>() {
        Ok(i) if !is_float => Number::Int(i),
        _ => Number::Float(text.parse().ok()?),
    };
    Some((number, end))
}

/// The value of a string that is numeric as a whole.
pub fn parse(bytes: &[u8]) -> Option<Number> {
    let (number, used) = number_prefix(bytes)?;
    bytes[used..].iter().all(|&b| is_space(b)).then_some(number)
}
