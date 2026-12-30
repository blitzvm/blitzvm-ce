//! `curl_setopt` and `curl_setopt_array`.
//
// A close port of `_php_curl_setopt` of `ext/curl/interface.c` of php-src 8.6,
// Copyright (c) The PHP Group and Contributors, Modified BSD License (see
// THIRD_PARTY_NOTICES.md). Authors: Sterling Hughes and the PHP Group.

use super::handle::{Handle, Source, Target};
use super::options::{self, Kind};
use super::share::Share;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::standard::file::{basedir, with_stream};
use crate::interp::Interp;
use blitz_curl::Hook;
use blitz_runtime::{convert, Key, Value};

pub mod option {
    pub const RETURNTRANSFER: i64 = 19913;
    pub const SAFE_UPLOAD: i64 = -1;
    pub const PRIVATE: i64 = 10103;
    pub const URL: i64 = 10002;
    pub const FILE: i64 = 10001;
    pub const INFILE: i64 = 10009;
    pub const STDERR: i64 = 10037;
    pub const WRITEHEADER: i64 = 10029;
    pub const WRITEFUNCTION: i64 = 20011;
    pub const HEADERFUNCTION: i64 = 20079;
    pub const READFUNCTION: i64 = 20012;
    pub const SEEKFUNCTION: i64 = 20167;
    pub const PROGRESSFUNCTION: i64 = 20056;
    pub const XFERINFOFUNCTION: i64 = 20219;
    pub const FNMATCH_FUNCTION: i64 = 20200;
    pub const DEBUGFUNCTION: i64 = 20094;
    pub const PREREQFUNCTION: i64 = 20312;
    pub const SSH_HOSTKEYFUNCTION: i64 = 20316;
    pub const POSTFIELDS: i64 = 10015;
    pub const POSTREDIR: i64 = 161;
    pub const SHARE: i64 = 10100;
    pub const BINARYTRANSFER: i64 = 19914;
    pub const DNS_USE_GLOBAL_CACHE: i64 = 91;
    pub const SSL_VERIFYHOST: i64 = 81;
    pub const PROTOCOLS: i64 = 181;
    pub const REDIR_PROTOCOLS: i64 = 182;
    pub const PROTOCOLS_STR: i64 = 10318;
    pub const REDIR_PROTOCOLS_STR: i64 = 10319;
    pub const VERBOSE: i64 = 41;
    pub const NOPROGRESS: i64 = 43;
    pub const DNS_CACHE_TIMEOUT: i64 = 92;
    pub const MAXREDIRS: i64 = 68;
    pub const CAINFO: i64 = 10065;
    pub const HEADER_OUT: i64 = 2;
}

const PROTOCOL_FILE: i64 = 1024;
const ALL_PROTOCOLS: i64 = -1;
const REDIR_POST_ALL: i64 = 7;

pub fn register(table: &mut Table) {
    table.add("curl_setopt", curl_setopt);
    table.add("curl_setopt_array", curl_setopt_array);
}

fn curl_setopt(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, handle) = super::handle::easy(interp, args, 0)?;
    let done = set(interp, args, &handle, args.int(1), args.get(2), false)?;
    Ok(Value::Bool(done))
}

fn curl_setopt_array(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, handle) = super::handle::easy(interp, args, 0)?;
    for (key, slot) in args.array(1).iter() {
        let Key::Int(option) = key else {
            return Err(interp.value_error("curl_setopt_array(): Argument #2 ($options) contains an invalid cURL option"));
        };
        if !set(interp, args, &handle, *option, slot.get(), true)? {
            return Ok(Value::Bool(false));
        }
    }
    Ok(Value::Bool(true))
}

/// The name an option is known by, for messages.
fn name(option: i64) -> &'static str {
    super::EXTENSION
        .constants
        .lines()
        .filter(|line| line.starts_with("CURLOPT_"))
        .find(|line| line.rsplit('\t').next().and_then(|value| value.parse().ok()) == Some(option))
        .and_then(|line| line.split('\t').next())
        .unwrap_or_default()
}

/// A string for libcurl, which takes none with a zero byte.
fn checked(interp: &Interp, args: &Args, option: i64, value: &[u8]) -> Result<()> {
    if value.contains(&0) {
        return Err(interp.value_error(format!(
            "{}(): cURL option {} must not contain any null bytes",
            args.function.name,
            name(option)
        )));
    }
    Ok(())
}

/// Sets `open_basedir`'s limit on the protocols, then the address.
pub fn set_url(interp: &Interp, args: &Args, handle: &Handle, url: &[u8]) -> Result<bool> {
    checked(interp, args, option::URL, url)?;
    if basedir::restricted(interp) {
        handle.easy.set_long(option::PROTOCOLS as i32, ALL_PROTOCOLS & !PROTOCOL_FILE);
    }
    Ok(handle.saved(handle.easy.set_url(url)))
}

