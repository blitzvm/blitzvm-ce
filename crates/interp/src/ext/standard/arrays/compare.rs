//! How the sort flags compare values and keys.
//!
//! Ported from php-src `ext/standard/array.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::natural::compare_natural;
use crate::control::Result;
use crate::interp::Interp;
use blitz_syntax::ast::CastKind;
use blitz_runtime::{compare, convert, Key, Value};
use std::cmp::Ordering;

pub const SORT_REGULAR: i64 = 0;
pub const SORT_NUMERIC: i64 = 1;
pub const SORT_STRING: i64 = 2;
pub const SORT_DESC: i64 = 3;
pub const SORT_ASC: i64 = 4;
pub const SORT_LOCALE_STRING: i64 = 5;
pub const SORT_NATURAL: i64 = 6;
pub const SORT_FLAG_CASE: i64 = 8;

/// The number an element sorts as (`zval_get_double`): an object warns.
fn number(interp: &Interp, value: &Value) -> Result<f64> {
    if matches!(value, Value::Object(_)) {
        return Ok(convert::to_float(&interp.cast(CastKind::Float, value.clone())?));
    }
    Ok(convert::to_float(value))
}

#[derive(Clone, Copy, PartialEq)]
pub enum SortKind {
    Regular,
    Numeric,
    String,
    StringCase,
    Locale,
    Natural,
    NaturalCase,
}

impl SortKind {
    /// Unknown flags mean a regular sort.
    pub fn from_flags(flags: i64) -> SortKind {
        let fold = flags & SORT_FLAG_CASE != 0;
        match flags & !SORT_FLAG_CASE {
            SORT_NUMERIC => SortKind::Numeric,
            SORT_STRING if fold => SortKind::StringCase,
            SORT_STRING => SortKind::String,
            SORT_NATURAL if fold => SortKind::NaturalCase,
            SORT_NATURAL => SortKind::Natural,
            // Only the "C" locale, where collation is byte order.
            SORT_LOCALE_STRING => SortKind::Locale,
            _ => SortKind::Regular,
        }
    }

    pub fn compare(self, interp: &Interp, a: &Value, b: &Value) -> Result<Ordering> {
        Ok(match self {
            SortKind::Regular => regular(interp, a, b)?,
            // NaN is "greater" whichever side it is on.
            SortKind::Numeric => number(interp, a)?.partial_cmp(&number(interp, b)?).unwrap_or(Ordering::Greater),
            text => text.compare_bytes(&interp.to_string(a)?, &interp.to_string(b)?),
        })
    }

    /// The same for keys (`ksort`).
    pub fn compare_keys(self, interp: &Interp, a: &Key, b: &Key) -> Result<Ordering> {
        if let (Key::Int(x), Key::Int(y), SortKind::Regular | SortKind::Numeric) = (a, b, self) {
            return Ok(x.cmp(y));
        }
        let text = |key: &Key| match key {
            Key::Int(i) => i.to_string().into_bytes(),
            Key::Str(s) => s.to_vec(),
        };
        Ok(match self {
            SortKind::Regular => match (a, b) {
                (Key::Str(x), Key::Str(y)) => compare::compare_strings(x, y).unwrap_or(Ordering::Greater),
                _ => regular(interp, &a.to_value(), &b.to_value())?,
            },
            SortKind::Numeric => self.compare(interp, &a.to_value(), &b.to_value())?,
            _ => self.compare_bytes(&text(a), &text(b)),
        })
    }

    fn compare_bytes(self, a: &[u8], b: &[u8]) -> Ordering {
        match self {
            SortKind::StringCase => a.iter().map(u8::to_ascii_lowercase).cmp(b.iter().map(u8::to_ascii_lowercase)),
            SortKind::Natural => compare_natural(a, b, false),
            SortKind::NaturalCase => compare_natural(a, b, true),
            _ => a.cmp(b),
        }
    }
}

/// `<=>`, where "uncomparable" counts as greater. Enum cases, which have no
/// order, are grouped together and placed after other values.
fn regular(interp: &Interp, a: &Value, b: &Value) -> Result<Ordering> {
    if let Some(order) = interp.compare(a, b)? {
        return Ok(order);
    }
    let is_enum = |v: &Value| match v {
        Value::Object(o) => interp.instance_of_name(o.class_id(), b"UnitEnum"),
        _ => false,
    };
    Ok(match (a, b) {
        (Value::Object(x), Value::Object(y)) if is_enum(a) && is_enum(b) => x.id().cmp(&y.id()),
        _ if is_enum(b) => Ordering::Less,
        _ => Ordering::Greater,
    })
}
