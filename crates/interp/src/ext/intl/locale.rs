//! `Locale` and the `locale_` functions.
//!
//! Ported from php-src `ext/intl/locale/locale_methods.cpp` (PHP 8.6).
//! Licence: Modified BSD License (BSD-3-Clause); see THIRD_PARTY_NOTICES.md.

use super::error::{failed, reset, set_code};
use super::object::default_locale;
use super::{add_methods, argument, argument_value};
use crate::builtin::{Args, Builtin, Handler, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::locale::{self, Part};
use blitz_intl::{utf8, Status, ILLEGAL_ARGUMENT_ERROR};
use blitz_runtime::{Array, Key, Value};
use indexmap::IndexMap;
use std::ffi::CString;
use std::rc::Rc;

/// The longest name, without and with the NUL.
const MAX: usize = 156;
const CAPACITY: usize = 157;

/// The tags of RFC 3066 that are no sum of parts, with what is preferred now.
const GRANDFATHERED: [(&str, Option<&str>); 51] = [
    ("art-lojban", Some("jbo")),
    ("cel-gaulish", None),
    ("en-GB-oed", Some("en-GB-oxendict")),
    ("i-ami", Some("ami")),
    ("i-bnn", Some("bnn")),
    ("i-default", None),
    ("i-enochian", None),
    ("i-hak", Some("hak")),
    ("i-klingon", Some("tlh")),
    ("i-lux", Some("lb")),
    ("i-mingo", None),
    ("i-navajo", Some("nv")),
    ("i-pwn", Some("pwn")),
    ("i-tao", Some("tao")),
    ("i-tay", Some("tay")),
    ("i-tsu", Some("tsu")),
    ("no-bok", Some("nb")),
    ("no-nyn", Some("nn")),
    ("sgn-BE-FR", Some("sfb")),
    ("sgn-BE-NL", Some("vgt")),
    ("sgn-BR", Some("bzs")),
    ("sgn-CH-DE", Some("sgg")),
    ("sgn-CO", Some("csn")),
    ("sgn-DE", Some("gsg")),
    ("sgn-DK", Some("dsl")),
    ("sgn-ES", Some("ssp")),
    ("sgn-FR", Some("fsl")),
    ("sgn-GB", Some("bfi")),
    ("sgn-GR", Some("gss")),
    ("sgn-IE", Some("isg")),
    ("sgn-IT", Some("ise")),
    ("sgn-JP", Some("jsl")),
    ("sgn-MX", Some("mfs")),
    ("sgn-NI", Some("ncs")),
    ("sgn-NL", Some("dse")),
    ("sgn-NO", Some("nsl")),
    ("sgn-PT", Some("psr")),
    ("sgn-SE", Some("swl")),
    ("sgn-US", Some("ase")),
    ("sgn-ZA", Some("sfs")),
    ("zh-cmn", Some("cmn")),
    ("zh-cmn-Hans", Some("cmn-Hans")),
    ("zh-cmn-Hant", Some("cmn-Hant")),
    ("zh-gan", Some("gan")),
    ("zh-guoyu", Some("cmn")),
    ("zh-hakka", Some("hak")),
    ("zh-min", None),
    ("zh-min-nan", Some("nan")),
    ("zh-wuu", Some("wuu")),
    ("zh-xiang", Some("hsn")),
    ("", None),
];

fn grandfathered(name: &[u8]) -> Option<(&'static str, Option<&'static str>)> {
    GRANDFATHERED.iter().copied().find(|(tag, _)| !tag.is_empty() && tag.as_bytes().eq_ignore_ascii_case(name))
}

const SHARED: [(&str, &str, Handler); 22] = [
    ("getDefault", "locale_get_default", |interp, _| Ok(Value::str(default_locale(interp)))),
    ("setDefault", "locale_set_default", set_default),
    ("getPrimaryLanguage", "locale_get_primary_language", |interp, args| value(interp, args, Tag::Language)),
    ("getScript", "locale_get_script", |interp, args| value(interp, args, Tag::Script)),
    ("getRegion", "locale_get_region", |interp, args| value(interp, args, Tag::Region)),
    ("canonicalize", "locale_canonicalize", |interp, args| value(interp, args, Tag::Canonical)),
    ("getKeywords", "locale_get_keywords", keywords),
    ("getDisplayScript", "locale_get_display_script", |interp, args| display(interp, args, Some(Part::Script))),
    ("getDisplayRegion", "locale_get_display_region", |interp, args| display(interp, args, Some(Part::Region))),
    ("getDisplayName", "locale_get_display_name", |interp, args| display(interp, args, None)),
    ("getDisplayLanguage", "locale_get_display_language", |interp, args| {
        display(interp, args, Some(Part::Language))
    }),
    ("getDisplayVariant", "locale_get_display_variant", |interp, args| display(interp, args, Some(Part::Variant))),
    ("getDisplayKeyword", "locale_get_display_keyword", display_keyword),
    ("getDisplayKeywordValue", "locale_get_display_keyword_value", display_keyword_value),
    ("composeLocale", "locale_compose", compose),
    ("parseLocale", "locale_parse", parse),
    ("getAllVariants", "locale_get_all_variants", all_variants),
    ("filterMatches", "locale_filter_matches", filter_matches),
    ("lookup", "locale_lookup", lookup),
    ("acceptFromHttp", "locale_accept_from_http", accept_from_http),
    ("addLikelySubtags", "locale_add_likely_subtags", |interp, args| subtags(interp, args, locale::add_likely_subtags)),
    ("minimizeSubtags", "locale_minimize_subtags", |interp, args| subtags(interp, args, locale::minimize_subtags)),
];

pub(super) fn register(table: &mut Table) {
    for (_, function, handler) in SHARED {
        table.add(function, handler);
    }
    table.add("locale_is_right_to_left", is_right_to_left);
}

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_methods(table, "Locale", &SHARED.map(|(method, _, handler)| (method, handler)));
    add_methods(table, "Locale", &[("isRightToLeft", is_right_to_left)]);
}

