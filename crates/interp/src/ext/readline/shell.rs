//! The interactive shell of `-a`.
//!
//! Ported from php-src ext/readline/readline_cli.c (BSD-3-Clause, The PHP
//! Group and Contributors; authors Marcus Boerger and Johannes Schlueter; see
//! THIRD_PARTY_NOTICES.md).

use super::{completing, State};
use crate::control::{Result, Unwind};
use crate::errors::E_WARNING;
use crate::interp::Interp;
use crate::output::Pager;
use blitz_edit::Editor;
use blitz_runtime::Value;
use std::os::unix::ffi::{OsStrExt, OsStringExt};

const DEFAULT_PROMPT: &[u8] = br"\b \> ";
const NAME: &[u8] = b"php shell code";

impl Interp {
    /// `php -a`: reads statements and runs each as soon as it is complete.
    /// Returns the exit status.
    pub fn run_shell(&self) -> i32 {
        self.write_stdout(b"Interactive shell\n\n");
        self.run_command(|| shell(self))
    }
}

fn history_file() -> Vec<u8> {
    if let Some(path) = std::env::var_os("PHP_HISTFILE") {
        return path.into_vec();
    }
    let home = std::env::var_os("HOME").unwrap_or_default();
    [home.as_bytes(), b"/.php_history"].concat()
}

fn shell(interp: &Interp) -> Result<()> {
    let editor = super::editor(interp)?;
    let mut shown = prompt(interp, "php", b'>')?;
    interp.run_configured_file("auto_prepend_file")?;
    let history = history_file();
    editor.set_special_prefixes(c"$");
    editor.read_history(Some(&history));
    interp.exit_status.set(0);
    let mut code = Vec::new();
    loop {
        let Some(line) = read_line(interp, editor, &shown)? else {
            break;
        };
        if line == b"exit" || line == b"quit" {
            break;
        }
        if code.is_empty() && line.is_empty() {
            continue;
        }
        // `#name=value` changes a setting.
        if line.first() == Some(&b'#')
            && line.get(1) != Some(&b'[')
            && let Some(at) = line.iter().position(|&b| b == b'=')
        {
            let given = vec![Value::str(line[1..at].to_vec()), Value::str(line[at + 1..].to_vec())];
            interp.call_value(&Value::str(b"ini_set".to_vec()), given)?;
            editor.add_history(&line);
            shown = prompt(interp, "php", b'>')?;
            continue;
        }
        code.extend_from_slice(&line);
        code.push(b'\n');
        if !line.is_empty() {
            editor.add_history(&line);
        }
        let (complete, block, mark) = is_complete(&code, interp.ini.get_bool("short_open_tag"));
        shown = prompt(interp, block, mark)?;
        if !complete {
            continue;
        }
        editor.write_history(Some(&history));
        run(interp, &code)?;
        code.clear();
    }
    Ok(())
}

/// Runs one complete piece of input and reports what it left uncaught.
fn run(interp: &Interp, code: &[u8]) -> Result<()> {
    let pager = interp.ini.get("cli.pager").unwrap_or_default();
    if !pager.is_empty() {
        *interp.output.pager.borrow_mut() = Some(Pager { command: pager, child: None });
    }
    interp.output.last_byte.set(None);
    let source = [b"<?php ".as_slice(), code].concat();
    let ran = match interp.compile(&source, NAME) {
        Ok(unit) => interp.run_script(&unit),
        Err(error) => Err(interp.compile_error(error, NAME)),
    };
    let paged = interp.output.pager.borrow_mut().take();
    let piped = paged.as_ref().is_some_and(|pager| pager.child.is_some());
    if !piped && interp.output.last_byte.get().is_some_and(|last| last != b'\n') {
        interp.echo(b"\n")?;
    }
    // A fatal error or `exit` ends this input only.
    if let Err(Unwind::Throw(exception)) = ran {
        interp.report_uncaught_as(exception, E_WARNING);
    }
    if let Some(pager) = paged {
        pager.close();
    }
    interp.output.last_byte.set(None);
    Ok(())
}

