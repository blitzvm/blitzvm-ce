//! The encodings mbstring knows here, under the names PHP accepts for them.

use super::byte_tables as tables;
use super::code_page::CodePage;
use super::stateful::Scheme;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Big,
    Little,
    /// Told by a byte order mark, big without one.
    Marked,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Base64,
    Uuencode,
    QuotedPrintable,
    HtmlEntities,
    SevenBit,
    /// Bytes as the first 256 characters; also ISO-8859-1.
    Latin1,
    EightBit,
    Ascii,
    /// A character set of one byte, with the characters of the upper half.
    Table(&'static [u16; 128]),
    /// A Japanese, Chinese or Korean set of one to three bytes.
    CodePage(CodePage),
    /// A set of two bytes in seven bits, switched to and from.
    Stateful(Scheme),
    /// UCS-2: two bytes, no surrogate pairs; surrogates are values like others.
    Ucs2(Order),
    /// UCS-4: four bytes, any value.
    Ucs4(Order),
    /// UTF-32: four bytes, Unicode's code points only.
    Utf32(Order),
    Utf16(Order),
    Utf8,
    Utf7,
    Utf7Imap,
}

pub struct Encoding {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    /// The MIME name, empty for none.
    pub mime: &'static str,
    pub kind: Kind,
}

impl Encoding {
    /// The bytes of one character, where every character has as many.
    pub fn width(&self) -> Option<usize> {
        match self.kind {
            // PHP counts and cuts UUENCODE by its bytes.
            Kind::Uuencode | Kind::SevenBit | Kind::Latin1 | Kind::EightBit | Kind::Ascii | Kind::Table(_) => Some(1),
            Kind::Ucs2(_) => Some(2),
            Kind::Ucs4(_) | Kind::Utf32(_) => Some(4),
            _ => None,
        }
    }

    /// Encodings of bytes in text, not of characters.
    pub fn is_transfer(&self) -> bool {
        matches!(self.kind, Kind::Base64 | Kind::Uuencode | Kind::QuotedPrintable)
    }

    /// PHP deprecates these for text conversion.
    pub fn deprecation(&self) -> Option<&'static str> {
        Some(match self.kind {
            Kind::Base64 => "Handling Base64 via mbstring is deprecated; use base64_encode/base64_decode instead",
            Kind::Uuencode => {
                "Handling Uuencode via mbstring is deprecated; use convert_uuencode/convert_uudecode instead"
            }
            Kind::QuotedPrintable => {
                "Handling QPrint via mbstring is deprecated; use quoted_printable_encode/quoted_printable_decode instead"
            }
            Kind::HtmlEntities => {
                "Handling HTML entities via mbstring is deprecated; use htmlspecialchars, htmlentities, or mb_encode_numericentity/mb_decode_numericentity instead"
            }
            _ => return None,
        })
    }
}

macro_rules! encodings {
    ($($constant:ident = $name:literal, $mime:literal, $kind:expr, [$($alias:literal),*];)*) => {
        $(pub static $constant: Encoding = Encoding { name: $name, aliases: &[$($alias),*], mime: $mime, kind: $kind };)*
        /// In the order of `mb_list_encodings`.
        pub static ALL: &[&Encoding] = &[$(&$constant),*];
    };
}

