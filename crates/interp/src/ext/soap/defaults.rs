//! The encoders every SOAP message can use, without any schema.
//!
//! A close port of php-src ext/soap/php_encoding.c (BSD-3-Clause, The PHP Group and
//! Contributors; authors Brad Lafountain, Shane Caraveo, Dmitry Stogov; see
//! THIRD_PARTY_NOTICES.md).

use super::ns;
use super::sdl::Codec::{self, *};
use super::sdl::{Encoder, TimeKind};
use super::types::*;
use std::rc::Rc;

/// The first entry stands for any type nothing is known of.
#[rustfmt::skip]
const DEFAULTS: &[(i64, &str, &[u8], Codec)] = &[
    (IS_NULL, "nil", ns::XSI, Null),
    (IS_STRING, "string", ns::XSD, String),
    (IS_LONG, "int", ns::XSD, Long),
    (IS_DOUBLE, "float", ns::XSD, Double),
    (IS_FALSE, "boolean", ns::XSD, Bool),
    (IS_TRUE, "boolean", ns::XSD, Bool),
    (IS_ARRAY, "Array", ns::SOAP_1_1_ENCODING, PhpArray),
    (IS_OBJECT, "Struct", ns::SOAP_1_1_ENCODING, Object),
    (IS_ARRAY, "Array", ns::SOAP_1_2_ENCODING, PhpArray),
    (IS_OBJECT, "Struct", ns::SOAP_1_2_ENCODING, Object),
    (XSD_STRING, "string", ns::XSD, String),
    (XSD_BOOLEAN, "boolean", ns::XSD, Bool),
    (XSD_DECIMAL, "decimal", ns::XSD, Token),
    (XSD_FLOAT, "float", ns::XSD, Double),
    (XSD_DOUBLE, "double", ns::XSD, Double),
    (XSD_DATETIME, "dateTime", ns::XSD, Time(TimeKind::DateTime)),
    (XSD_TIME, "time", ns::XSD, Time(TimeKind::Time)),
    (XSD_DATE, "date", ns::XSD, Time(TimeKind::Date)),
    (XSD_GYEARMONTH, "gYearMonth", ns::XSD, Time(TimeKind::GYearMonth)),
    (XSD_GYEAR, "gYear", ns::XSD, Time(TimeKind::GYear)),
    (XSD_GMONTHDAY, "gMonthDay", ns::XSD, Time(TimeKind::GMonthDay)),
    (XSD_GDAY, "gDay", ns::XSD, Time(TimeKind::GDay)),
    (XSD_GMONTH, "gMonth", ns::XSD, Time(TimeKind::GMonth)),
    (XSD_DURATION, "duration", ns::XSD, Time(TimeKind::Duration)),
    (XSD_HEXBINARY, "hexBinary", ns::XSD, HexBinary),
    (XSD_BASE64BINARY, "base64Binary", ns::XSD, Base64),
    (XSD_LONG, "long", ns::XSD, Long),
    (XSD_INT, "int", ns::XSD, Long),
    (XSD_SHORT, "short", ns::XSD, Long),
    (XSD_BYTE, "byte", ns::XSD, Long),
    (XSD_NONPOSITIVEINTEGER, "nonPositiveInteger", ns::XSD, Long),
    (XSD_POSITIVEINTEGER, "positiveInteger", ns::XSD, Long),
    (XSD_NONNEGATIVEINTEGER, "nonNegativeInteger", ns::XSD, Long),
    (XSD_NEGATIVEINTEGER, "negativeInteger", ns::XSD, Long),
    (XSD_UNSIGNEDBYTE, "unsignedByte", ns::XSD, Long),
    (XSD_UNSIGNEDSHORT, "unsignedShort", ns::XSD, Long),
    (XSD_UNSIGNEDINT, "unsignedInt", ns::XSD, Long),
    (XSD_UNSIGNEDLONG, "unsignedLong", ns::XSD, Long),
    (XSD_INTEGER, "integer", ns::XSD, Long),
    (XSD_ANYTYPE, "anyType", ns::XSD, Guess),
    (XSD_UR_TYPE, "ur-type", ns::XSD, Guess),
    (XSD_ANYURI, "anyURI", ns::XSD, Token),
    (XSD_QNAME, "QName", ns::XSD, Token),
    (XSD_NOTATION, "NOTATION", ns::XSD, Token),
    (XSD_NORMALIZEDSTRING, "normalizedString", ns::XSD, NormalizedString),
    (XSD_TOKEN, "token", ns::XSD, Token),
    (XSD_LANGUAGE, "language", ns::XSD, Token),
    (XSD_NMTOKEN, "NMTOKEN", ns::XSD, Token),
    (XSD_NMTOKENS, "NMTOKENS", ns::XSD, List),
    (XSD_NAME, "Name", ns::XSD, Token),
    (XSD_NCNAME, "NCName", ns::XSD, Token),
    (XSD_ID, "ID", ns::XSD, Token),
    (XSD_IDREF, "IDREF", ns::XSD, Token),
    (XSD_IDREFS, "IDREFS", ns::XSD, List),
    (XSD_ENTITY, "ENTITY", ns::XSD, Token),
    (XSD_ENTITIES, "ENTITIES", ns::XSD, List),
    (APACHE_MAP, "Map", ns::APACHE, Map),
    (SOAP_ENC_OBJECT, "Struct", ns::SOAP_1_1_ENCODING, Object),
    (SOAP_ENC_ARRAY, "Array", ns::SOAP_1_1_ENCODING, Array),
    (SOAP_ENC_OBJECT, "Struct", ns::SOAP_1_2_ENCODING, Object),
    (SOAP_ENC_ARRAY, "Array", ns::SOAP_1_2_ENCODING, Array),
    (XSD_STRING, "string", ns::XSD_1999, String),
    (XSD_BOOLEAN, "boolean", ns::XSD_1999, Bool),
    (XSD_DECIMAL, "decimal", ns::XSD_1999, Token),
    (XSD_FLOAT, "float", ns::XSD_1999, Double),
    (XSD_DOUBLE, "double", ns::XSD_1999, Double),
    (XSD_LONG, "long", ns::XSD_1999, Long),
    (XSD_INT, "int", ns::XSD_1999, Long),
    (XSD_SHORT, "short", ns::XSD_1999, Long),
    (XSD_BYTE, "byte", ns::XSD_1999, Long),
    (XSD_1999_TIMEINSTANT, "timeInstant", ns::XSD_1999, Token),
    (XSD_ANYXML, "<anyXML>", b"<anyXML>", Any),
];

