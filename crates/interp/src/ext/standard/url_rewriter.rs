//! The "URL-Rewriter" output handler: `output_add_rewrite_var`, and the
//! session ID that `session.use_trans_sid` puts into links and forms.
//
// A close port of `ext/standard/url_scanner_ex.re` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Sascha Schumann, Yasuo Ohgaki.

use super::strings::encoding::url::{parse, Url};
use super::strings::encoding::url_encode;
use super::strings::html::encode::escape;
use super::strings::html::maps::Flags;
use super::strings::html::Charset;
use crate::ext::session::global_entry;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use crate::output::{Buffer, HANDLER_FINAL, HANDLER_FLUSH, HANDLER_STDFLAGS};
use blitz_runtime::Value;
use std::cell::RefCell;

/// The variables of scripts and those of sessions are rewritten by a handler
/// each.
#[derive(Default)]
pub struct Rewriters {
    output: RefCell<Rewriter>,
    session: RefCell<Rewriter>,
}

impl Rewriters {
    fn of(&self, session: bool) -> &RefCell<Rewriter> {
        if session {
            &self.session
        } else {
            &self.output
        }
    }
}

#[derive(Default)]
struct Rewriter {
    /// Set once the handler was started; it is not started twice.
    active: bool,
    /// What is added to a URL, and what follows a form's opening tag.
    url_app: Vec<u8>,
    form_app: Vec<u8>,
    state: State,
    /// The tag being read, in lower case, and the attribute of it that holds a
    /// URL.
    tag: Vec<u8>,
    wanted: Vec<u8>,
    /// The attribute being read, and whether it is a form's `action`.
    arg: Vec<u8>,
    is_action: bool,
    action: Vec<u8>,
    /// The start of a piece of HTML whose end has not been written yet.
    pending: Vec<u8>,
}

#[derive(Default, Clone, Copy)]
enum State {
    #[default]
    Plain,
    Tag,
    NextArg,
    Arg,
    BeforeValue,
    Value,
}

/// What the settings say, read before a piece of output is rewritten.
struct Settings {
    tags: Vec<(Vec<u8>, Vec<u8>)>,
    hosts: Vec<Vec<u8>>,
    separator: Vec<u8>,
    /// `$_SERVER['HTTP_HOST']` without its port.
    http_host: Option<Vec<u8>>,
}

fn settings(interp: &Interp, session: bool) -> Settings {
    let (tags, hosts) = if session {
        ("session.trans_sid_tags", "session.trans_sid_hosts")
    } else {
        ("url_rewriter.tags", "url_rewriter.hosts")
    };
    let list = |name: &str| interp.ini.get(name).unwrap_or_default();
    let tags = list(tags)
        .split(|&b| b == b',')
        .filter_map(|entry| {
            let at = entry.iter().position(|&b| b == b'=')?;
            Some((entry[..at].to_ascii_lowercase(), entry[at + 1..].to_vec()))
        })
        .collect();
    let hosts =
        list(hosts).split(|&b| b == b',').filter(|h| !h.is_empty()).map(<[u8]>::to_ascii_lowercase).collect();
    let http_host = match global_entry(interp, b"_SERVER", b"HTTP_HOST") {
        Some(Value::String(host)) => Some(host.split(|&b| b == b':').next().unwrap_or_default().to_vec()),
        _ => None,
    };
    Settings { tags, hosts, separator: list("arg_separator.output"), http_host }
}

fn is_web(url: &Url) -> bool {
    url.scheme.as_ref().is_none_or(|s| s.eq_ignore_ascii_case(b"http") || s.eq_ignore_ascii_case(b"https"))
}

/// Appends `url` to `out` with the variables added, if it is one of this site.
fn append_url(out: &mut Vec<u8>, url: &[u8], app: &[u8], settings: &Settings) {
    let Some(parts) = parse(url) else {
        return out.extend_from_slice(url);
    };
    let only_a_mark = parts.fragment.is_some() && url.starts_with(b"#");
    let other_host =
        parts.host.as_ref().is_some_and(|host| !settings.hosts.contains(&host.to_ascii_lowercase()));
    if only_a_mark || !is_web(&parts) || other_host {
        return out.extend_from_slice(url);
    }
    if parts.path.is_none() && parts.query.is_none() && parts.fragment.is_none() {
        out.extend_from_slice(url);
        out.extend_from_slice(b"/?");
        return out.extend_from_slice(app);
    }
    if let Some(scheme) = &parts.scheme {
        out.extend_from_slice(scheme);
        out.extend_from_slice(b"://");
    } else if url.starts_with(b"//") {
        out.extend_from_slice(b"//");
    }
    if let Some(user) = &parts.user {
        out.extend_from_slice(user);
        if let Some(pass) = &parts.pass {
            out.extend_from_slice(pass);
            out.push(b':');
        }
        out.push(b'@');
    }
    if let Some(host) = &parts.host {
        out.extend_from_slice(host);
    }
    if let Some(port) = parts.port.filter(|&p| p != 0) {
        out.extend_from_slice(format!(":{port}").as_bytes());
    }
    if let Some(path) = &parts.path {
        out.extend_from_slice(path);
    }
    out.push(b'?');
    if let Some(query) = &parts.query {
        out.extend_from_slice(query);
        out.extend_from_slice(&settings.separator);
    }
    out.extend_from_slice(app);
    if let Some(fragment) = &parts.fragment {
        out.push(b'#');
        out.extend_from_slice(fragment);
    }
}