encodings! {
    // Names, MIME names and aliases as printed from PHP itself.
    BASE64 = "BASE64", "BASE64", Kind::Base64, [];
    UUENCODE = "UUENCODE", "x-uuencode", Kind::Uuencode, [];
    HTML_ENTITIES = "HTML-ENTITIES", "HTML-ENTITIES", Kind::HtmlEntities, ["HTML", "html"];
    QUOTED_PRINTABLE = "Quoted-Printable", "Quoted-Printable", Kind::QuotedPrintable, ["qprint"];
    SEVEN_BIT = "7bit", "7bit", Kind::SevenBit, [];
    EIGHT_BIT = "8bit", "8bit", Kind::EightBit, ["binary"];
    UCS_4 = "UCS-4", "UCS-4", Kind::Ucs4(Order::Marked), ["ISO-10646-UCS-4", "UCS4"];
    UCS_4BE = "UCS-4BE", "UCS-4BE", Kind::Ucs4(Order::Big), ["byte4be"];
    UCS_4LE = "UCS-4LE", "UCS-4LE", Kind::Ucs4(Order::Little), ["byte4le"];
    UCS_2 = "UCS-2", "UCS-2", Kind::Ucs2(Order::Marked), ["ISO-10646-UCS-2", "UCS2", "UNICODE"];
    UCS_2BE = "UCS-2BE", "UCS-2BE", Kind::Ucs2(Order::Big), ["byte2be"];
    UCS_2LE = "UCS-2LE", "UCS-2LE", Kind::Ucs2(Order::Little), ["byte2le"];
    UTF_32 = "UTF-32", "UTF-32", Kind::Utf32(Order::Marked), ["utf32"];
    UTF_32BE = "UTF-32BE", "UTF-32BE", Kind::Utf32(Order::Big), [];
    UTF_32LE = "UTF-32LE", "UTF-32LE", Kind::Utf32(Order::Little), [];
    UTF_16 = "UTF-16", "UTF-16", Kind::Utf16(Order::Marked), ["utf16"];
    UTF_16BE = "UTF-16BE", "UTF-16BE", Kind::Utf16(Order::Big), [];
    UTF_16LE = "UTF-16LE", "UTF-16LE", Kind::Utf16(Order::Little), [];
    UTF_8 = "UTF-8", "UTF-8", Kind::Utf8, ["utf8"];
    UTF_7 = "UTF-7", "UTF-7", Kind::Utf7, ["utf7"];
    UTF7_IMAP = "UTF7-IMAP", "", Kind::Utf7Imap, ["mUTF-7"];
    ASCII = "ASCII", "US-ASCII", Kind::Ascii, ["ANSI_X3.4-1968", "iso-ir-6", "ANSI_X3.4-1986", "ISO_646.irv:1991", "US-ASCII", "ISO646-US", "us", "IBM367", "IBM-367", "cp367", "csASCII"];
    EUC_JP = "EUC-JP", "EUC-JP", Kind::CodePage(CodePage::EucJp), ["EUC", "EUC_JP", "eucJP", "x-euc-jp"];
    SJIS = "SJIS", "Shift_JIS", Kind::CodePage(CodePage::Sjis), ["x-sjis", "SHIFT-JIS"];
    CP932 = "CP932", "Shift_JIS", Kind::CodePage(CodePage::Cp932), ["MS932", "Windows-31J", "MS_Kanji"];
    ISO_2022_JP = "ISO-2022-JP", "ISO-2022-JP", Kind::Stateful(Scheme::Iso2022Jp), [];
    GB18030 = "GB18030", "GB18030", Kind::CodePage(CodePage::Gb18030Old), ["gb-18030", "gb-18030-2000"];
    GB18030_2022 = "GB18030-2022", "GB18030-2022", Kind::CodePage(CodePage::Gb18030), [];
    WINDOWS_1252 = "Windows-1252", "Windows-1252", Kind::Table(&tables::WINDOWS_1252), ["cp1252"];
    WINDOWS_1254 = "Windows-1254", "Windows-1254", Kind::Table(&tables::WINDOWS_1254), ["CP1254", "CP-1254", "WINDOWS-1254"];
    ISO_8859_1 = "ISO-8859-1", "ISO-8859-1", Kind::Latin1, ["ISO8859-1", "latin1"];
    ISO_8859_2 = "ISO-8859-2", "ISO-8859-2", Kind::Table(&tables::ISO_8859_2), ["ISO8859-2", "latin2"];
    ISO_8859_3 = "ISO-8859-3", "ISO-8859-3", Kind::Table(&tables::ISO_8859_3), ["ISO8859-3", "latin3"];
    ISO_8859_4 = "ISO-8859-4", "ISO-8859-4", Kind::Table(&tables::ISO_8859_4), ["ISO8859-4", "latin4"];
    ISO_8859_5 = "ISO-8859-5", "ISO-8859-5", Kind::Table(&tables::ISO_8859_5), ["ISO8859-5", "cyrillic"];
    ISO_8859_6 = "ISO-8859-6", "ISO-8859-6", Kind::Table(&tables::ISO_8859_6), ["ISO8859-6", "arabic"];
    ISO_8859_7 = "ISO-8859-7", "ISO-8859-7", Kind::Table(&tables::ISO_8859_7), ["ISO8859-7", "greek"];
    ISO_8859_8 = "ISO-8859-8", "ISO-8859-8", Kind::Table(&tables::ISO_8859_8), ["ISO8859-8", "hebrew"];
    ISO_8859_9 = "ISO-8859-9", "ISO-8859-9", Kind::Table(&tables::ISO_8859_9), ["ISO8859-9", "latin5"];
    ISO_8859_10 = "ISO-8859-10", "ISO-8859-10", Kind::Table(&tables::ISO_8859_10), ["ISO8859-10", "latin6"];
    ISO_8859_13 = "ISO-8859-13", "ISO-8859-13", Kind::Table(&tables::ISO_8859_13), ["ISO8859-13"];
    ISO_8859_14 = "ISO-8859-14", "ISO-8859-14", Kind::Table(&tables::ISO_8859_14), ["ISO8859-14", "latin8"];
    ISO_8859_15 = "ISO-8859-15", "ISO-8859-15", Kind::Table(&tables::ISO_8859_15), ["ISO8859-15"];
    ISO_8859_16 = "ISO-8859-16", "ISO-8859-16", Kind::Table(&tables::ISO_8859_16), ["ISO8859-16"];
    EUC_CN = "EUC-CN", "CN-GB", Kind::CodePage(CodePage::EucCn), ["CN-GB", "EUC_CN", "eucCN", "x-euc-cn", "gb2312"];
    CP936 = "CP936", "CP936", Kind::CodePage(CodePage::Cp936), ["CP-936", "GBK"];
    HZ = "HZ", "HZ-GB-2312", Kind::Stateful(Scheme::Hz), [];
    BIG_5 = "BIG-5", "BIG5", Kind::CodePage(CodePage::Big5), ["CN-BIG5", "BIG-FIVE", "BIGFIVE"];
    CP950 = "CP950", "BIG5", Kind::CodePage(CodePage::Cp950), [];
    EUC_KR = "EUC-KR", "EUC-KR", Kind::CodePage(CodePage::EucKr), ["EUC_KR", "eucKR", "x-euc-kr"];
    UHC = "UHC", "UHC", Kind::CodePage(CodePage::Uhc), ["CP949"];
    ISO_2022_KR = "ISO-2022-KR", "ISO-2022-KR", Kind::Stateful(Scheme::Iso2022Kr), [];
    WINDOWS_1251 = "Windows-1251", "Windows-1251", Kind::Table(&tables::WINDOWS_1251), ["CP1251", "CP-1251", "WINDOWS-1251"];
    CP866 = "CP866", "CP866", Kind::Table(&tables::CP866), ["CP-866", "IBM866", "IBM-866"];
    KOI8_R = "KOI8-R", "KOI8-R", Kind::Table(&tables::KOI8_R), ["KOI8R"];
    KOI8_U = "KOI8-U", "KOI8-U", Kind::Table(&tables::KOI8_U), ["KOI8U"];
    ARMSCII_8 = "ArmSCII-8", "ArmSCII-8", Kind::Table(&tables::ARMSCII_8), ["ArmSCII8", "ARMSCII-8", "ARMSCII8"];
    CP850 = "CP850", "CP850", Kind::Table(&tables::CP850), ["CP-850", "IBM850", "IBM-850"];
}

/// `pass`, which only the output encoding can be: nothing is converted.
pub static PASS: Encoding = Encoding { name: "pass", aliases: &[], mime: "", kind: Kind::EightBit };

/// An encoding by its name, MIME name or alias, in any case.
pub fn find(name: &[u8]) -> Option<&'static Encoding> {
    let is = |other: &str| !other.is_empty() && name.eq_ignore_ascii_case(other.as_bytes());
    ALL.iter()
        .find(|e| is(e.name))
        .or_else(|| ALL.iter().find(|e| is(e.mime)))
        .or_else(|| ALL.iter().find(|e| e.aliases.iter().any(|a| is(a))))
        .copied()
}