fn set(interp: &Interp, args: &Args, handle: &Handle, option: i64, value: Value, in_array: bool) -> Result<bool> {
    let easy = &handle.easy;
    let function = args.function.name.as_str();
    let code = match option {
        option::WRITEFUNCTION => return set_writer(interp, args, handle, option, value, in_array, false),
        option::HEADERFUNCTION => return set_writer(interp, args, handle, option, value, in_array, true),
        option::READFUNCTION => {
            let callable = callable(interp, args, option, value, in_array);
            let mut options = handle.options.borrow_mut();
            options.read = Source::Stream;
            if let Some(target) = callable? {
                options.read = Source::Call(target);
            }
            return Ok(true);
        }
        option::SEEKFUNCTION
        | option::PROGRESSFUNCTION
        | option::XFERINFOFUNCTION
        | option::FNMATCH_FUNCTION
        | option::DEBUGFUNCTION
        | option::PREREQFUNCTION
        | option::SSH_HOSTKEYFUNCTION => {
            let callable = callable(interp, args, option, value, in_array)?;
            let hook = match option {
                option::SEEKFUNCTION => Some(Hook::Seek),
                option::PROGRESSFUNCTION => Some(Hook::Progress),
                option::XFERINFOFUNCTION => Some(Hook::TransferInfo),
                option::FNMATCH_FUNCTION => Some(Hook::Matches),
                option::PREREQFUNCTION => Some(Hook::Connected),
                option::SSH_HOSTKEYFUNCTION => Some(Hook::HostKey),
                _ => None,
            };
            if let Some(hook) = hook {
                easy.hook(hook);
            }
            let mut options = handle.options.borrow_mut();
            let kept = match option {
                option::SEEKFUNCTION => &mut options.seek,
                option::PROGRESSFUNCTION => &mut options.progress,
                option::XFERINFOFUNCTION => &mut options.transfer_info,
                option::FNMATCH_FUNCTION => &mut options.matches,
                option::DEBUGFUNCTION => &mut options.debug,
                option::PREREQFUNCTION => &mut options.connected,
                _ => &mut options.host_key,
            };
            let old = std::mem::replace(kept, callable);
            drop(options);
            drop(old);
            return Ok(true);
        }
        option::SSL_VERIFYHOST => {
            let mut level = convert::to_int(&value);
            if level == 1 {
                interp.notice(format!("{function}(): CURLOPT_SSL_VERIFYHOST no longer accepts the value 1, value 2 will be used instead"))?;
                level = 2;
            }
            easy.set_long(option as i32, level)
        }
        option::SAFE_UPLOAD => {
            if !convert::to_bool(&value) {
                return Err(interp.value_error(format!("{function}(): Disabling safe uploads is no longer supported")));
            }
            0
        }
        option::PRIVATE => {
            let old = handle.options.borrow_mut().private.replace(value);
            drop(old);
            return Ok(true);
        }
        option::URL => {
            let url = interp.to_string(&value)?;
            return set_url(interp, args, handle, &url);
        }
        option::FILE | option::INFILE | option::STDERR | option::WRITEHEADER => {
            return set_stream(interp, args, handle, option, value);
        }
        option::BINARYTRANSFER | option::DNS_USE_GLOBAL_CACHE => 0,
        option::POSTFIELDS => return super::post::set(interp, args, handle, value),
        option::RETURNTRANSFER => {
            handle.options.borrow_mut().write = match convert::to_bool(&value) {
                true => Target::Return,
                false => Target::Output,
            };
            0
        }
        option::POSTREDIR => easy.set_long(option as i32, convert::to_int(&value) & REDIR_POST_ALL),
        option::HEADER_OUT => {
            if handle.options.borrow().debug.is_some() {
                return Err(interp.value_error("CURLINFO_HEADER_OUT option must not be set when the CURLOPT_DEBUGFUNCTION option is set"));
            }
            let wanted = convert::to_bool(&value);
            handle.options.borrow_mut().header_out = wanted;
            easy.set_long(option::VERBOSE as i32, i64::from(wanted))
        }
        option::SHARE => {
            if let Value::Object(object) = &value
                && let Some(share) = object.internal::<Share>()
            {
                easy.set_share(share.share.clone());
            }
            0
        }
        _ => match options::kind(option) {
            Some(Kind::Long) => {
                let number = convert::to_int(&value);
                if (option == option::PROTOCOLS || option == option::REDIR_PROTOCOLS)
                    && basedir::restricted(interp)
                    && number & PROTOCOL_FILE != 0
                {
                    interp.warning(format!("{function}(): CURLPROTO_FILE cannot be activated when an open_basedir is set"))?;
                    return Ok(false);
                }
                easy.set_long(option as i32, number)
            }
            Some(Kind::Offset) => easy.set_long(option as i32, convert::to_int(&value)),
            Some(Kind::Optional) if matches!(value, Value::Null) => easy.set_text(option as i32, None),
            Some(Kind::Text | Kind::Optional) => {
                let text = interp.to_string(&value)?;
                if (option == option::PROTOCOLS_STR || option == option::REDIR_PROTOCOLS_STR)
                    && basedir::restricted(interp)
                {
                    let lower = text.to_ascii_lowercase();
                    if lower.windows(4).any(|w| w == b"file") || lower.windows(3).any(|w| w == b"all") {
                        interp.warning(format!("{function}(): The FILE protocol cannot be activated when an open_basedir is set"))?;
                        return Ok(false);
                    }
                }
                checked(interp, args, option, &text)?;
                easy.set_text(option as i32, Some(&text))
            }
            Some(Kind::Path) => {
                let path = interp.to_string(&value)?;
                // libcurl is given the name that was judged.
                let full = match path.is_empty() {
                    true => Vec::new(),
                    false => match basedir::checked(interp, function, &path)? {
                        Some(full) => full,
                        None => return Ok(false),
                    },
                };
                checked(interp, args, option, &path)?;
                easy.set_text(option as i32, Some(&full))
            }
            Some(Kind::List) => {
                let Value::Array(array) = &value else {
                    return Err(interp.type_error(format!("{function}(): The {} option must have an array value", name(option))));
                };
                let mut lines = Vec::with_capacity(array.len());
                for (_, slot) in array.iter() {
                    let line = interp.to_string(&slot.get())?;
                    checked(interp, args, option, &line)?;
                    lines.push(line.to_vec());
                }
                match easy.set_list(option as i32, &lines) {
                    Some(code) => code,
                    None => {
                        interp.warning(format!("{function}(): Could not build curl_slist"))?;
                        return Ok(false);
                    }
                }
            }
            Some(Kind::Blob) => {
                let data = interp.to_string(&value)?;
                easy.set_blob(option as i32, &data)
            }
            None => {
                let message = match in_array {
                    true => "must contain only valid cURL options",
                    false => "is not a valid cURL option",
                };
                return Err(interp.value_error(format!("{function}(): Argument #2 (${}) {message}", if in_array { "options" } else { "option" })));
            }
        },
    };
    Ok(handle.saved(code))
}

