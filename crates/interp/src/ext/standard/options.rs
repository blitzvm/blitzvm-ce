//! `getopt`, following `ext/standard/basic_functions.c` and `main/getopt.c`
//! of php-src (see THIRD_PARTY_NOTICES).

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};

pub fn register(table: &mut Table) {
    table.add("getopt", getopt);
}

/// Whether an option takes a value.
#[derive(Clone, Copy, PartialEq)]
enum Takes {
    Nothing,
    Value,
    MayHaveValue,
}

impl Takes {
    /// The name without the `:` or `::` that says so.
    fn split(spec: &[u8]) -> (&[u8], Takes) {
        if let Some(name) = spec.strip_suffix(b"::") {
            (name, Takes::MayHaveValue)
        } else if let Some(name) = spec.strip_suffix(b":") {
            (name, Takes::Value)
        } else {
            (spec, Takes::Nothing)
        }
    }
}

/// The letters of the short option string.
fn letters(spec: &[u8]) -> Vec<(u8, Takes)> {
    let mut letters = Vec::new();
    let mut rest = spec.iter().copied().peekable();
    while let Some(letter) = rest.next() {
        if !letter.is_ascii_alphanumeric() {
            continue;
        }
        let takes = match rest.next_if_eq(&b':') {
            None => Takes::Nothing,
            Some(_) => match rest.next_if_eq(&b':') {
                None => Takes::Value,
                Some(_) => Takes::MayHaveValue,
            },
        };
        letters.push((letter, takes));
    }
    letters
}

/// Adds an option that was found; one given twice has a list of values.
fn found(options: &mut Array, name: &[u8], value: Option<&[u8]>) {
    let value = value.map_or(Value::Bool(false), Value::str);
    let key = Key::from_bytes(name);
    match options.get(&key) {
        None => options.set(key, value),
        Some(Value::Array(list)) => {
            let mut list = (*list).clone();
            list.push(value);
            options.set(key, Value::array(list));
        }
        Some(first) => options.set(key, Value::array(Array::from_values([first, value]))),
    }
}

/// The options at the start of `argv`, and the index of what follows them.
fn parse(argv: &[Vec<u8>], short: &[(u8, Takes)], long: &[(&[u8], Takes)]) -> (Array, usize) {
    let mut options = Array::new();
    let mut next = 1;
    while let Some(argument) = argv.get(next) {
        if argument.len() < 2 || argument[0] != b'-' {
            break;
        }
        next += 1;
        if argument == b"--" {
            break;
        }
        if let Some(named) = argument.strip_prefix(b"--") {
            let equals = named.iter().position(|&b| b == b'=');
            let name = &named[..equals.unwrap_or(named.len())];
            let Some(&(_, takes)) = long.iter().find(|(known, _)| *known == name) else { continue };
            let attached = equals.map(|i| &named[i + 1..]);
            match (takes, attached) {
                (Takes::Nothing, _) => found(&mut options, name, None),
                (_, Some(value)) => found(&mut options, name, Some(value)),
                (Takes::MayHaveValue, None) => found(&mut options, name, None),
                (Takes::Value, None) => {
                    if let Some(value) = argv.get(next) {
                        found(&mut options, name, Some(value));
                        next += 1;
                    }
                }
            }
            continue;
        }
        // Several letters may share one dash.
        let mut at = 1;
        while at < argument.len() {
            let letter = argument[at];
            at += 1;
            if letter == b':' {
                break;
            }
            let Some(&(_, takes)) = short.iter().find(|(known, _)| *known == letter) else { continue };
            if takes == Takes::Nothing {
                found(&mut options, &[letter], None);
                continue;
            }
            // The rest of the argument is the value, or else the next one.
            let attached = &argument[at..];
            if !attached.is_empty() {
                found(&mut options, &[letter], Some(attached.strip_prefix(b"=").unwrap_or(attached)));
            } else if takes == Takes::MayHaveValue {
                found(&mut options, &[letter], None);
            } else if let Some(value) = argv.get(next) {
                found(&mut options, &[letter], Some(value));
                next += 1;
            }
            break;
        }
    }
    (options, next)
}

fn getopt(interp: &Interp, args: &mut Args) -> Result<Value> {
    let argv = interp.command_line();
    let short = letters(&args.str(0));
    let mut specs = Vec::new();
    if args.len() > 1 {
        for (_, slot) in args.array(1).iter() {
            specs.push(interp.to_string(&slot.get())?.to_vec());
        }
    }
    let long: Vec<_> = specs.iter().map(|spec| Takes::split(spec)).collect();
    let (options, next) = parse(&argv, &short, &long);
    if args.len() > 2 {
        let cell = args.cell(2);
        let previous = cell.replace(Value::Int(next as i64));
        drop(previous);
    }
    Ok(Value::array(options))
}