/// How many bytes from `at` satisfy `test`.
fn run(text: &[u8], at: usize, test: impl Fn(u8) -> bool) -> usize {
    text[at..].iter().take_while(|&&b| test(b)).count()
}

impl Rewriter {
    /// Whether a form sends to this site.
    fn form_is_local(&self, settings: &Settings) -> bool {
        if self.action.is_empty() {
            return true;
        }
        let Some(url) = parse(&self.action) else {
            return false;
        };
        let Some(host) = url.host.as_ref().filter(|_| is_web(&url)) else {
            return is_web(&url);
        };
        let own = settings.http_host.as_ref().is_some_and(|own| own.eq_ignore_ascii_case(host));
        (settings.hosts.is_empty() && own) || settings.hosts.contains(host)
    }

    fn value(&mut self, out: &mut Vec<u8>, value: &[u8], quote: Option<u8>, settings: &Settings) {
        if self.tag == b"form" && self.is_action {
            self.action = value.to_vec();
        }
        out.extend(quote);
        if self.arg.eq_ignore_ascii_case(&self.wanted) {
            append_url(out, value, &self.url_app, settings);
        } else {
            out.extend_from_slice(value);
        }
        out.extend(quote);
    }

    /// Reads the next token of `text` at `at` and returns where it ends, or
    /// `None` when the text stops before the token does.
    fn token(&mut self, text: &[u8], at: usize, out: &mut Vec<u8>, settings: &Settings) -> Option<usize> {
        let first = *text.get(at)?;
        // The end of a run that the next byte of output could make longer.
        let ending = |test: &dyn Fn(u8) -> bool| Some(at + run(text, at, test)).filter(|&end| end < text.len());
        let mut copy = |end: usize| {
            out.extend_from_slice(&text[at..end]);
            Some(end)
        };
        match self.state {
            State::Plain if first == b'<' => {
                self.state = State::Tag;
                copy(at + 1)
            }
            State::Plain => copy(at + run(text, at, |b| b != b'<')),
            State::Tag => {
                let end = ending(&|b| b.is_ascii_alphabetic() || b == b':')?;
                if end == at {
                    self.state = State::Plain;
                    return copy(at + 1);
                }
                self.tag = text[at..end].to_ascii_lowercase();
                self.state = State::Plain;
                if let Some((_, wanted)) = settings.tags.iter().rev().find(|(tag, _)| *tag == self.tag) {
                    self.wanted = wanted.clone();
                    self.state = State::NextArg;
                }
                copy(end)
            }
            State::NextArg => {
                let slash = usize::from(first == b'/');
                if text.get(at + slash) == Some(&b'>') {
                    let end = at + slash + 1;
                    out.extend_from_slice(&text[at..end]);
                    if !self.form_app.is_empty() && self.tag == b"form" && self.form_is_local(settings) {
                        out.extend_from_slice(&self.form_app);
                    }
                    self.state = State::Plain;
                    return Some(end);
                }
                let blank = |b: u8| matches!(b, b' ' | 0x0b | b'\r' | b'\t' | b'\n');
                if blank(first) {
                    return copy(ending(&blank)?);
                }
                if first.is_ascii_alphabetic() {
                    self.state = State::Arg;
                    return Some(at);
                }
                if slash == 1 && at + 1 == text.len() {
                    return None;
                }
                self.state = State::Plain;
                copy(at + 1)
            }
            State::Arg => {
                if !first.is_ascii_alphabetic() {
                    self.state = State::NextArg;
                    return copy(at + 1);
                }
                let end = ending(&|b| b.is_ascii_alphabetic() || b == b'-')?;
                self.arg = text[at..end].to_vec();
                // As PHP compares it: "act" passes for "action".
                self.is_action = self.tag == b"form" && b"action".starts_with(&self.arg.to_ascii_lowercase());
                self.state = State::BeforeValue;
                copy(end)
            }
            State::BeforeValue => {
                let equals = at + run(text, at, |b| b == b' ');
                if *text.get(equals)? != b'=' {
                    self.state = State::NextArg;
                    return Some(at);
                }
                let end = equals + 1 + run(text, equals + 1, |b| b == b' ');
                if end == text.len() {
                    return None;
                }
                self.state = State::Value;
                copy(end)
            }
            State::Value => {
                if matches!(first, b'"' | b'\'') {
                    let close = at + 1 + run(text, at + 1, |b| b != first && b != b'>');
                    if *text.get(close)? == first {
                        self.state = State::NextArg;
                        self.value(out, &text[at + 1..close], Some(first), settings);
                        return Some(close + 1);
                    }
                }
                let bare = |b: u8| !matches!(b, b' ' | b'\r' | b'\t' | b'\n' | b'>' | b'\'' | b'"');
                self.state = State::NextArg;
                if !bare(first) {
                    return copy(at + 1);
                }
                let Some(end) = ending(&bare) else {
                    self.state = State::Value;
                    return None;
                };
                self.value(out, &text[at..end], None, settings);
                Some(end)
            }
        }
    }