/// One line, completed by the script's completion function if it set one.
fn read_line(interp: &Interp, editor: Editor, shown: &[u8]) -> Result<Option<Vec<u8>>> {
    if interp.state::<State>().completion.borrow().is_some() {
        return completing(interp, |completer| editor.read_line(Some(shown), completer));
    }
    let mut completer = |word: &[u8], _start: usize, _end: usize| {
        let (words, append) = completions(interp, word);
        editor.set_completion_append(append);
        (!words.is_empty()).then_some(words)
    };
    Ok(editor.read_matched(shown, &mut completer))
}

/// The words the shell offers for `text`, and what goes after the one taken.
fn completions(interp: &Interp, text: &[u8]) -> (Vec<Vec<u8>>, u8) {
    let mut found = Vec::new();
    let mut append = 0;
    if let Some(start) = text.strip_prefix(b"$") {
        for name in interp.globals.borrow().keys().filter(|name| name.starts_with(start)) {
            found.push([b"$".as_slice(), name].concat());
        }
        return (found, 0);
    }
    if let Some(start) = text.strip_prefix(b"#")
        && !start.starts_with(b"[")
    {
        for (name, _) in interp.ini.all() {
            if name.as_bytes().starts_with(start) {
                found.push([b"#".as_slice(), name.as_bytes()].concat());
            }
        }
        found.sort();
        return (found, b'=');
    }
    if let Some(at) = text.windows(2).position(|pair| pair == b"::") {
        let (class, member) = (&text[..at], &text[at + 2..]);
        let class = Value::str(class.to_vec());
        for (function, after) in [("get_class_methods", b'('), ("", 0)] {
            let names = if function.is_empty() {
                constants_of(interp, &class)
            } else {
                names_from(interp, function, vec![class.clone()])
            };
            for name in names {
                if starts(&name, member, after == b'(') {
                    found.push([&text[..at], b"::", &name].concat());
                    append = after;
                }
            }
        }
        return (found, append);
    }
    for name in function_names(interp) {
        if starts(&name, text, true) {
            found.push(name);
            append = b'(';
        }
    }
    for (name, _) in interp.constants.borrow().iter() {
        if name.starts_with(text) {
            found.push(name.to_vec());
            append = 0;
        }
    }
    for function in ["get_declared_classes", "get_declared_interfaces"] {
        for name in names_from(interp, function, Vec::new()) {
            if starts(&name, text, true) {
                found.push(name);
                append = 0;
            }
        }
    }
    (found, append)
}

/// Whether the name starts with the word; functions and classes are found
/// however they are written.
fn starts(name: &[u8], word: &[u8], any_case: bool) -> bool {
    name.len() >= word.len()
        && if any_case { name[..word.len()].eq_ignore_ascii_case(word) } else { name.starts_with(word) }
}

/// The strings of the array a built-in function returns; none if it fails.
fn names_from(interp: &Interp, function: &str, args: Vec<Value>) -> Vec<Vec<u8>> {
    let Ok(Value::Array(array)) = interp.call_value(&Value::str(function.as_bytes().to_vec()), args) else {
        return Vec::new();
    };
    array
        .iter()
        .filter_map(|(_, name)| match name.get() {
            Value::String(name) => Some(name.to_vec()),
            _ => None,
        })
        .collect()
}

fn function_names(interp: &Interp) -> Vec<Vec<u8>> {
    let mut names: Vec<Vec<u8>> = interp.builtins.keys().cloned().collect();
    let user = Value::str(b"get_defined_functions".to_vec());
    if let Ok(Value::Array(all)) = interp.call_value(&user, Vec::new())
        && let Some(Value::Array(user)) = all.get_str("user")
    {
        names.extend(user.iter().filter_map(|(_, name)| match name.get() {
            Value::String(name) => Some(name.to_vec()),
            _ => None,
        }));
    }
    names
}

