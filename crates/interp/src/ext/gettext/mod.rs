//! The gettext extension on the C library's message catalogues
//! (`blitz-gettext`).
//!
//! Behaviour follows php-src ext/gettext/gettext.c (BSD-3-Clause, The PHP
//! Group and Contributors; see THIRD_PARTY_NOTICES.md).

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::interp::Interp;
use blitz_runtime::Value;
use std::os::unix::ffi::{OsStrExt, OsStringExt};

pub const EXTENSION: Extension = Extension {
    name: "gettext",
    listed: true,
    functions: register,
    methods: |_| {},
    prelude: "",
    constants: "",
    ini: &[],
    owns: |name| {
        matches!(
            name,
            "_" | "textdomain" | "gettext" | "dgettext" | "dcgettext" | "bindtextdomain" | "ngettext" | "dngettext"
                | "dcngettext" | "bind_textdomain_codeset"
        )
    },
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

const MAX_DOMAIN: usize = 1024;
const MAX_MESSAGE: usize = 4096;

fn register(table: &mut Table) {
    table.add("textdomain", textdomain);
    table.add("gettext", gettext);
    table.alias("_", "gettext");
    table.add("dgettext", dgettext);
    table.add("dcgettext", dcgettext);
    table.add("bindtextdomain", bindtextdomain);
    table.add("ngettext", ngettext);
    table.add("dngettext", dngettext);
    table.add("dcngettext", dcngettext);
    table.add("bind_textdomain_codeset", bind_textdomain_codeset);
}

fn check_domain(interp: &Interp, args: &Args, index: usize) -> Result<()> {
    let length = args.str(index).len();
    if length > MAX_DOMAIN {
        return Err(interp.argument_value_error(args, index, "is too long"));
    }
    if length == 0 {
        return Err(interp.argument_value_error(args, index, "must not be empty"));
    }
    Ok(())
}

fn check_messages(interp: &Interp, args: &Args, indexes: &[usize]) -> Result<()> {
    match indexes.iter().find(|&&index| args.str(index).len() > MAX_MESSAGE) {
        Some(&index) => Err(interp.argument_value_error(args, index, "is too long")),
        None => Ok(()),
    }
}

fn category(interp: &Interp, args: &Args, index: usize) -> Result<i32> {
    let category = args.int(index);
    if category == i64::from(blitz_gettext::LC_ALL) {
        return Err(interp.argument_value_error(args, index, "cannot be LC_ALL"));
    }
    Ok(category as i32)
}

fn textdomain(interp: &Interp, args: &mut Args) -> Result<Value> {
    let domain = args.non_null(0).map(|_| args.str(0));
    if let Some(domain) = &domain {
        check_domain(interp, args, 0)?;
        if domain.as_slice() == b"0" {
            return Err(interp.argument_value_error(args, 0, "cannot be zero"));
        }
    }
    match blitz_gettext::current_domain(domain.as_ref().map(|domain| domain.as_slice())) {
        Some(current) => Ok(Value::str(current)),
        None => Err(interp.error("Could not set text domain")),
    }
}

/// The translation of the message at `index`, or else the message itself.
fn translated(args: &Args, domain: Option<&[u8]>, index: usize, category: i32) -> Result<Value> {
    let message = args.str(index);
    Ok(match blitz_gettext::translate(domain, &message, category) {
        Some(translation) => Value::str(translation),
        None => Value::String(message),
    })
}

fn gettext(interp: &Interp, args: &mut Args) -> Result<Value> {
    check_messages(interp, args, &[0])?;
    translated(args, None, 0, blitz_gettext::LC_MESSAGES)
}

fn dgettext(interp: &Interp, args: &mut Args) -> Result<Value> {
    check_domain(interp, args, 0)?;
    check_messages(interp, args, &[1])?;
    translated(args, Some(&args.str(0)), 1, blitz_gettext::LC_MESSAGES)
}

fn dcgettext(interp: &Interp, args: &mut Args) -> Result<Value> {
    check_domain(interp, args, 0)?;
    check_messages(interp, args, &[1])?;
    let category = category(interp, args, 2)?;
    translated(args, Some(&args.str(0)), 1, category)
}

fn ngettext(interp: &Interp, args: &mut Args) -> Result<Value> {
    check_messages(interp, args, &[0, 1])?;
    let count = args.int(2) as u64;
    let found = blitz_gettext::translate_plural(None, &args.str(0), &args.str(1), count, blitz_gettext::LC_MESSAGES);
    Ok(Value::str(found))
}

fn dngettext(interp: &Interp, args: &mut Args) -> Result<Value> {
    check_domain(interp, args, 0)?;
    check_messages(interp, args, &[1, 2])?;
    let count = args.int(3) as u64;
    let (domain, one, many) = (args.str(0), args.str(1), args.str(2));
    let found = blitz_gettext::translate_plural(Some(&domain), &one, &many, count, blitz_gettext::LC_MESSAGES);
    Ok(Value::str(found))
}

fn dcngettext(interp: &Interp, args: &mut Args) -> Result<Value> {
    check_domain(interp, args, 0)?;
    check_messages(interp, args, &[1, 2])?;
    let category = category(interp, args, 4)?;
    let count = args.int(3) as u64;
    let (domain, one, many) = (args.str(0), args.str(1), args.str(2));
    Ok(Value::str(blitz_gettext::translate_plural(Some(&domain), &one, &many, count, category)))
}

fn found(text: Option<Vec<u8>>) -> Value {
    text.map_or(Value::Bool(false), Value::str)
}

fn bindtextdomain(interp: &Interp, args: &mut Args) -> Result<Value> {
    let domain = args.str(0);
    let directory = args.non_null(1).map(|_| args.str(1));
    if domain.contains(&0) {
        return Err(interp.argument_value_error(args, 0, "must not contain any null bytes"));
    }
    if directory.as_ref().is_some_and(|directory| directory.contains(&0)) {
        return Err(interp.argument_value_error(args, 1, "must not contain any null bytes"));
    }
    check_domain(interp, args, 0)?;
    let Some(directory) = directory else {
        return Ok(found(blitz_gettext::bind_directory(&domain, None)));
    };
    // An empty name or "0" is the current directory.
    let path = if directory.is_empty() || directory.as_slice() == b"0" {
        std::env::current_dir()
    } else {
        std::fs::canonicalize(std::ffi::OsStr::from_bytes(&directory))
    };
    let Ok(path) = path else {
        return Ok(Value::Bool(false));
    };
    match blitz_gettext::bind_directory(&domain, Some(&path.into_os_string().into_vec())) {
        Some(bound) => Ok(Value::str(bound)),
        None => Err(interp.error("Could not bind text domain")),
    }
}

fn bind_textdomain_codeset(interp: &Interp, args: &mut Args) -> Result<Value> {
    check_domain(interp, args, 0)?;
    let codeset = args.non_null(1).map(|_| args.str(1));
    Ok(found(blitz_gettext::bind_codeset(&args.str(0), codeset.as_ref().map(|codeset| codeset.as_slice()))))
}
