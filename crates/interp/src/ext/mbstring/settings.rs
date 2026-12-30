//! What mbstring remembers during a run: the internal encoding, the
//! substitute character, the detection order and the language.
//!
//! Follows `ext/mbstring/mbstring.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause
//! (the `OnUpdate_mbstring_*` handlers, the `php_mb_parse_encoding_*`
//! functions, `mb_language`, `mb_detect_order`, `mb_substitute_character`,
//! `mb_http_input`, `mb_http_output`, `mb_get_info` and `mb_output_handler`).

use super::codec::{encode, Substitute};
use super::encoding::{self, Encoding};
use super::{argument_error, encoding_argument, invalid_encoding, lookup};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use std::cell::{Cell, RefCell};

/// Unset values come from the ini settings.
#[derive(Default)]
struct State {
    internal: Cell<Option<&'static Encoding>>,
    substitute: Cell<Option<Substitute>>,
    /// The character last in use, which `none` does not forget.
    chosen_character: Cell<Option<u32>>,
    detect_order: RefCell<Option<Vec<&'static Encoding>>>,
    language: RefCell<Option<&'static str>>,
    http_output: Cell<Option<&'static Encoding>>,
    illegal_characters: Cell<usize>,
    /// The encoding the last `mb_parse_str` read.
    input_identified: Cell<Option<&'static str>>,
    /// The encodings a request's body, query and cookies were read in.
    source_identified: Cell<[Option<&'static str>; 3]>,
    /// Whether `mb_output_handler` converts, decided when a buffer starts.
    converting_output: Cell<bool>,
}

/// The settings `OnUpdate_mbstring_*` watches, in the order they are set up.
const WATCHED: [&str; 4] =
    ["mbstring.detect_order", "mbstring.http_input", "mbstring.http_output", "mbstring.internal_encoding"];

/// What is said of the settings the run was started with.
pub fn check_given_settings(interp: &Interp) -> Result<()> {
    for name in WATCHED {
        if let Some(value) = interp.ini.configured(name) {
            check_setting(interp, "PHP Startup", name, &value)?;
        }
    }
    // Without `mbstring.http_input` the input encoding is read in its place,
    // which PHP does, and complains of, twice.
    if interp.ini.configured("mbstring.http_input").is_none()
        && let Some(value) = interp.ini.configured("input_encoding")
        && value != b"pass"
        && let Some(unknown) = split_list(&value).iter().find(|name| !add_named(interp, name, &mut Vec::new()))
    {
        let unknown = String::from_utf8_lossy(shown(unknown));
        for _ in 0..2 {
            interp.warning(format!("PHP Startup: INI setting contains invalid encoding \"{unknown}\""))?;
        }
    }
    // (php_mb_zend_encoding_list_parser.)
    if interp.ini.get_bool("zend.multibyte")
        && let Some(value) = interp.ini.configured("zend.script_encoding")
        && let Some(unknown) = split_list(&value).iter().find(|name| !add_named(interp, name, &mut Vec::new()))
    {
        let unknown = String::from_utf8_lossy(shown(unknown));
        interp.warning(format!("PHP Startup: INI setting contains invalid encoding \"{unknown}\""))?;
    }
    Ok(())
}

/// Says what PHP says of a new value for a setting, and whether it is taken.
/// A value that is taken replaces what a function had set.
pub fn check_setting(interp: &Interp, teller: &str, name: &str, value: &[u8]) -> Result<bool> {
    if !WATCHED.contains(&name) {
        return Ok(true);
    }
    if name != "mbstring.detect_order" {
        interp.deprecated(format!("{teller}: Use of {name} is deprecated"))?;
    }
    let state = interp.state::<State>();
    match name {
        "mbstring.internal_encoding" => {
            if !value.is_empty() && encoding::find(value).is_none() {
                let value = String::from_utf8_lossy(value);
                interp.warning(format!("{teller}: Unknown encoding \"{value}\" in ini setting"))?;
            }
            state.internal.set(None);
        }
        "mbstring.http_output" => {
            let taken = value.is_empty() || value == b"pass" || encoding::find(value).is_some();
            if !taken {
                return Ok(false);
            }
            state.http_output.set(None);
        }
        // The list of what arrives; an empty one stands for the default.
        "mbstring.http_input" if value.is_empty() || value == b"pass" => {}
        _ => {
            let mut any = false;
            for part in split_list(value) {
                if !add_named(interp, &part, &mut Vec::new()) {
                    let part = String::from_utf8_lossy(shown(&part));
                    interp.warning(format!("{teller}: INI setting contains invalid encoding \"{part}\""))?;
                    return Ok(false);
                }
                any = true;
            }
            if !any {
                return Ok(false);
            }
            if name == "mbstring.detect_order" {
                state.detect_order.replace(None);
            }
        }
    }
    Ok(true)
}

/// The first of these settings that has a value.
pub(super) fn setting(interp: &Interp, names: &[&str]) -> Vec<u8> {
    names.iter().filter_map(|name| interp.ini.get(name)).find(|v| !v.is_empty()).unwrap_or_default()
}

pub fn internal_encoding(interp: &Interp) -> &'static Encoding {
    interp.state::<State>().internal.get().unwrap_or_else(|| {
        let name = setting(interp, &["mbstring.internal_encoding", "internal_encoding", "default_charset"]);
        encoding::find(&name).unwrap_or(&encoding::UTF_8)
    })
}

