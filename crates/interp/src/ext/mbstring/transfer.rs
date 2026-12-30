//! The transfer encodings mbstring offers as encodings: BASE64, UUENCODE,
//! Quoted-Printable and HTML-ENTITIES.
//!
//! For `base64_group`: Follows `ext/mbstring/mbstring.c` of php-src 8.6, The PHP
//! Group and Contributors; BSD-3-Clause (`transfer_encode_mime_bytes`). The
//! rest does what PHP is seen to do with each input.

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// The six bits a byte of BASE64 stands for.
pub fn base64_value(byte: u8) -> Option<u8> {
    Some(match byte {
        b'A'..=b'Z' => byte - b'A',
        b'a'..=b'z' => byte - b'a' + 26,
        b'0'..=b'9' => byte - b'0' + 52,
        b'+' => 62,
        b'/' => 63,
        _ => return None,
    })
}

/// The four characters of up to three bytes, filled up with `=`.
pub fn base64_group(group: &[u8]) -> [u8; 4] {
    let byte = |at: usize| u32::from(group.get(at).copied().unwrap_or(0));
    let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
    let mut out = [b'='; 4];
    for (at, digit) in out.iter_mut().enumerate().take(group.len() + 1) {
        *digit = BASE64[(bits >> (18 - 6 * at) & 63) as usize];
    }
    out
}

/// BASE64 in one line.
#[cfg(feature = "soap")]
pub fn base64_encode(bytes: &[u8]) -> Vec<u8> {
    bytes.chunks(3).flat_map(base64_group).collect()
}

/// Writes BASE64 in lines of 76 characters with CR LF between them.
#[derive(Clone, Default)]
pub struct Base64Writer {
    /// Bytes that do not make a group of three yet.
    group: [u8; 3],
    held: usize,
    /// The characters on the line.
    column: usize,
}

impl Base64Writer {
    pub fn put(&mut self, byte: u8, out: &mut Vec<u8>) {
        self.group[self.held] = byte;
        self.held += 1;
        if self.held == 3 {
            self.finish(out);
        }
    }

    pub fn finish(&mut self, out: &mut Vec<u8>) {
        if self.held == 0 {
            return;
        }
        if self.column == 76 {
            out.extend_from_slice(b"\r\n");
            self.column = 0;
        }
        out.extend_from_slice(&base64_group(&self.group[..self.held]));
        self.column += 4;
        self.held = 0;
    }
}

/// BASE64 as `mb_convert_encoding` writes it.
pub fn base64_lines(bytes: &[u8]) -> Vec<u8> {
    let mut writer = Base64Writer::default();
    let mut out = Vec::new();
    for &byte in bytes {
        writer.put(byte, &mut out);
    }
    writer.finish(&mut out);
    out
}

/// A `begin` line and lines of up to 45 bytes, without the closing lines of
/// POSIX's form. Nothing at all for no bytes.
pub fn uuencode(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    if bytes.is_empty() {
        return out;
    }
    // Zero is written as a grave accent, not as a blank.
    let digit = |value: u32| if value == 0 { b'`' } else { b' ' + value as u8 };
    out.extend_from_slice(b"begin 0644 filename\n");
    for line in bytes.chunks(45) {
        out.push(digit(line.len() as u32));
        for group in line.chunks(3) {
            let byte = |at: usize| u32::from(group.get(at).copied().unwrap_or(0));
            let bits = byte(0) << 16 | byte(1) << 8 | byte(2);
            out.extend((0..4).map(|at| digit(bits >> (18 - 6 * at) & 63)));
        }
        out.push(b'\n');
    }
    out
}

/// Where the first line of data starts: after the line in which `begin `
/// first stands.
fn after_begin(bytes: &[u8]) -> Option<usize> {
    const BEGIN: &[u8] = b"begin ";
    let mut matched = 0;
    let mut at = 0;
    while matched < BEGIN.len() {
        let &byte = bytes.get(at)?;
        // A byte that does not go on with the word may start it anew.
        matched = if byte == BEGIN[matched] { matched + 1 } else { usize::from(byte == BEGIN[0]) };
        at += 1;
    }
    let end = bytes[at..].iter().position(|&b| b == b'\n')?;
    Some(at + end + 1)
}