fn constants_of(interp: &Interp, class: &Value) -> Vec<Vec<u8>> {
    let reflect = b"<?php return static fn($class) => class_exists($class) || interface_exists($class)
        ? array_keys((new ReflectionClass($class))->getConstants()) : [];";
    let Ok(reflect) = interp.evaluate_source(reflect) else {
        return Vec::new();
    };
    let Ok(Value::Array(array)) = interp.call_value(&reflect, vec![class.clone()]) else {
        return Vec::new();
    };
    array
        .iter()
        .filter_map(|(_, name)| match name.get() {
            Value::String(name) => Some(name.to_vec()),
            _ => None,
        })
        .collect()
}

/// `cli_get_prompt`: `cli.prompt` with its escapes and the code between
/// backticks replaced.
fn prompt(interp: &Interp, block: &str, mark: u8) -> Result<Vec<u8>> {
    let spec = interp.ini.get("cli.prompt").unwrap_or_else(|| DEFAULT_PROMPT.to_vec());
    let mut shown = Vec::new();
    let mut warned = false;
    let mut at = 0;
    while at < spec.len() {
        match spec[at] {
            b'\\' => {
                let replaced: Option<&[u8]> = match spec.get(at + 1) {
                    Some(b'\\') => Some(b"\\"),
                    Some(b'n') => Some(b"\n"),
                    Some(b't') => Some(b"\t"),
                    Some(b'e') => Some(b"\x1b"),
                    Some(b'v') => Some(b"8.6.1"),
                    Some(b'b') => Some(block.as_bytes()),
                    Some(b'>') => Some(std::slice::from_ref(&mark)),
                    Some(b'`') => Some(b"`"),
                    _ => None,
                };
                match replaced {
                    Some(text) => {
                        shown.extend_from_slice(text);
                        at += 1;
                    }
                    None => shown.push(b'\\'),
                }
            }
            b'`' => {
                if let Some(length) = spec[at + 1..].iter().position(|&b| b == b'`') {
                    shown.extend_from_slice(&printed_by(interp, &spec[at + 1..at + 1 + length])?);
                    at += length + 1;
                }
            }
            byte if byte.is_ascii() => shown.push(byte),
            _ => {
                if !warned {
                    interp.outside_script();
                    interp.warning("prompt contains unsupported unicode characters")?;
                    warned = true;
                }
                shown.push(b'?');
            }
        }
        at += 1;
    }
    Ok(shown)
}

