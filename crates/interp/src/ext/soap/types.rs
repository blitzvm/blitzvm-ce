//! The numbers PHP gives its types in `SoapVar` and in type maps.

pub const UNKNOWN: i64 = 999998;
/// The `SOAP_SINGLE_ELEMENT_ARRAYS` feature.
pub const SINGLE_ELEMENT_ARRAYS: i64 = 1;

// PHP's own type numbers, for values written without a schema.
pub const IS_NULL: i64 = 1;
pub const IS_FALSE: i64 = 2;
pub const IS_TRUE: i64 = 3;
pub const IS_LONG: i64 = 4;
pub const IS_DOUBLE: i64 = 5;
pub const IS_STRING: i64 = 6;
pub const IS_ARRAY: i64 = 7;
pub const IS_OBJECT: i64 = 8;

pub const XSD_STRING: i64 = 101;
pub const XSD_BOOLEAN: i64 = 102;
pub const XSD_DECIMAL: i64 = 103;
pub const XSD_FLOAT: i64 = 104;
pub const XSD_DOUBLE: i64 = 105;
pub const XSD_DURATION: i64 = 106;
pub const XSD_DATETIME: i64 = 107;
pub const XSD_TIME: i64 = 108;
pub const XSD_DATE: i64 = 109;
pub const XSD_GYEARMONTH: i64 = 110;
pub const XSD_GYEAR: i64 = 111;
pub const XSD_GMONTHDAY: i64 = 112;
pub const XSD_GDAY: i64 = 113;
pub const XSD_GMONTH: i64 = 114;
pub const XSD_HEXBINARY: i64 = 115;
pub const XSD_BASE64BINARY: i64 = 116;
pub const XSD_ANYURI: i64 = 117;
pub const XSD_QNAME: i64 = 118;
pub const XSD_NOTATION: i64 = 119;
pub const XSD_NORMALIZEDSTRING: i64 = 120;
pub const XSD_TOKEN: i64 = 121;
pub const XSD_LANGUAGE: i64 = 122;
pub const XSD_NMTOKEN: i64 = 123;
pub const XSD_NAME: i64 = 124;
pub const XSD_NCNAME: i64 = 125;
pub const XSD_ID: i64 = 126;
pub const XSD_IDREF: i64 = 127;
pub const XSD_IDREFS: i64 = 128;
pub const XSD_ENTITY: i64 = 129;
pub const XSD_ENTITIES: i64 = 130;
pub const XSD_INTEGER: i64 = 131;
pub const XSD_NONPOSITIVEINTEGER: i64 = 132;
pub const XSD_NEGATIVEINTEGER: i64 = 133;
pub const XSD_LONG: i64 = 134;
pub const XSD_INT: i64 = 135;
pub const XSD_SHORT: i64 = 136;
pub const XSD_BYTE: i64 = 137;
pub const XSD_NONNEGATIVEINTEGER: i64 = 138;
pub const XSD_UNSIGNEDLONG: i64 = 139;
pub const XSD_UNSIGNEDINT: i64 = 140;
pub const XSD_UNSIGNEDSHORT: i64 = 141;
pub const XSD_UNSIGNEDBYTE: i64 = 142;
pub const XSD_POSITIVEINTEGER: i64 = 143;
pub const XSD_NMTOKENS: i64 = 144;
pub const XSD_ANYTYPE: i64 = 145;
pub const XSD_UR_TYPE: i64 = 146;
pub const XSD_ANYXML: i64 = 147;
pub const APACHE_MAP: i64 = 200;
pub const SOAP_ENC_ARRAY: i64 = 300;
pub const SOAP_ENC_OBJECT: i64 = 301;
pub const XSD_1999_TIMEINSTANT: i64 = 401;