/// Lines are read by their length alone: a byte that tells how many bytes come,
/// groups of four until there are as many, and one byte that ends the line,
/// whatever it is. A length of zero still takes a group. A group counts only if
/// a byte follows it.
pub fn uudecode(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let Some(start) = after_begin(bytes) else { return out };
    let value = |byte: u8| u32::from(byte.wrapping_sub(b' ') & 63);
    let mut rest = bytes[start..].iter().copied().peekable();
    while let Some(first) = rest.next() {
        let mut left = value(first) as usize;
        loop {
            let mut bits = 0;
            for _ in 0..4 {
                let Some(byte) = rest.next() else { return out };
                bits = bits << 6 | value(byte);
            }
            if rest.peek().is_none() {
                return out;
            }
            out.extend_from_slice(&bits.to_be_bytes()[1..1 + left.min(3)]);
            if left <= 3 {
                break;
            }
            left -= 3;
        }
        rest.next();
    }
    out
}

/// Writes Quoted-Printable. CR is dropped and LF ends a line as CR LF; a line
/// is broken softly once it has 72 characters.
#[derive(Clone, Default)]
pub struct QuotedPrintableWriter {
    column: usize,
}

impl QuotedPrintableWriter {
    pub fn put(&mut self, byte: u8, out: &mut Vec<u8>) {
        match byte {
            b'\r' => {}
            b'\n' => {
                out.extend_from_slice(b"\r\n");
                self.column = 0;
            }
            // NUL is written as it is and counts as the start of a line.
            0 => {
                out.push(0);
                self.column = 0;
            }
            _ => {
                if self.column >= 72 {
                    out.extend_from_slice(b"=\r\n");
                    self.column = 0;
                }
                if byte >= 0x80 || byte == b'=' {
                    out.extend_from_slice(format!("={byte:02X}").as_bytes());
                    self.column += 3;
                } else {
                    out.push(byte);
                    self.column += 1;
                }
            }
        }
    }
}

pub fn quoted_printable_encode(bytes: &[u8]) -> Vec<u8> {
    let mut writer = QuotedPrintableWriter::default();
    let mut out = Vec::with_capacity(bytes.len());
    for &byte in bytes {
        writer.put(byte, &mut out);
    }
    out
}

/// Quoted-Printable as `mb_strcut` writes it, where a CR ends a line too: it
/// and a LF behind it are one line end.
#[derive(Clone, Default)]
pub struct CutQuotedPrintableWriter {
    writer: QuotedPrintableWriter,
    after_return: bool,
}

impl CutQuotedPrintableWriter {
    pub fn put(&mut self, byte: u8, out: &mut Vec<u8>) {
        let of_return = self.after_return && byte == b'\n';
        self.after_return = byte == b'\r';
        if !of_return {
            self.writer.put(if byte == b'\r' { b'\n' } else { byte }, out);
        }
    }
}

/// Reads Quoted-Printable a byte at a time.
#[derive(Default)]
pub enum QuotedPrintableReader {
    #[default]
    Text,
    /// After `=`.
    Equals,
    /// After `=` and one hexadecimal digit.
    Digit(u8),
    /// After `=` and CR.
    Return,
}

impl QuotedPrintableReader {
    /// Reads one byte and adds the characters it completes. What is no escape
    /// stands for itself.
    pub fn put(&mut self, byte: u8, out: &mut Vec<u32>) {
        let hex = |b: u8| char::from(b).to_digit(16);
        let mut literal = |bytes: &[u8]| out.extend(bytes.iter().map(|&b| u32::from(b)));
        *self = match *self {
            Self::Text if byte == b'=' => Self::Equals,
            Self::Text => {
                literal(&[byte]);
                Self::Text
            }
            Self::Equals if hex(byte).is_some() => Self::Digit(byte),
            Self::Equals if byte == b'\r' => Self::Return,
            Self::Equals if byte == b'\n' => Self::Text,
            Self::Equals => {
                literal(&[b'=', byte]);
                Self::Text
            }
            Self::Digit(first) => {
                match (hex(first), hex(byte)) {
                    (Some(high), Some(low)) => literal(&[(high << 4 | low) as u8]),
                    _ => literal(&[b'=', first, byte]),
                }
                Self::Text
            }
            // A soft line break ends at the CR if no LF follows.
            Self::Return => {
                if byte != b'\n' {
                    literal(&[byte]);
                }
                Self::Text
            }
        };
    }

