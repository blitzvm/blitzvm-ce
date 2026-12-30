//! UTF-7 (RFC 2152) and the form of it IMAP names mailboxes in (RFC 3501,
//! section 5.1.3).

use super::codec::BAD;

/// UTF-7 opens a run of base64 with `+` and IMAP with `&`, and IMAP's base64
/// has a comma for the slash.
fn shift(imap: bool) -> u8 {
    if imap {
        b'&'
    } else {
        b'+'
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn value(byte: u8, imap: bool) -> Option<u32> {
    let byte = match byte {
        b',' if imap => b'/',
        b'/' if imap => return None,
        other => other,
    };
    ALPHABET.iter().position(|&b| b == byte).map(|at| at as u32)
}

/// The characters UTF-7 writes as they are: RFC 2152's set D, space, tab,
/// carriage return and line feed.
fn is_direct(code: u32) -> bool {
    u8::try_from(code).is_ok_and(|b| b.is_ascii_alphanumeric() || b" '(),-./:?\0\t\r\n".contains(&b))
}

/// A run of base64: the bits not yet read as a UTF-16 unit, and a high
/// surrogate waiting for its low one.
#[derive(Default)]
struct Run {
    bits: u32,
    count: u32,
    high: Option<u32>,
    begun: bool,
}

impl Run {
    fn take(&mut self, value: u32, imap: bool, out: &mut Vec<u32>) {
        self.begun = true;
        self.bits = self.bits << 6 | value;
        self.count += 6;
        if self.count < 16 {
            return;
        }
        self.count -= 16;
        let unit = self.bits >> self.count;
        self.bits &= (1 << self.count) - 1;
        if let Some(high) = self.high.take() {
            if (0xDC00..=0xDFFF).contains(&unit) {
                out.push(0x10000 + ((high - 0xD800) << 10) + (unit - 0xDC00));
                return;
            }
            out.push(BAD);
        }
        match unit {
            0xD800..=0xDBFF => self.high = Some(unit),
            0xDC00..=0xDFFF => out.push(BAD),
            // IMAP has printable ASCII written as it is; PHP lets `&` by.
            0x20..=0x7E if imap && unit != u32::from('&') => out.push(BAD),
            _ => out.push(unit),
        }
    }

    /// Whether the run ends in the middle of a character or with bits that are
    /// not padding.
    fn is_broken(&self) -> bool {
        self.high.is_some() || self.count >= 6 || self.bits != 0
    }
}

/// The code points, and whether the text keeps to the standard where no error
/// marker tells.
pub fn decode(bytes: &[u8], imap: bool) -> (Vec<u32>, bool) {
    let mut out = Vec::new();
    let mut strict = true;
    let mut run: Option<Run> = None;
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        at += 1;
        if let Some(open) = &mut run {
            if let Some(value) = value(byte, imap) {
                open.take(value, imap, &mut out);
                continue;
            }
            // IMAP ends a run with `-` alone, and takes anything else with
            // the error.
            if imap {
                if byte != b'-' || open.is_broken() {
                    out.push(BAD);
                }
                run = None;
                continue;
            }
            if open.is_broken() {
                out.push(BAD);
            }
            let begun = open.begun;
            run = None;
            if byte == b'-' {
                continue;
            }
            strict &= begun;
        }
        if byte == shift(imap) {
            if bytes.get(at) == Some(&b'-') {
                out.push(byte.into());
                at += 1;
            } else {
                run = Some(Run::default());
            }
        } else if imap {
            out.push(if (0x20..=0x7E).contains(&byte) { byte.into() } else { BAD });
        } else if byte < 0x80 {
            // RFC 2152 has neither `\`, `~` nor most controls as they are.
            strict &= matches!(byte, 0 | b'\t' | b'\n' | b'\r' | 0x20..=0x7D) && byte != b'\\';
            out.push(byte.into());
        } else {
            out.push(BAD);
        }
    }
    if let Some(open) = run {
        // IMAP's run is bad for not being closed, and its padding may be bad
        // besides.
        if imap {
            let half = open.high.is_some() && (1..6).contains(&open.count);
            if half || (open.bits != 0 && open.count < 6) {
                out.push(BAD);
            }
            out.push(BAD);
        } else if open.is_broken() {
            out.push(BAD);
        }
    }
    (out, strict)
}

/// Reads a byte at a time, as `mb_strcut` does. Errors are as in `decode`,
/// but IMAP's run closed by `-` is bad only for half a surrogate pair.
pub struct Reader {
    imap: bool,
    run: Option<Run>,
}

impl Reader {
    pub fn new(imap: bool) -> Reader {
        Reader { imap, run: None }
    }

    /// Whether IMAP's run is open, which is an error if the text ends here.
    pub fn is_unclosed(&self) -> bool {
        self.imap && self.run.is_some()
    }

    /// Reads one byte and adds the characters it completes.
    pub fn put(&mut self, byte: u8, out: &mut Vec<u32>) {
        let imap = self.imap;
        if let Some(open) = &mut self.run {
            if let Some(value) = value(byte, imap) {
                open.take(value, imap, out);
                return;
            }
            let empty = !open.begun;
            let broken = if imap { byte != b'-' || open.high.is_some() } else { open.is_broken() };
            self.run = None;
            if empty && byte == b'-' {
                out.push(shift(imap).into());
                return;
            }
            if broken {
                out.push(BAD);
            }
            // IMAP takes the byte that ends a run, whatever it is.
            if imap || byte == b'-' {
                return;
            }
        }
        if byte == shift(imap) {
            self.run = Some(Run::default());
            return;
        }
        let plain = if imap { (0x20..=0x7E).contains(&byte) } else { byte < 0x80 };
        out.push(if plain { byte.into() } else { BAD });
    }
}

/// Writes characters, gathering those that need base64 into runs.
#[derive(Clone)]
pub struct Writer {
    imap: bool,
    /// The bits of the open run not yet written, and how many they are.
    run: Option<(u32, u32)>,
}

impl Writer {
    pub fn new(imap: bool) -> Writer {
        Writer { imap, run: None }
    }

    fn digit(&self, value: u32) -> u8 {
        match ALPHABET[(value & 63) as usize] {
            b'/' if self.imap => b',',
            digit => digit,
        }
    }

    /// Ends the open run, if any. UTF-7 needs the `-` only before what would
    /// be read as part of the run.
    fn close(&mut self, next: Option<u8>, out: &mut Vec<u8>) {
        let Some((bits, count)) = self.run.take() else { return };
        if count > 0 {
            out.push(self.digit(bits << (6 - count)));
        }
        if self.imap || next.is_none_or(|b| matches!(b, 0 | b'-') || value(b, false).is_some()) {
            out.push(b'-');
        }
    }

    /// Writes the character; `false` if it is beyond Unicode.
    pub fn put(&mut self, code: u32, out: &mut Vec<u8>) -> bool {
        if code > 0x10FFFF {
            return false;
        }
        let direct = if self.imap { (0x20..=0x7E).contains(&code) } else { is_direct(code) };
        if direct {
            self.close(Some(code as u8), out);
            out.push(code as u8);
            if self.imap && code == u32::from('&') {
                out.push(b'-');
            }
            return true;
        }
        let (mut bits, mut count) = self.run.unwrap_or_else(|| {
            out.push(shift(self.imap));
            (0, 0)
        });
        let units = match code.checked_sub(0x10000) {
            Some(above) => [Some(0xD800 | above >> 10), Some(0xDC00 | above & 0x3FF)],
            None => [Some(code), None],
        };
        for unit in units.into_iter().flatten() {
            bits = bits << 16 | unit;
            count += 16;
            while count >= 6 {
                count -= 6;
                out.push(self.digit(bits >> count));
            }
            bits &= (1 << count) - 1;
        }
        self.run = Some((bits, count));
        true
    }

    /// As `put`, but IMAP writes NUL as it is, which is what `mb_strcut` does.
    pub fn put_cut(&mut self, code: u32, out: &mut Vec<u8>) -> bool {
        if self.imap && code == 0 {
            self.close(None, out);
            out.push(0);
            return true;
        }
        self.put(code, out)
    }

    pub fn finish(&mut self, out: &mut Vec<u8>) {
        self.close(None, out);
    }
}
