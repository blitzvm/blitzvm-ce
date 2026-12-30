//! `mb_strcut` in the encodings whose characters cannot be told apart where
//! they stand: BASE64, Quoted-Printable, HTML-ENTITIES and the two forms of
//! UTF-7. The text is read from the start and written anew.

use super::codec::BAD;
use super::encoding::Kind;
use super::transfer::{self, Base64Writer, CutQuotedPrintableWriter, EntityReader, QuotedPrintableReader};
use super::utf7;

/// Reads a byte at a time.
enum Reader {
    Base64 { bits: u32, count: u32 },
    QuotedPrintable(QuotedPrintableReader),
    Entities(EntityReader),
    Utf7(utf7::Reader),
}

impl Reader {
    fn put(&mut self, byte: u8, out: &mut Vec<u32>) {
        match self {
            Reader::Base64 { bits, count } => {
                if matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'=') {
                    return;
                }
                let Some(value) = transfer::base64_value(byte) else {
                    out.push(BAD);
                    return;
                };
                *bits = *bits << 6 | u32::from(value);
                *count += 1;
                if *count == 4 {
                    out.extend([*bits >> 16, *bits >> 8, *bits].map(|b| b & 0xFF));
                    (*bits, *count) = (0, 0);
                }
            }
            Reader::QuotedPrintable(reader) => reader.put(byte, out),
            Reader::Entities(reader) => reader.put(byte, out),
            Reader::Utf7(reader) => reader.put(byte, out),
        }
    }

    /// The characters still to come if the text ends here.
    fn held(&self) -> Vec<u32> {
        match self {
            Reader::Base64 { bits, count: 2 } => vec![bits >> 4 & 0xFF],
            Reader::Base64 { bits, count: 3 } => vec![bits >> 10 & 0xFF, bits >> 2 & 0xFF],
            Reader::Base64 { .. } | Reader::Utf7(_) => Vec::new(),
            // An escape that ends in CR is a soft line break here, not itself.
            Reader::QuotedPrintable(QuotedPrintableReader::Return) => Vec::new(),
            Reader::QuotedPrintable(reader) => reader.held(),
            Reader::Entities(reader) => reader.held(),
        }
    }
}

/// Writes a character at a time.
#[derive(Clone)]
enum Writer {
    Base64(Base64Writer),
    QuotedPrintable(CutQuotedPrintableWriter),
    Entities,
    Utf7(utf7::Writer),
}

impl Writer {
    fn put(&mut self, code: u32, out: &mut Vec<u8>) {
        match self {
            // The low byte of anything goes into a transfer encoding.
            Writer::Base64(writer) => writer.put(code as u8, out),
            Writer::QuotedPrintable(writer) => writer.put(code as u8, out),
            Writer::Entities => transfer::entity_encode(code, out),
            // An error is a question mark, whatever the substitute is.
            Writer::Utf7(writer) => {
                if !writer.put_cut(code, out) {
                    writer.put(u32::from('?'), out);
                }
            }
        }
    }

    fn finish(&mut self, out: &mut Vec<u8>) {
        match self {
            Writer::Base64(writer) => writer.finish(out),
            Writer::Utf7(writer) => writer.finish(out),
            Writer::QuotedPrintable(_) | Writer::Entities => {}
        }
    }
}

/// From the characters not yet complete at `from`, as many as can be written,
/// whole and closed, in `length` bytes. What is pending at `from` is written
/// even if it is longer. `None` for other encodings.
pub fn cut(kind: Kind, bytes: &[u8], from: usize, length: usize) -> Option<Vec<u8>> {
    let (mut reader, mut writer) = match kind {
        Kind::Base64 => (Reader::Base64 { bits: 0, count: 0 }, Writer::Base64(Base64Writer::default())),
        Kind::QuotedPrintable => (
            Reader::QuotedPrintable(QuotedPrintableReader::default()),
            Writer::QuotedPrintable(CutQuotedPrintableWriter::default()),
        ),
        Kind::HtmlEntities => (Reader::Entities(EntityReader::default()), Writer::Entities),
        Kind::Utf7 => (Reader::Utf7(utf7::Reader::new(false)), Writer::Utf7(utf7::Writer::new(false))),
        Kind::Utf7Imap => (Reader::Utf7(utf7::Reader::new(true)), Writer::Utf7(utf7::Writer::new(true))),
        _ => return None,
    };
    let mut text = Vec::new();
    for &byte in &bytes[..from] {
        reader.put(byte, &mut text);
        text.clear();
    }
    let mut out = Vec::new();
    // The longest that fits: the writer, how much it has written, and what is
    // still to be written behind that.
    let mut kept = (writer.clone(), 0, reader.held());
    for &byte in &bytes[from..] {
        reader.put(byte, &mut text);
        for code in text.drain(..) {
            writer.put(code, &mut out);
        }
        let held = reader.held();
        let written = out.len();
        let mut closing = writer.clone();
        for &code in &held {
            closing.put(code, &mut out);
        }
        // The error for an open run takes room, though it is not written.
        if matches!(&reader, Reader::Utf7(reader) if reader.is_unclosed()) {
            closing.put(BAD, &mut out);
        }
        closing.finish(&mut out);
        let fits = out.len() <= length;
        out.truncate(written);
        if !fits {
            break;
        }
        kept = (writer.clone(), written, held);
    }
    let (mut writer, written, held) = kept;
    out.truncate(written);
    for code in held {
        writer.put(code, &mut out);
    }
    writer.finish(&mut out);
    Some(out)
}