/// A string argument that names something to ICU, which takes no NUL.
fn name(interp: &Interp, args: &Args, index: usize) -> Result<Vec<u8>> {
    let name = args.str(index).to_vec();
    if name.contains(&0) {
        return Err(argument_value(interp, args, index, "must not contain any null bytes"));
    }
    Ok(name)
}

/// As `name`, the default locale for an empty one.
fn locale_name(interp: &Interp, args: &Args, index: usize) -> Result<Vec<u8>> {
    let given = name(interp, args, index)?;
    Ok(if given.is_empty() { default_locale(interp) } else { given })
}

fn c(text: &[u8]) -> CString {
    let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
    CString::new(&text[..end]).unwrap_or_default()
}

/// Whether the name is short enough, else the complaint is made.
fn short_enough(interp: &Interp, args: &Args, name: &[u8]) -> Result<bool> {
    if name.len() <= MAX {
        return Ok(true);
    }
    let message = format!("Locale string too long, should be no longer than {MAX} characters");
    refuse(interp, args, ILLEGAL_ARGUMENT_ERROR, &message)?;
    Ok(false)
}

/// Sets the error; the answer is `false`.
fn refuse(interp: &Interp, args: &Args, code: Status, message: &str) -> Result<Value> {
    set_code(interp, code);
    failed(interp, args, None, code, message)
}

fn set_default(interp: &Interp, args: &mut Args) -> Result<Value> {
    let locale = name(interp, args, 0)?;
    let locale = if locale.is_empty() { blitz_intl::default_locale() } else { locale };
    interp.ini.set("intl.default_locale", locale);
    Ok(Value::Bool(true))
}

#[derive(Clone, Copy, PartialEq)]
enum Tag {
    Language,
    Script,
    Region,
    Variant,
    Private,
    Canonical,
}