pub fn substitute(interp: &Interp) -> Substitute {
    interp.state::<State>().substitute.get().unwrap_or_else(|| {
        let value = setting(interp, &["mbstring.substitute_character"]);
        parse_substitute(&value).unwrap_or(Substitute::Char(u32::from('?')))
    })
}

/// Encodes with the current substitute setting.
pub fn encode_text(interp: &Interp, encoding: &Encoding, text: &[u32]) -> Vec<u8> {
    encode(encoding, text, substitute(interp), &mut 0)
}

/// `encode_text` for a conversion, which `mb_get_info`'s count of illegal
/// characters takes in.
pub fn encode_counted(interp: &Interp, encoding: &Encoding, text: &[u32]) -> Vec<u8> {
    let mut illegal = 0;
    let bytes = encode(encoding, text, substitute(interp), &mut illegal);
    let state = interp.state::<State>();
    state.illegal_characters.set(state.illegal_characters.get() + illegal);
    bytes
}

/// What `auto` in an encoding list stands for, and the default detection
/// order: `php_mb_default_identify_list`, by language.
pub fn auto_list(interp: &Interp) -> Vec<&'static Encoding> {
    language_list(language(interp))
}

/// The list of one language, as printed from PHP itself. PHP's lists for
/// Japanese and Traditional Chinese also name encodings that are not here
/// (`JIS`, `EUC-TW`).
fn language_list(language: &str) -> Vec<&'static Encoding> {
    let more: &[&str] = match language {
        "Japanese" => &["UTF-8", "EUC-JP", "SJIS"],
        "Korean" => &["UTF-8", "EUC-KR", "UHC"],
        "Simplified Chinese" => &["UTF-8", "EUC-CN", "CP936", "GB18030-2022"],
        "Traditional Chinese" => &["UTF-8", "BIG-5"],
        "Russian" => &["UTF-8", "KOI8-R", "Windows-1251", "CP866"],
        "Armenian" => &["UTF-8", "ArmSCII-8"],
        "Turkish" => &["UTF-8", "Windows-1254", "ISO-8859-9"],
        "Ukrainian" => &["UTF-8", "KOI8-U"],
        _ => &["UTF-8"],
    };
    std::iter::once("ASCII").chain(more.iter().copied()).filter_map(|name| encoding::find(name.as_bytes())).collect()
}

