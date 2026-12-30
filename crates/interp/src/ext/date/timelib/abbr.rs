//! Time zone abbreviations. The tables are timelib's `timezonemap.h` and
//! `fallbackmap.h`: name, daylight saving, offset in seconds, zone.
//
// A close port of `parse_date.re` of timelib, Copyright (c) 2015-2023
// Derick Rethans and contributors, under the MIT License (see
// THIRD_PARTY_NOTICES.md).

const TABLE: &str = include_str!("abbreviations.tsv");
const FALLBACK: &str = include_str!("fallback.tsv");

#[derive(Clone, Copy)]
pub struct Abbreviation {
    pub name: &'static str,
    pub dst: i64,
    pub offset: i64,
    /// Empty for the military and other letters without a zone.
    pub zone: &'static str,
}

fn read(line: &'static str) -> Option<Abbreviation> {
    let mut fields = line.split('\t');
    let name = fields.next()?;
    let dst = fields.next()?.parse().ok()?;
    let offset = fields.next()?.parse().ok()?;
    Some(Abbreviation { name, dst, offset, zone: fields.next().unwrap_or_default() })
}

pub fn all() -> impl Iterator<Item = Abbreviation> {
    TABLE.lines().filter_map(read)
}

/// The entry for a name; `offset` -1 takes the first of that name.
pub fn search(word: &[u8], offset: i64, dst: i64) -> Option<Abbreviation> {
    if word.eq_ignore_ascii_case(b"utc") || word.eq_ignore_ascii_case(b"gmt") {
        return Some(Abbreviation { name: "utc", dst: 0, offset: 0, zone: "UTC" });
    }
    let named = || all().filter(|a| a.name.as_bytes().eq_ignore_ascii_case(word));
    if let Some(first) = named().next() {
        if offset == -1 {
            return Some(first);
        }
        return Some(named().find(|a| a.offset == offset).unwrap_or(first));
    }
    FALLBACK.lines().filter_map(read).find(|a| a.offset == offset && a.dst == dst)
}