impl Tag {
    fn name(self) -> &'static str {
        match self {
            Tag::Language => "language",
            Tag::Script => "script",
            Tag::Region => "region",
            Tag::Variant => "variant",
            Tag::Private => "private",
            Tag::Canonical => "canonicalize",
        }
    }
}

/// A part of a name or its canonical form: `None` where it cannot be had,
/// empty where there is none. `parsing` leaves out what follows a singleton.
fn icu_value(name: &[u8], tag: Tag, parsing: bool) -> Option<Vec<u8>> {
    if name.len() > MAX {
        return None;
    }
    let mut name = name;
    if tag != Tag::Canonical {
        if grandfathered(name).is_some() {
            return (tag == Tag::Language).then(|| name.to_vec());
        }
        if parsing {
            match singleton(name) {
                Some(0) => return None,
                Some(at) => name = &name[..at - 1],
                None => {}
            }
        }
    }
    let name = c(name);
    match tag {
        Tag::Language => locale::part(&name, Part::Language),
        Tag::Script => locale::part(&name, Part::Script),
        Tag::Region => locale::part(&name, Part::Region),
        Tag::Variant => locale::part(&name, Part::Variant),
        Tag::Canonical | Tag::Private => locale::canonical_bytes(&name),
    }
    .ok()
}

fn is_separator(byte: u8) -> bool {
    byte == b'_' || byte == b'-'
}

/// Where the first one-letter subtag starts; 0 for a name that starts with
/// one.
fn singleton(name: &[u8]) -> Option<usize> {
    for (i, _) in name.iter().enumerate().filter(|&(_, &byte)| is_separator(byte)) {
        if i == 1 {
            return Some(0);
        }
        if i + 2 < name.len() && is_separator(name[i + 2]) {
            return Some(i + 1);
        }
    }
    None
}

fn value(interp: &Interp, args: &mut Args, tag: Tag) -> Result<Value> {
    reset(interp);
    let name = locale_name(interp, args, 0)?;
    if !short_enough(interp, args, &name)? {
        return Ok(Value::Null);
    }
    match icu_value(&name, tag, false) {
        Some(value) => Ok(Value::str(value)),
        None => {
            refuse(interp, args, 0, &format!("unable to get locale {}", tag.name()))?;
            Ok(Value::Null)
        }
    }
}

/// The locale to say names in.
fn display_locale(interp: &Interp, args: &Args, index: usize) -> Result<CString> {
    Ok(match args.non_null(index) {
        Some(_) => c(&name(interp, args, index)?),
        None => c(&default_locale(interp)),
    })
}

fn shown(interp: &Interp, args: &Args, written: std::result::Result<Vec<u16>, Status>, of: &str) -> Result<Value> {
    match written {
        Ok(units) => match utf8(&units) {
            Ok(bytes) => Ok(Value::str(bytes)),
            Err(code) => refuse(interp, args, code, &format!("error converting display name for {of} to UTF-8")),
        },
        Err(code) => refuse(interp, args, code, &format!("unable to get locale {of}")),
    }
}

fn display(interp: &Interp, args: &mut Args, of: Option<Part>) -> Result<Value> {
    reset(interp);
    let mut name = name(interp, args, 0)?;
    if name.len() > CAPACITY {
        return refuse(interp, args, ILLEGAL_ARGUMENT_ERROR, "name too long");
    }
    if name.is_empty() {
        name = default_locale(interp);
    }
    if of.is_some()
        && let Some((tag, preferred)) = grandfathered(&name)
    {
        if of != Some(Part::Language) {
            return Ok(Value::Bool(false));
        }
        name = preferred.unwrap_or(tag).into();
    }
    let display = display_locale(interp, args, 1)?;
    let written = locale::display(&c(&name), of, &display);
    let of = match of {
        None => "name",
        Some(Part::Language) => "language",
        Some(Part::Script) => "script",
        Some(Part::Region) => "region",
        Some(Part::Variant) => "variant",
    };
    shown(interp, args, written, of)
}