/// The encoder of values that say nothing about their type.
pub const UNKNOWN_ENCODER: usize = 0;

pub fn default_encoders() -> Vec<Rc<Encoder>> {
    let unknown = Encoder { code: UNKNOWN, name: None, ns: None, schema_type: None, codec: Guess, user: None };
    let known = DEFAULTS.iter().map(|&(code, name, ns, codec)| Encoder {
        code,
        name: Some(name.as_bytes().to_vec()),
        ns: Some(ns.to_vec()),
        schema_type: None,
        codec,
        user: None,
    });
    std::iter::once(unknown).chain(known).map(Rc::new).collect()
}

/// The built-in encoder of this type number.
pub fn by_code(code: i64) -> Option<usize> {
    if code == UNKNOWN {
        return Some(UNKNOWN_ENCODER);
    }
    DEFAULTS.iter().position(|(c, ..)| *c == code).map(|index| index + 1)
}

/// The built-in encoder of `namespace:name`; the first of a key counts.
pub fn by_key(key: &[u8]) -> Option<usize> {
    DEFAULTS
        .iter()
        .position(|(_, name, ns, _)| {
            key.strip_prefix(*ns).and_then(|rest| rest.strip_prefix(b":")) == Some(name.as_bytes())
        })
        .map(|index| index + 1)
}