pub fn detect_order(interp: &Interp) -> Vec<&'static Encoding> {
    if let Some(order) = interp.state::<State>().detect_order.borrow().clone() {
        return order;
    }
    let value = setting(interp, &["mbstring.detect_order"]);
    let mut order = Vec::new();
    for name in split_list(&value) {
        if !add_named(interp, &name, &mut order) {
            break;
        }
    }
    if order.is_empty() {
        // The default order stays that of the language the run started with.
        let started = interp.ini.initial("mbstring.language").and_then(|name| find_language(&name));
        language_list(started.unwrap_or("neutral"))
    } else {
        order
    }
}

/// Adds what one name of a list stands for; false for an unknown name.
fn add_named(interp: &Interp, name: &[u8], list: &mut Vec<&'static Encoding>) -> bool {
    if name.eq_ignore_ascii_case(b"auto") {
        list.extend(auto_list(interp));
        return true;
    }
    encoding::find(name).map(|found| list.push(found)).is_some()
}

/// The names of a comma separated list, which may be in quotes, as
/// `php_mb_parse_encoding_list` takes them apart.
fn split_list(list: &[u8]) -> Vec<Vec<u8>> {
    if list.is_empty() {
        return Vec::new();
    }
    let inner = list.strip_prefix(b"\"").and_then(|l| l.strip_suffix(b"\""));
    let list = inner.filter(|l| !l.is_empty()).unwrap_or(list);
    let blank = |b: &u8| *b == b' ' || *b == b'\t';
    list.split(|&b| b == b',')
        .map(|name| {
            let start = name.iter().position(|b| !blank(b)).unwrap_or(name.len());
            let end = name.iter().rposition(|b| !blank(b)).map_or(start, |at| at + 1);
            name[start..end].to_vec()
        })
        .collect()
}

/// A name as PHP's messages show it: up to the first NUL byte.
fn shown(name: &[u8]) -> &[u8] {
    name.split(|&b| b == 0).next().unwrap_or_default()
}

/// The encodings of an argument that is a list in a string or an array.
pub fn encoding_list(interp: &Interp, args: &Args, index: usize, value: &Value) -> Result<Vec<&'static Encoding>> {
    let mut list = Vec::new();
    let mut add = |name: &[u8]| {
        if add_named(interp, name, &mut list) {
            return Ok(());
        }
        let mut text = b"contains invalid encoding \"".to_vec();
        text.extend_from_slice(shown(name));
        text.push(b'"');
        Err(argument_error(interp, args, index, text))
    };
    match value {
        // Each item is checked before the next is made a string.
        Value::Array(array) => {
            for item in array.values() {
                add(&interp.to_string(&item)?)?;
            }
        }
        _ => {
            for name in split_list(&interp.to_string(value)?) {
                add(&name)?;
            }
        }
    }
    Ok(list)
}

fn parse_substitute(value: &[u8]) -> Option<Substitute> {
    let is = |word: &str| value.eq_ignore_ascii_case(word.as_bytes());
    if is("none") {
        Some(Substitute::Nothing)
    } else if is("long") {
        Some(Substitute::Long(u32::from('?')))
    } else if is("entity") {
        Some(Substitute::Entity(u32::from('?')))
    } else {
        let code = std::str::from_utf8(value).ok()?.trim().parse().ok()?;
        char::from_u32(code).map(|c| Substitute::Char(c.into()))
    }
}

pub fn register(table: &mut Table) {
    table.add("mb_internal_encoding", mb_internal_encoding);
    table.add("mb_substitute_character", mb_substitute_character);
    table.add("mb_detect_order", mb_detect_order);
    table.add("mb_language", mb_language);
    table.add("mb_http_input", mb_http_input);
    table.add("mb_http_output", mb_http_output);
    table.add("mb_get_info", mb_get_info);
    table.add("mb_list_encodings", mb_list_encodings);
    table.add("mb_encoding_aliases", mb_encoding_aliases);
    table.add("mb_preferred_mime_name", mb_preferred_mime_name);
}

fn name_value(encoding: &Encoding) -> Value {
    Value::str(encoding.name)
}

fn list_value(values: impl IntoIterator<Item = Value>) -> Value {
    Value::array(Array::from_values(values))
}