fn display_keyword(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let keyword = c(&name(interp, args, 0)?);
    let display = display_locale(interp, args, 1)?;
    let written = locale::display_keyword(&keyword, &display);
    shown(interp, args, written, "keyword")
}

fn display_keyword_value(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let locale = locale_name(interp, args, 0)?;
    let keyword = c(&name(interp, args, 1)?);
    if args.str(0).len() > CAPACITY {
        return refuse(interp, args, ILLEGAL_ARGUMENT_ERROR, "name too long");
    }
    let display = display_locale(interp, args, 2)?;
    let written = locale::display_keyword_value(&c(&locale), &keyword, &display);
    shown(interp, args, written, "keyword_value")
}

fn keywords(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let locale = locale_name(interp, args, 0)?;
    if !short_enough(interp, args, &locale)? {
        return Ok(Value::Null);
    }
    match locale::keywords(&c(&locale)) {
        Ok(None) => Ok(Value::Null),
        Ok(Some(found)) => {
            let mut out = Array::new();
            for (keyword, value) in found {
                out.set(Key::from_bytes(&keyword), Value::str(value));
            }
            Ok(Value::array(out))
        }
        Err(_) => {
            let message = "Error encountered while getting the keyword value for the keyword";
            refuse(interp, args, ILLEGAL_ARGUMENT_ERROR, message)
        }
    }
}

/// What `composeLocale` has put together so far.
struct Composed<'a> {
    subtags: &'a Array,
    name: Vec<u8>,
}

impl Composed<'_> {
    /// Appends one value; `Err` if it is no string.
    fn append(&mut self, value: &Value, private: bool) -> std::result::Result<(), ()> {
        let Value::String(text) = value else { return Err(()) };
        if private {
            self.name.extend_from_slice(b"_x");
        }
        self.name.push(b'_');
        self.name.extend_from_slice(text);
        Ok(())
    }

    /// The subtags of a kind that may occur several times: one value, an array
    /// of them, or keys numbered from 0 to below `most`.
    fn several(&mut self, key: &str, most: usize) -> std::result::Result<(), ()> {
        let private = key == "private";
        match self.subtags.get_str(key) {
            Some(Value::Array(values)) => {
                for (i, (_, slot)) in values.iter().enumerate() {
                    self.append(&slot.get(), private && i == 0)?;
                }
            }
            Some(value) => self.append(&value, private)?,
            None => {
                let mut first = true;
                for i in 0..most {
                    if let Some(value) = self.subtags.get_str(&format!("{key}{i}")) {
                        self.append(&value, private && first)?;
                        first = false;
                    }
                }
            }
        }
        Ok(())
    }

    fn one(&mut self, key: &str) -> std::result::Result<(), ()> {
        match self.subtags.get_str(key) {
            Some(value) => self.append(&value, false),
            None => Ok(()),
        }
    }
}

fn compose(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let subtags = args.array(0);
    if subtags.is_empty() {
        return Ok(Value::Bool(false));
    }
    let not_a_string = |interp: &Interp, args: &Args| {
        refuse(interp, args, ILLEGAL_ARGUMENT_ERROR, "parameter array element is not a string")
    };
    match subtags.get_str("grandfathered") {
        Some(Value::String(tag)) => return Ok(Value::String(tag)),
        Some(_) => return not_a_string(interp, args),
        None => {}
    }
    let language = match subtags.get_str("language") {
        Some(Value::String(language)) => language.to_vec(),
        Some(_) => return not_a_string(interp, args),
        None => return Err(argument_value(interp, args, 0, "must contain a \"language\" key")),
    };
    let mut composed = Composed { subtags: &subtags, name: language };
    let whole = composed
        .several("extlang", 3)
        .and_then(|()| composed.one("script"))
        .and_then(|()| composed.one("region"))
        .and_then(|()| composed.several("variant", 15))
        .and_then(|()| composed.several("private", 15));
    match whole {
        Ok(()) => Ok(Value::str(composed.name)),
        Err(()) => not_a_string(interp, args),
    }
}