    fn adapt(&mut self, data: &[u8], last: bool, settings: &Settings) -> Vec<u8> {
        let mut text = std::mem::take(&mut self.pending);
        text.extend_from_slice(data);
        if self.url_app.is_empty() {
            return text;
        }
        let mut out = Vec::new();
        let mut at = 0;
        while let Some(end) = self.token(&text, at, &mut out, settings) {
            at = end;
        }
        if last {
            out.extend_from_slice(&text[at..]);
            self.action.clear();
        } else {
            self.pending = text.split_off(at);
        }
        out
    }
}

/// Runs a rewriter's output handler on what was buffered.
pub(crate) fn rewrite(interp: &Interp, session: bool, data: &[u8], mode: i64) -> Vec<u8> {
    let settings = settings(interp, session);
    let last = mode & (HANDLER_FLUSH | HANDLER_FINAL) != 0;
    interp.state::<Rewriters>().of(session).borrow_mut().adapt(data, last, &settings)
}

fn encoded(interp: &Interp, text: &[u8]) -> Vec<u8> {
    // ENT_QUOTES | ENT_SUBSTITUTE.
    let name = interp.ini.get("default_charset").unwrap_or_default();
    escape(text, false, Flags(3 | 8), Charset::from_name(&name).unwrap_or(Charset::Utf8), false)
}

/// Adds a variable, starting the handler the first time.
pub(crate) fn add_var(interp: &Interp, session: bool, name: &[u8], value: &[u8]) {
    let hidden_name = encoded(interp, name);
    let hidden_value = encoded(interp, value);
    let separator = interp.ini.get("arg_separator.output").unwrap_or_default();
    let rewriters = interp.state::<Rewriters>();
    let mut rewriter = rewriters.of(session).borrow_mut();
    if !rewriter.url_app.is_empty() {
        rewriter.url_app.extend_from_slice(&separator);
    }
    rewriter.url_app.extend([url_encode(name, true), b"=".to_vec(), url_encode(value, true)].concat());
    let field = [b"<input type=\"hidden\" name=\"", &hidden_name[..], b"\" value=\"", &hidden_value, b"\" />"];
    rewriter.form_app.extend(field.concat());
    if !rewriter.active {
        rewriter.active = true;
        interp.output.buffers.borrow_mut().push(Buffer {
            data: Vec::new(),
            handler: None,
            rewriter: Some(session),
            native: None,
            name: b"URL-Rewriter".to_vec(),
            chunk_size: 0,
            flags: HANDLER_STDFLAGS,
        });
    }
}

/// Takes one of the session's variables out again.
pub(crate) fn remove_session_var(interp: &Interp, name: &[u8]) {
    let start = [url_encode(name, true), b"=".to_vec()].concat();
    let field = [b"<input type=\"hidden\" name=\"", &encoded(interp, name)[..], b"\" value=\""].concat();
    let separator = interp.ini.get("arg_separator.output").unwrap_or_default();
    let rewriters = interp.state::<Rewriters>();
    let mut rewriter = rewriters.session.borrow_mut();
    let find = |text: &[u8], wanted: &[u8]| text.windows(wanted.len()).position(|w| w == wanted);
    let Some(mut from) = find(&rewriter.url_app, &start) else {
        return;
    };
    let mut end = from + start.len();
    let mut ate_separator = false;
    while end < rewriter.url_app.len() {
        if !separator.is_empty() && rewriter.url_app[end..].starts_with(&separator) {
            end += separator.len();
            ate_separator = true;
            break;
        }
        end += 1;
    }
    if !ate_separator && rewriter.url_app[..from].ends_with(&separator) {
        from -= separator.len();
    }
    rewriter.url_app.drain(from..end);
    if let Some(from) = find(&rewriter.form_app, &field) {
        let after = &rewriter.form_app[from + field.len()..];
        let end = after.iter().position(|&b| b == b'>').map_or(rewriter.form_app.len(), |i| from + field.len() + i + 1);
        rewriter.form_app.drain(from..end);
    }
}

pub fn register(table: &mut Table) {
    table.add("output_add_rewrite_var", output_add_rewrite_var);
    table.add("output_reset_rewrite_vars", output_reset_rewrite_vars);
}

fn output_add_rewrite_var(interp: &Interp, args: &mut Args) -> Result<Value> {
    add_var(interp, false, &args.str(0), &args.str(1));
    Ok(Value::Bool(true))
}

fn output_reset_rewrite_vars(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let rewriters = interp.state::<Rewriters>();
    let mut rewriter = rewriters.output.borrow_mut();
    rewriter.url_app.clear();
    rewriter.form_app.clear();
    Ok(Value::Bool(true))
}