    /// What an escape the input ends within stands for.
    pub fn held(&self) -> Vec<u32> {
        match *self {
            Self::Text => Vec::new(),
            Self::Equals => vec![u32::from('=')],
            Self::Digit(first) => vec![u32::from('='), first.into()],
            Self::Return => vec![u32::from('='), u32::from('\r')],
        }
    }
}

pub fn quoted_printable_decode(bytes: &[u8]) -> Vec<u8> {
    let mut reader = QuotedPrintableReader::default();
    let mut out = Vec::with_capacity(bytes.len());
    for &byte in bytes {
        reader.put(byte, &mut out);
    }
    out.extend(reader.held());
    // Every character read here is a byte.
    out.into_iter().map(|c| c as u8).collect()
}

/// The named characters of HTML 4.01, in their order: those PHP names.
#[rustfmt::skip]
static ENTITIES: [(u32, &str); 252] = [
    (0x22, "quot"), (0x26, "amp"), (0x3C, "lt"), (0x3E, "gt"), (0xA0, "nbsp"), (0xA1, "iexcl"), (0xA2, "cent"),
    (0xA3, "pound"), (0xA4, "curren"), (0xA5, "yen"), (0xA6, "brvbar"), (0xA7, "sect"), (0xA8, "uml"), (0xA9, "copy"),
    (0xAA, "ordf"), (0xAB, "laquo"), (0xAC, "not"), (0xAD, "shy"), (0xAE, "reg"), (0xAF, "macr"), (0xB0, "deg"),
    (0xB1, "plusmn"), (0xB2, "sup2"), (0xB3, "sup3"), (0xB4, "acute"), (0xB5, "micro"), (0xB6, "para"),
    (0xB7, "middot"), (0xB8, "cedil"), (0xB9, "sup1"), (0xBA, "ordm"), (0xBB, "raquo"), (0xBC, "frac14"),
    (0xBD, "frac12"), (0xBE, "frac34"), (0xBF, "iquest"), (0xC0, "Agrave"), (0xC1, "Aacute"), (0xC2, "Acirc"),
    (0xC3, "Atilde"), (0xC4, "Auml"), (0xC5, "Aring"), (0xC6, "AElig"), (0xC7, "Ccedil"), (0xC8, "Egrave"),
    (0xC9, "Eacute"), (0xCA, "Ecirc"), (0xCB, "Euml"), (0xCC, "Igrave"), (0xCD, "Iacute"), (0xCE, "Icirc"),
    (0xCF, "Iuml"), (0xD0, "ETH"), (0xD1, "Ntilde"), (0xD2, "Ograve"), (0xD3, "Oacute"), (0xD4, "Ocirc"),
    (0xD5, "Otilde"), (0xD6, "Ouml"), (0xD7, "times"), (0xD8, "Oslash"), (0xD9, "Ugrave"), (0xDA, "Uacute"),
    (0xDB, "Ucirc"), (0xDC, "Uuml"), (0xDD, "Yacute"), (0xDE, "THORN"), (0xDF, "szlig"), (0xE0, "agrave"),
    (0xE1, "aacute"), (0xE2, "acirc"), (0xE3, "atilde"), (0xE4, "auml"), (0xE5, "aring"), (0xE6, "aelig"),
    (0xE7, "ccedil"), (0xE8, "egrave"), (0xE9, "eacute"), (0xEA, "ecirc"), (0xEB, "euml"), (0xEC, "igrave"),
    (0xED, "iacute"), (0xEE, "icirc"), (0xEF, "iuml"), (0xF0, "eth"), (0xF1, "ntilde"), (0xF2, "ograve"),
    (0xF3, "oacute"), (0xF4, "ocirc"), (0xF5, "otilde"), (0xF6, "ouml"), (0xF7, "divide"), (0xF8, "oslash"),
    (0xF9, "ugrave"), (0xFA, "uacute"), (0xFB, "ucirc"), (0xFC, "uuml"), (0xFD, "yacute"), (0xFE, "thorn"),
    (0xFF, "yuml"), (0x152, "OElig"), (0x153, "oelig"), (0x160, "Scaron"), (0x161, "scaron"), (0x178, "Yuml"),
    (0x192, "fnof"), (0x2C6, "circ"), (0x2DC, "tilde"), (0x391, "Alpha"), (0x392, "Beta"), (0x393, "Gamma"),
    (0x394, "Delta"), (0x395, "Epsilon"), (0x396, "Zeta"), (0x397, "Eta"), (0x398, "Theta"), (0x399, "Iota"),
    (0x39A, "Kappa"), (0x39B, "Lambda"), (0x39C, "Mu"), (0x39D, "Nu"), (0x39E, "Xi"), (0x39F, "Omicron"),
    (0x3A0, "Pi"), (0x3A1, "Rho"), (0x3A3, "Sigma"), (0x3A4, "Tau"), (0x3A5, "Upsilon"), (0x3A6, "Phi"),
    (0x3A7, "Chi"), (0x3A8, "Psi"), (0x3A9, "Omega"), (0x3B1, "alpha"), (0x3B2, "beta"), (0x3B3, "gamma"),
    (0x3B4, "delta"), (0x3B5, "epsilon"), (0x3B6, "zeta"), (0x3B7, "eta"), (0x3B8, "theta"), (0x3B9, "iota"),
    (0x3BA, "kappa"), (0x3BB, "lambda"), (0x3BC, "mu"), (0x3BD, "nu"), (0x3BE, "xi"), (0x3BF, "omicron"),
    (0x3C0, "pi"), (0x3C1, "rho"), (0x3C2, "sigmaf"), (0x3C3, "sigma"), (0x3C4, "tau"), (0x3C5, "upsilon"),
    (0x3C6, "phi"), (0x3C7, "chi"), (0x3C8, "psi"), (0x3C9, "omega"), (0x3D1, "thetasym"), (0x3D2, "upsih"),
    (0x3D6, "piv"), (0x2002, "ensp"), (0x2003, "emsp"), (0x2009, "thinsp"), (0x200C, "zwnj"), (0x200D, "zwj"),
    (0x200E, "lrm"), (0x200F, "rlm"), (0x2013, "ndash"), (0x2014, "mdash"), (0x2018, "lsquo"), (0x2019, "rsquo"),
    (0x201A, "sbquo"), (0x201C, "ldquo"), (0x201D, "rdquo"), (0x201E, "bdquo"), (0x2020, "dagger"),
    (0x2021, "Dagger"), (0x2022, "bull"), (0x2026, "hellip"), (0x2030, "permil"), (0x2032, "prime"),
    (0x2033, "Prime"), (0x2039, "lsaquo"), (0x203A, "rsaquo"), (0x203E, "oline"), (0x2044, "frasl"), (0x20AC, "euro"),
    (0x2111, "image"), (0x2118, "weierp"), (0x211C, "real"), (0x2122, "trade"), (0x2135, "alefsym"), (0x2190, "larr"),
    (0x2191, "uarr"), (0x2192, "rarr"), (0x2193, "darr"), (0x2194, "harr"), (0x21B5, "crarr"), (0x21D0, "lArr"),
    (0x21D1, "uArr"), (0x21D2, "rArr"), (0x21D3, "dArr"), (0x21D4, "hArr"), (0x2200, "forall"), (0x2202, "part"),
    (0x2203, "exist"), (0x2205, "empty"), (0x2207, "nabla"), (0x2208, "isin"), (0x2209, "notin"), (0x220B, "ni"),
    (0x220F, "prod"), (0x2211, "sum"), (0x2212, "minus"), (0x2217, "lowast"), (0x221A, "radic"), (0x221D, "prop"),
    (0x221E, "infin"), (0x2220, "ang"), (0x2227, "and"), (0x2228, "or"), (0x2229, "cap"), (0x222A, "cup"),
    (0x222B, "int"), (0x2234, "there4"), (0x223C, "sim"), (0x2245, "cong"), (0x2248, "asymp"), (0x2260, "ne"),
    (0x2261, "equiv"), (0x2264, "le"), (0x2265, "ge"), (0x2282, "sub"), (0x2283, "sup"), (0x2284, "nsub"),
    (0x2286, "sube"), (0x2287, "supe"), (0x2295, "oplus"), (0x2297, "otimes"), (0x22A5, "perp"), (0x22C5, "sdot"),
    (0x2308, "lceil"), (0x2309, "rceil"), (0x230A, "lfloor"), (0x230B, "rfloor"), (0x2329, "lang"), (0x232A, "rang"),
    (0x25CA, "loz"), (0x2660, "spades"), (0x2663, "clubs"), (0x2665, "hearts"), (0x2666, "diams"),
];