fn mb_internal_encoding(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.non_null(0).is_none() {
        return Ok(name_value(internal_encoding(interp)));
    }
    let encoding = encoding_argument(interp, args, 0)?;
    interp.state::<State>().internal.set(Some(encoding));
    Ok(Value::Bool(true))
}

fn mb_substitute_character(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(value) = args.non_null(0) else {
        return Ok(match substitute(interp) {
            Substitute::Char(code) => Value::Int(code.into()),
            Substitute::Nothing => Value::str("none"),
            Substitute::Long(_) => Value::str("long"),
            Substitute::Entity(_) => Value::str("entity"),
        });
    };
    let parsed = match value {
        Value::Int(code) => {
            let Some(c) = u32::try_from(code).ok().and_then(char::from_u32) else {
                return Err(argument_error(interp, args, 0, "is not a valid codepoint"));
            };
            Some(Substitute::Char(c.into()))
        }
        _ => parse_substitute(&interp.to_string(&value)?).filter(|s| !matches!(s, Substitute::Char(_))),
    };
    let Some(parsed) = parsed else {
        return Err(argument_error(interp, args, 0, "must be \"none\", \"long\", \"entity\" or a valid codepoint"));
    };
    // The character chosen before still stands for bad input, also after
    // `none` has been chosen in between.
    let state = interp.state::<State>();
    if let Substitute::Char(c) | Substitute::Long(c) | Substitute::Entity(c) = substitute(interp) {
        state.chosen_character.set(Some(c));
    }
    let chosen = state.chosen_character.get().unwrap_or(u32::from('?'));
    let parsed = match parsed {
        Substitute::Long(_) => Substitute::Long(chosen),
        Substitute::Entity(_) => Substitute::Entity(chosen),
        other => other,
    };
    interp.state::<State>().substitute.set(Some(parsed));
    Ok(Value::Bool(true))
}

fn mb_detect_order(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(value) = args.non_null(0) else {
        return Ok(list_value(detect_order(interp).into_iter().map(name_value)));
    };
    let list = encoding_list(interp, args, 0, &value)?;
    if list.is_empty() {
        return Err(argument_error(interp, args, 0, "must specify at least one encoding"));
    }
    *interp.state::<State>().detect_order.borrow_mut() = Some(list);
    Ok(Value::Bool(true))
}

/// The names `mb_language` takes, each with another name for it, if it has
/// one; the first of a pair is what PHP writes back.
const LANGUAGES: [(&str, &str); 13] = [
    ("neutral", ""),
    ("uni", "universal"),
    ("Japanese", "ja"),
    ("Korean", "ko"),
    ("English", "en"),
    ("German", "de"),
    ("German", "Deutsch"),
    ("Simplified Chinese", "zh-cn"),
    ("Traditional Chinese", "zh-tw"),
    ("Russian", "ru"),
    ("Armenian", "hy"),
    ("Turkish", "tr"),
    ("Ukrainian", "ua"),
];

fn find_language(name: &[u8]) -> Option<&'static str> {
    LANGUAGES
        .iter()
        .find(|(full, short)| {
            name.eq_ignore_ascii_case(full.as_bytes())
                || (!short.is_empty() && name.eq_ignore_ascii_case(short.as_bytes()))
        })
        .map(|&(full, _)| full)
}

pub(super) fn language(interp: &Interp) -> &'static str {
    interp
        .state::<State>()
        .language
        .borrow()
        .unwrap_or_else(|| find_language(&setting(interp, &["mbstring.language"])).unwrap_or("neutral"))
}

fn mb_language(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.non_null(0).is_none() {
        return Ok(Value::str(language(interp)));
    }
    let name = args.str(0);
    let Some(found) = find_language(&name) else {
        let mut text = b"must be a valid language, \"".to_vec();
        text.extend_from_slice(&name);
        text.extend_from_slice(b"\" given");
        // PHP goes back to the language of the start.
        *interp.state::<State>().language.borrow_mut() = None;
        interp.ini.restore("mbstring.language");
        return Err(argument_error(interp, args, 0, text));
    };
    *interp.state::<State>().language.borrow_mut() = Some(found);
    Ok(Value::Bool(true))
}