/// What follows `-x-`.
fn private_subtags(name: &[u8]) -> Option<&[u8]> {
    let mut rest = name;
    while let Some(at) = singleton(rest) {
        if matches!(rest.get(at), Some(b'x' | b'X')) {
            return (at + 2 != rest.len()).then(|| rest.get(at + 2..).unwrap_or_default());
        }
        if at + 1 >= rest.len() {
            break;
        }
        rest = &rest[at + 1..];
    }
    None
}

/// The subtags of a list such as the variants: the first, then those up to a
/// singleton.
fn tokens(list: &[u8]) -> Vec<&[u8]> {
    let mut parts = list.split(|&byte| is_separator(byte)).filter(|part| !part.is_empty());
    let first = parts.next();
    first.into_iter().chain(parts.take_while(|part| part.len() > 1)).collect()
}

fn parse(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let name = name(interp, args, 0)?;
    if !short_enough(interp, args, &name)? {
        return Ok(Value::Null);
    }
    let name = if name.is_empty() { default_locale(interp) } else { name };
    let mut out = Array::new();
    if grandfathered(&name).is_some() {
        out.set_str("grandfathered", Value::str(name));
        return Ok(Value::array(out));
    }
    for tag in [Tag::Language, Tag::Script, Tag::Region] {
        if let Some(value) = icu_value(&name, tag, true).filter(|value| !value.is_empty()) {
            out.set_str(tag.name(), Value::str(value));
        }
    }
    let variants = icu_value(&name, Tag::Variant, true);
    let private = private_subtags(&name);
    for (tag, list) in [(Tag::Variant, variants.as_deref()), (Tag::Private, private)] {
        for (i, token) in list.map(tokens).unwrap_or_default().into_iter().enumerate() {
            out.set_str(&format!("{}{i}", tag.name()), Value::str(token.to_vec()));
        }
    }
    Ok(Value::array(out))
}

fn all_variants(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let name = locale_name(interp, args, 0)?;
    if !short_enough(interp, args, &name)? {
        return Ok(Value::Null);
    }
    let mut found = Vec::new();
    if grandfathered(&name).is_none()
        && let Some(variants) = icu_value(&name, Tag::Variant, false)
    {
        found = tokens(&variants).into_iter().map(|token| Value::str(token.to_vec())).collect();
    }
    Ok(Value::array(Array::from_values(found)))
}

/// Lower case with underscores, as names are matched. `None` for an empty one.
fn matchable(name: &[u8]) -> Option<Vec<u8>> {
    (!name.is_empty()).then(|| name.iter().map(|&b| if b == b'-' { b'_' } else { b.to_ascii_lowercase() }).collect())
}

fn filter_matches(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let tag = name(interp, args, 0)?;
    let range = locale_name(interp, args, 1)?;
    if range == b"*" {
        return Ok(Value::Bool(true));
    }
    if !short_enough(interp, args, &range)? || !short_enough(interp, args, &tag)? {
        return Ok(Value::Null);
    }
    let canonical = args.bool(2);
    let (mut tag, mut range) = (tag, range);
    if canonical {
        let Some(found) = icu_value(&range, Tag::Canonical, false).filter(|name| !name.is_empty()) else {
            return refuse(interp, args, 0, "unable to canonicalize loc_range");
        };
        range = found;
        let Some(found) = icu_value(&tag, Tag::Canonical, false).filter(|name| !name.is_empty()) else {
            return refuse(interp, args, 0, "unable to canonicalize lang_tag");
        };
        tag = found;
    }
    let (Some(tag), Some(range)) = (matchable(&tag), matchable(&range)) else { return Ok(Value::Bool(false)) };
    let matches = tag.strip_prefix(range.as_slice()).is_some_and(|rest| {
        rest.first().is_none_or(|&b| is_separator(b) || (canonical && b == b'@'))
    });
    Ok(Value::Bool(matches))
}