/// What the code of a prompt prints.
fn printed_by(interp: &Interp, code: &[u8]) -> Result<Vec<u8>> {
    let called = |name: &str| interp.call_value(&Value::str(name.as_bytes().to_vec()), Vec::new());
    called("ob_start")?;
    interp.eval_command(code, b"php prompt code")?;
    Ok(match called("ob_get_clean")? {
        Value::String(printed) => printed.to_vec(),
        _ => Vec::new(),
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Inside {
    Code,
    Single,
    SingleEscape,
    Double,
    DoubleEscape,
    LineComment,
    BlockComment,
    HeredocStart,
    Heredoc,
    Outside,
}

/// `cli_is_valid_code`: whether the input is a whole piece of code, and the
/// block name and mark the next prompt shows.
fn is_complete(code: &[u8], short_tags: bool) -> (bool, &'static str, u8) {
    let at = |i: usize| code.get(i).copied().unwrap_or(0);
    let mut valid_end = true;
    let mut before_comment = true;
    let mut braces = 0u32;
    let mut parentheses = 0u32;
    let mut inside = Inside::Code;
    let mut tag: Option<usize> = None;
    let mut tag_length = 0;
    let mut i = 0;
    while i < code.len() {
        let byte = code[i];
        match inside {
            Inside::Code => match byte {
                b'{' => {
                    braces += 1;
                    valid_end = false;
                }
                b'}' => {
                    braces = braces.saturating_sub(1);
                    valid_end = braces == 0;
                }
                b'(' => {
                    parentheses += 1;
                    valid_end = false;
                }
                b')' => {
                    parentheses = parentheses.saturating_sub(1);
                    valid_end = false;
                }
                b';' => valid_end = parentheses == 0 && braces == 0,
                b' ' | b'\r' | b'\n' | b'\t' => {}
                b'\'' => inside = Inside::Single,
                b'"' => inside = Inside::Double,
                b'#' if at(i + 1) == b'[' => valid_end = false,
                b'#' => inside = Inside::LineComment,
                b'/' if at(i + 1) == b'/' => {
                    i += 1;
                    inside = Inside::LineComment;
                }
                b'/' if at(i + 1) == b'*' => {
                    before_comment = valid_end;
                    valid_end = false;
                    inside = Inside::BlockComment;
                    i += 1;
                }
                b'?' if at(i + 1) == b'>' => {
                    i += 1;
                    inside = Inside::Outside;
                }
                b'<' => {
                    valid_end = false;
                    if i + 2 < code.len() && at(i + 1) == b'<' && at(i + 2) == b'<' {
                        i += 2;
                        inside = Inside::HeredocStart;
                        tag = None;
                        tag_length = 0;
                    }
                }
                _ => valid_end = false,
            },
            Inside::Single => match byte {
                b'\\' => inside = Inside::SingleEscape,
                b'\'' => inside = Inside::Code,
                _ => {}
            },
            Inside::SingleEscape => inside = Inside::Single,
            Inside::Double => match byte {
                b'\\' => inside = Inside::DoubleEscape,
                b'"' => inside = Inside::Code,
                _ => {}
            },
            Inside::DoubleEscape => inside = Inside::Double,
            Inside::LineComment => {
                if byte == b'\n' {
                    inside = Inside::Code;
                }
            }
            Inside::BlockComment => {
                if code[i - 1] == b'*' && byte == b'/' {
                    inside = Inside::Code;
                    valid_end = before_comment;
                }
            }
            Inside::HeredocStart => match byte {
                b' ' | b'\t' | b'\'' | b'"' => {}
                b'\r' | b'\n' => inside = if tag.is_some() { Inside::Heredoc } else { Inside::Code },
                _ => {
                    tag.get_or_insert(i);
                    tag_length += 1;
                }
            },
            Inside::Heredoc => {
                // The tag, alone on its line but for indentation.
                let start = tag.unwrap_or(0);
                if i + 1 >= tag_length && code[i + 1 - tag_length..].starts_with(&code[start..start + tag_length]) {
                    let next = at(i + 1);
                    if !(next.is_ascii_alphanumeric() || next == b'_' || next >= 0x80) {
                        let indented = &code[..i + 1 - tag_length];
                        let before = indented.iter().rev().find(|&&b| b != b' ' && b != b'\t');
                        if before == Some(&b'\n') {
                            inside = Inside::Code;
                        }
                    }
                }
            }
            Inside::Outside => {
                if (short_tags && code[i - 1..].starts_with(b"<?")) || (i > 3 && code[i - 4..].starts_with(b"<?php")) {
                    inside = Inside::Code;
                }
            }
        }
        i += 1;
    }
    let (block, mark) = match inside {
        Inside::Single | Inside::SingleEscape => ("php", b'\''),
        Inside::Double | Inside::DoubleEscape => ("php", b'"'),
        Inside::BlockComment => ("/* ", b'>'),
        Inside::Heredoc => ("<<<", b'>'),
        Inside::Outside => ("   ", b'>'),
        _ if parentheses != 0 => ("php", b'('),
        _ if braces != 0 => ("php", b'{'),
        _ => ("php", b'>'),
    };
    (valid_end && braces == 0, block, mark)
}