/// The encodings `mbstring.http_input` names, else the input encoding; `None`
/// stands for `pass`.
pub fn input_list(interp: &Interp) -> Vec<Option<&'static Encoding>> {
    let value = setting(interp, &["mbstring.http_input", "input_encoding", "default_charset"]);
    if value == b"pass" {
        return vec![None];
    }
    let mut list = Vec::new();
    for name in split_list(&value) {
        if !add_named(interp, &name, &mut list) {
            return Vec::new();
        }
    }
    list.into_iter().map(Some).collect()
}

/// Where a part of a request's input comes from.
#[derive(Clone, Copy)]
pub(crate) enum Source {
    Post,
    Get,
    Cookie,
}

pub(super) fn set_source_identified(interp: &Interp, source: Source, name: &'static str) {
    let state = interp.state::<State>();
    let mut sources = state.source_identified.get();
    sources[source as usize] = Some(name);
    state.source_identified.set(sources);
}

pub fn set_input_identified(interp: &Interp, name: Option<&'static str>) {
    interp.state::<State>().input_identified.set(name);
}

fn input_identified(interp: &Interp) -> Option<&'static str> {
    interp.state::<State>().input_identified.get()
}

fn input_names(interp: &Interp) -> Vec<&'static str> {
    input_list(interp).into_iter().map(|e| e.map_or("pass", |e| e.name)).collect()
}

fn mb_http_input(interp: &Interp, args: &mut Args) -> Result<Value> {
    let kind = args.non_null(0).map(|_| args.str(0));
    match kind.as_ref().map(|k| k.as_slice()) {
        None => Ok(input_identified(interp).map_or(Value::Bool(false), Value::str)),
        Some(&[kind @ (b'G' | b'g' | b'P' | b'p' | b'C' | b'c')]) => {
            let source = match kind.to_ascii_uppercase() {
                b'P' => Source::Post,
                b'G' => Source::Get,
                _ => Source::Cookie,
            };
            let identified = interp.state::<State>().source_identified.get()[source as usize];
            Ok(identified.map_or(Value::Bool(false), Value::str))
        }
        Some(b"S" | b"s") => Ok(Value::Bool(false)),
        Some(b"I" | b"i") => Ok(list_value(input_names(interp).into_iter().map(Value::str))),
        Some(b"L" | b"l") => {
            let names = input_names(interp);
            Ok(if names.is_empty() { Value::Bool(false) } else { Value::str(names.join(",")) })
        }
        _ => Err(argument_error(interp, args, 0, "must be one of \"G\", \"P\", \"C\", \"S\", \"I\", or \"L\"")),
    }
}

const CONVERTED_TYPES: &str = "^(text/|application/xhtml\\+xml)";

fn conv_mimetypes(interp: &Interp) -> Value {
    let pattern = setting(interp, &["mbstring.http_output_conv_mimetypes"]);
    if pattern.is_empty() {
        Value::str(CONVERTED_TYPES)
    } else {
        Value::str(pattern)
    }
}

/// What `mb_output_handler` does when its buffer starts: it converts a
/// response of a type `mbstring.http_output_conv_mimetypes` matches, or one
/// that has no `Content-Type` yet.
pub fn start_output(interp: &Interp) {
    let header = interp.output.headers.borrow().iter().rev().find_map(|line| {
        let colon = line.iter().position(|&b| b == b':')?;
        line[..colon].eq_ignore_ascii_case(b"content-type").then(|| line[colon + 1..].trim_ascii().to_vec())
    });
    let converts = header.is_none_or(|content_type| {
        let pattern = setting(interp, &["mbstring.http_output_conv_mimetypes"]);
        let pattern = String::from_utf8_lossy(if pattern.is_empty() { CONVERTED_TYPES.as_bytes() } else { &pattern })
            .into_owned();
        regex_automata::meta::Regex::new(&pattern).is_ok_and(|regex| regex.is_match(&content_type))
    });
    interp.state::<State>().converting_output.set(converts);
}