/// A callback, or `None` for `null`.
fn callable(interp: &Interp, args: &Args, option: i64, value: Value, in_array: bool) -> Result<Option<crate::call::callable::Target>> {
    if matches!(value, Value::Null) {
        return Ok(None);
    }
    match interp.resolve_callable(&value)? {
        Ok(target) => Ok(Some(target)),
        Err(reason) => {
            let (number, parameter) = if in_array { (2, "options") } else { (3, "value") };
            Err(interp.type_error(format!(
                "{}(): Argument #{number} (${parameter}) must be a valid callback for option {}, {}",
                args.function.name,
                name(option),
                crate::builtin::callback_reason(&value, &reason)
            )))
        }
    }
}

fn set_writer(interp: &Interp, args: &Args, handle: &Handle, option: i64, value: Value, in_array: bool, header: bool) -> Result<bool> {
    let callable = callable(interp, args, option, value, in_array);
    let mut options = handle.options.borrow_mut();
    let (kept, otherwise) = match header {
        true => (&mut options.header, Target::Ignore),
        false => (&mut options.write, Target::Output),
    };
    let old = std::mem::replace(kept, otherwise);
    if let Ok(Some(target)) = &callable {
        *kept = Target::Call(target.clone());
    }
    drop(options);
    drop(old);
    callable.map(|_| true)
}

/// The options that take a stream.
fn set_stream(interp: &Interp, args: &Args, handle: &Handle, option: i64, value: Value) -> Result<bool> {
    let function = args.function.name.as_str();
    let writable = match &value {
        Value::Null => None,
        Value::Resource(resource) => {
            Some(with_stream(interp, function, "value", Some(resource.clone()), |stream| stream.writable)?)
        }
        _ => return Err(interp.type_error(format!("{function}(): supplied argument is not a valid File-Handle resource"))),
    };
    if option != option::INFILE && writable == Some(false) {
        let named = match option {
            option::FILE => "CURLOPT_FILE",
            option::STDERR => "CURLOPT_STDERR",
            _ => "CURLOPT_WRITEHEADER",
        };
        return Err(interp.value_error(format!("{function}(): The file handle provided for {named} must be writable")));
    }
    let stream = writable.map(|_| value);
    let mut options = handle.options.borrow_mut();
    match option {
        option::FILE => {
            let old = std::mem::replace(&mut options.body_file, stream.clone());
            options.write = stream.map_or(Target::Output, Target::Stream);
            drop(options);
            drop(old);
            return Ok(true);
        }
        option::WRITEHEADER => {
            let old = std::mem::replace(&mut options.header_file, stream.clone());
            options.header = stream.map_or(Target::Ignore, Target::Stream);
            drop(options);
            drop(old);
            return Ok(true);
        }
        option::INFILE => {
            let old = std::mem::replace(&mut options.input, stream);
            drop(options);
            drop(old);
            return Ok(true);
        }
        _ => {
            let old = std::mem::replace(&mut options.error_stream, stream);
            drop(options);
            drop(old);
            return Ok(true);
        }
    }
}