/// The length of the name without its last subtag, and without the singleton
/// before that one.
fn shorter(name: &[u8], length: usize) -> Option<usize> {
    let at = (0..length).rev().find(|&i| is_separator(name[i]) || name[i] == b'@')?;
    let at = if at >= 2 && is_separator(name[at - 2]) { at - 2 } else { at };
    (at >= 1).then_some(at)
}

/// The tag of the array that matches the longest start of the range. `Err`
/// says what could not be made canonical.
fn best_match(
    range: &[u8],
    tags: &[Vec<u8>],
    canonical: bool,
) -> std::result::Result<Option<Vec<u8>>, &'static str> {
    const TAG: &str = "unable to canonicalize lang_tag";
    let made = |name: &[u8]| icu_value(name, Tag::Canonical, false).and_then(|found| matchable(&found));
    let mut candidates = Vec::new();
    for tag in tags {
        let mut candidate = matchable(tag).ok_or(TAG)?;
        if canonical {
            candidate = made(&candidate).ok_or(TAG)?;
        }
        candidates.push(candidate);
    }
    let range = if canonical {
        made(range).ok_or("unable to canonicalize loc_range")?
    } else {
        matchable(range).ok_or(TAG)?
    };
    let mut length = Some(range.len());
    while let Some(end) = length {
        if let Some(i) = candidates.iter().position(|candidate| candidate.as_slice() == &range[..end]) {
            return Ok(Some(if canonical { candidates.swap_remove(i) } else { tags[i].clone() }));
        }
        length = shorter(&range, end);
    }
    Ok(None)
}

fn lookup(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let languages = args.array(0);
    let mut range = name(interp, args, 1)?;
    let fallback = args.non_null(3).map(|_| name(interp, args, 3)).transpose()?;
    if range.is_empty() {
        range = fallback.clone().unwrap_or_else(|| default_locale(interp));
    }
    if !short_enough(interp, args, &range)? {
        return Ok(Value::Null);
    }
    let nothing = fallback.map_or_else(|| Value::from(""), Value::str);
    if languages.is_empty() {
        return Ok(nothing);
    }
    let mut tags = Vec::new();
    for (_, slot) in languages.iter() {
        let Value::String(tag) = slot.get() else {
            return Err(interp.type_error(argument(args, 1, "must only contain string values")));
        };
        if tag.contains(&0) {
            return Err(argument_value(interp, args, 1, "must not contain any null bytes"));
        }
        tags.push(tag.to_vec());
    }
    match best_match(&range, &tags, args.bool(2)) {
        Ok(found) => Ok(found.filter(|tag| !tag.is_empty()).map_or(nothing, Value::str)),
        Err(message) => {
            refuse(interp, args, ILLEGAL_ARGUMENT_ERROR, message)?;
            Ok(Value::Null)
        }
    }
}

fn accept_from_http(interp: &Interp, args: &mut Args) -> Result<Value> {
    let header = args.str(0);
    if header.split(|&b| b == b',').any(|fragment| fragment.len() > CAPACITY) {
        return refuse(interp, args, ILLEGAL_ARGUMENT_ERROR, "locale string too long");
    }
    match locale::accept_from_http(&c(&header)) {
        Ok(found) => {
            set_code(interp, 0);
            Ok(found.map_or(Value::Bool(false), Value::str))
        }
        Err(code) => refuse(interp, args, code, "failed to find acceptable locale"),
    }
}

fn subtags(
    interp: &Interp,
    args: &mut Args,
    change: fn(&std::ffi::CStr) -> std::result::Result<Vec<u8>, Status>,
) -> Result<Value> {
    let locale = locale_name(interp, args, 0)?;
    match change(&c(&locale)) {
        Ok(changed) => {
            set_code(interp, 0);
            Ok(Value::str(changed))
        }
        Err(code) => refuse(interp, args, code, "invalid locale"),
    }
}

fn is_right_to_left(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(locale::is_right_to_left(&c(&locale_name(interp, args, 0)?))))
}