/// ASCII as it is, a name where HTML 4.01 has one, a decimal number otherwise.
pub fn entity_encode(code: u32, out: &mut Vec<u8>) {
    if code < 0x80 {
        out.push(code as u8);
        return;
    }
    let entity = match ENTITIES.binary_search_by_key(&code, |&(c, _)| c) {
        Ok(at) => format!("&{};", ENTITIES[at].1),
        Err(_) => format!("&#{code};"),
    };
    out.extend_from_slice(entity.as_bytes());
}

fn named(name: &[u8]) -> Option<u32> {
    ENTITIES.iter().find(|(_, n)| n.as_bytes() == name).map(|&(code, _)| code)
}

/// The number written in `digits`; `None` for no digits or other bytes.
/// `add` puts one more digit behind.
fn number(digits: &[u8], radix: u32, add: impl Fn(u32, u32) -> Option<u32>) -> Option<u32> {
    if digits.is_empty() {
        return None;
    }
    digits.iter().try_fold(0, |n, &b| add(n, char::from(b).to_digit(radix)?))
}

/// The character of what stands between `&` and `;`. `add` is as in `number`.
fn entity(body: &[u8], add: impl Fn(u32, u32, u32) -> Option<u32>) -> Option<u32> {
    let code = match body {
        [b'#', b'x' | b'X', digits @ ..] => number(digits, 16, |n, d| add(n, 16, d))?,
        [b'#', digits @ ..] => number(digits, 10, |n, d| add(n, 10, d))?,
        _ => return named(body),
    };
    (code <= 0x10FFFF).then_some(code)
}