pub fn converts_output(interp: &Interp) -> bool {
    interp.state::<State>().converting_output.get()
}

pub fn http_output(interp: &Interp) -> &'static Encoding {
    interp.state::<State>().http_output.get().unwrap_or_else(|| {
        let name = setting(interp, &["mbstring.http_output", "output_encoding", "default_charset"]);
        if name == b"pass" {
            return &encoding::PASS;
        }
        encoding::find(&name).unwrap_or(&encoding::UTF_8)
    })
}

fn mb_http_output(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.non_null(0).is_none() {
        return Ok(name_value(http_output(interp)));
    }
    let name = args.str(0);
    // `pass` is taken as it is written only.
    let found = if name.as_slice() == b"pass" { Some(&encoding::PASS) } else { lookup(interp, &name)? };
    let Some(encoding) = found else {
        return Err(invalid_encoding(interp, args, 0, &name));
    };
    interp.state::<State>().http_output.set(Some(encoding));
    Ok(Value::Bool(true))
}

fn mb_get_info(interp: &Interp, args: &mut Args) -> Result<Value> {
    let substitute = match substitute(interp) {
        Substitute::Char(code) => Value::Int(code.into()),
        Substitute::Nothing => Value::str("none"),
        Substitute::Long(_) => Value::str("long"),
        Substitute::Entity(_) => Value::str("entity"),
    };
    let illegal = interp.state::<State>().illegal_characters.get();
    let on_off = |name: &str| Value::str(if interp.ini.get_bool(name) { "On" } else { "Off" });
    let (mail_charset, base64_headers, mail_body) = super::mail::carriage(language(interp));
    let http_input = input_identified(interp).map(Value::str);
    let entries = [
        ("internal_encoding", name_value(internal_encoding(interp))),
        ("http_input", http_input.clone().unwrap_or(Value::Null)),
        ("http_output", name_value(http_output(interp))),
        ("http_output_conv_mimetypes", conv_mimetypes(interp)),
        ("mail_charset", Value::str(mail_charset)),
        ("mail_header_encoding", Value::str(if base64_headers { "BASE64" } else { "Quoted-Printable" })),
        ("mail_body_encoding", Value::str(mail_body)),
        ("illegal_chars", Value::Int(illegal as i64)),
        ("encoding_translation", on_off("mbstring.encoding_translation")),
        ("language", Value::str(language(interp))),
        ("detect_order", list_value(detect_order(interp).into_iter().map(name_value))),
        ("substitute_character", substitute),
        ("strict_detection", on_off("mbstring.strict_detection")),
    ];
    let wanted = args.non_null(0).map(|_| args.str(0).to_ascii_lowercase());
    match wanted.as_deref() {
        None | Some(b"all") => {
            let mut info = Array::new();
            for (name, value) in entries {
                // Left out until something has been read.
                if name == "http_input" && http_input.is_none() {
                    continue;
                }
                info.set_str(name, value);
            }
            Ok(Value::array(info))
        }
        Some(wanted) => match entries.into_iter().find(|(name, _)| name.as_bytes() == wanted) {
            Some((_, value)) => Ok(value),
            None => {
                interp.warning("mb_get_info(): argument #1 ($type) must be a valid type")?;
                Ok(Value::Bool(false))
            }
        },
    }
}

fn mb_list_encodings(_: &Interp, _: &mut Args) -> Result<Value> {
    Ok(list_value(encoding::ALL.iter().map(|e| name_value(e))))
}

fn mb_encoding_aliases(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 0)?;
    Ok(list_value(encoding.aliases.iter().map(|&alias| Value::str(alias))))
}

fn mb_preferred_mime_name(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = encoding_argument(interp, args, 0)?;
    if encoding.mime.is_empty() {
        let text = format!("mb_preferred_mime_name(): No MIME preferred name corresponding to \"{}\"", encoding.name);
        interp.warning(text)?;
        return Ok(Value::Bool(false));
    }
    Ok(Value::str(encoding.mime))
}
