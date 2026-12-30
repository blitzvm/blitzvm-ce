//! The comments and Windows texts, which cameras and programs write in other
//! encodings than the script's.
//!
//! Follows `ext/exif/exif.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::info::{text, Info};
use crate::ext::mbstring::transcode;

/// The bytes as they are; a terminating zero counts to their length.
fn raw(bytes: &[u8]) -> Vec<u8> {
    let mut out = bytes.to_vec();
    if !out.is_empty() {
        out.push(0);
    }
    out
}

fn converted(info: &Info, bytes: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    transcode(info.interp, bytes, from, to).unwrap_or_else(|| raw(bytes))
}

/// The `UserComment` tag, which names its encoding in its first eight bytes.
pub fn user_comment(info: &Info, value: &[u8]) -> (Vec<u8>, Option<Vec<u8>>) {
    let motorola = info.motorola == Some(true);
    let of = &info.encodings;
    let mut name = None;
    let mut value = value;
    if value.len() >= 8 {
        let (code, rest) = value.split_at(8);
        match code {
            b"UNICODE\0" => {
                let (from, rest) = match rest {
                    [0xfe, 0xff, rest @ ..] => (&b"UCS-2BE"[..], rest),
                    [0xff, 0xfe, rest @ ..] => (&b"UCS-2LE"[..], rest),
                    _ if motorola => (of.unicode_motorola.as_slice(), rest),
                    _ => (of.unicode_intel.as_slice(), rest),
                };
                return (converted(info, rest, from, &of.unicode), Some(text(code).to_vec()));
            }
            b"ASCII\0\0\0" => {
                name = Some(text(code).to_vec());
                value = rest;
            }
            b"JIS\0\0\0\0\0" => {
                let from = if motorola { &of.jis_motorola } else { &of.jis_intel };
                return (converted(info, rest, from, &of.jis), Some(text(code).to_vec()));
            }
            b"\0\0\0\0\0\0\0\0" => {
                name = Some(b"UNDEFINED".to_vec());
                value = rest;
            }
            _ => {}
        }
    }
    // Some cameras pad the comment with spaces.
    let mut end = value.len();
    while end > 1 && value[end - 1] == b' ' {
        end -= 1;
    }
    (text(&value[..end]).to_vec(), name)
}

/// One of the texts Windows adds, which are in UCS-2.
pub fn unicode(info: &Info, value: &[u8]) -> Vec<u8> {
    let of = &info.encodings;
    let from = if info.motorola == Some(true) { &of.unicode_motorola } else { &of.unicode_intel };
    converted(info, value, from, &of.unicode)
}