/// Each byte is a character, and an entity with its semicolon is the character
/// it names. A number too large for 32 bits wraps around.
pub fn entities_decode(bytes: &[u8]) -> Vec<u32> {
    let wrapping = |n: u32, radix: u32, digit: u32| Some(n.wrapping_mul(radix).wrapping_add(digit));
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'&' {
            let body = &bytes[at + 1..];
            if let Some(end) = body.iter().position(|&b| b == b';' || b == b'&')
                && body[end] == b';'
                && let Some(code) = entity(&body[..end], wrapping)
            {
                out.push(code);
                at += end + 2;
                continue;
            }
        }
        out.push(bytes[at].into());
        at += 1;
    }
    out
}

/// Reads HTML-ENTITIES a byte at a time, as `mb_strcut` does. This holds no
/// more than 14 bytes of an entity, and reads a name up to a NUL.
#[derive(Default)]
pub struct EntityReader {
    /// The `&` and what followed it.
    open: Vec<u8>,
}

impl EntityReader {
    pub fn put(&mut self, byte: u8, out: &mut Vec<u32>) {
        let checked =
            |n: u32, radix: u32, digit: u32| n.checked_mul(radix)?.checked_add(digit).filter(|&n| n <= 0x10FFFF);
        if byte == b'&' {
            out.append(&mut self.held());
            self.open = vec![byte];
        } else if self.open.is_empty() {
            out.push(byte.into());
        } else if byte == b';' {
            let mut body = &self.open[1..];
            if body.first() != Some(&b'#') {
                body = body.split(|&b| b == 0).next().unwrap_or_default();
            }
            match entity(body, checked) {
                Some(code) => out.push(code),
                None => {
                    out.append(&mut self.held());
                    out.push(byte.into());
                }
            }
            self.open.clear();
        } else if byte.is_ascii_alphanumeric() || byte == 0 || (byte == b'#' && self.open.len() == 1) {
            self.open.push(byte);
            if self.open.len() > 14 {
                out.append(&mut self.held());
                self.open.clear();
            }
        } else {
            out.append(&mut self.held());
            out.push(byte.into());
            self.open.clear();
        }
    }

    /// The bytes of an entity not yet ended, as characters.
    pub fn held(&self) -> Vec<u32> {
        self.open.iter().map(|&b| b.into()).collect()
    }
}
