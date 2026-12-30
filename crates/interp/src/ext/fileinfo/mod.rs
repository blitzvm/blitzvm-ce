//! The fileinfo extension: the type of a file by what is in it.
//!
//! PHP asks libmagic and its database; here the formats web applications meet
//! are recognised by the rules in `detect.rs`, and named as libmagic names
//! them. A database a program names is read and tried by `magic/`. The functions follow php-src ext/fileinfo/fileinfo.c
//! (BSD-3-Clause, The PHP Group and Contributors; see
//! THIRD_PARTY_NOTICES.md).

mod cdf;
mod detect;
mod magic;
mod text;

use crate::builtin::{declared, Args, Builtin, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::ext::standard::file::{basedir, close_stream, open_with_context};
use crate::interp::Interp;
use blitz_runtime::{Object, Value};
use indexmap::IndexMap;
use std::cell::Cell;
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;

pub const EXTENSION: Extension = Extension {
    name: "fileinfo",
    listed: true,
    functions: register,
    methods,
    prelude: include_str!("fileinfo.php"),
    constants: include_str!("constants.tsv"),
    ini: &[],
    owns: |name| name.starts_with("finfo_") || name == "mime_content_type",
    start: |_| Ok(()),
    alter: |_, _, _| Ok(true),
};

const CHECK: i64 = 64;
const MIME_TYPE: i64 = 16;
const MIME_ENCODING: i64 = 1024;
const APPLE: i64 = 2048;
const EXTENSIONS: i64 = 1 << 24;
/// As much of a file as is looked at.
const LIMIT: usize = 7 * 1024 * 1024;
const PATH_MAX: usize = 4096;

/// What a `finfo` object holds.
struct Finfo {
    flags: Cell<i64>,
    /// The program's own rules, in place of the built-in ones.
    database: Option<magic::Database>,
}

fn register(table: &mut Table) {
    table.add("finfo_open", finfo_open);
    table.add("finfo_close", |_, _| Ok(Value::Bool(true)));
    table.add("finfo_set_flags", |interp, args| set_flags(interp, args.object(0), args.int(1)));
    table.add("finfo_file", |interp, args| {
        let object = args.object(0);
        file(interp, args, object, 1)
    });
    table.add("finfo_buffer", |interp, args| {
        let object = args.object(0);
        buffer(interp, args, object, 1)
    });
    table.add("mime_content_type", mime_content_type);
}

fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let methods: [(&str, crate::builtin::Handler); 4] = [
        ("finfo::__construct", construct),
        ("finfo::file", |interp, args| {
            let object = args.this.clone();
            file(interp, args, object, 0)
        }),
        ("finfo::buffer", |interp, args| {
            let object = args.this.clone();
            buffer(interp, args, object, 0)
        }),
        ("finfo::set_flags", |interp, args| set_flags(interp, args.this.clone(), args.int(0))),
    ];
    for (name, handler) in methods {
        table.insert(name.to_string(), Rc::new(declared(name, handler)));
    }
}

/// Makes `object` ready, or gives the warnings that say why not; there may be
/// none.
fn load(interp: &Interp, args: &Args, object: &Object) -> Result<Option<Vec<String>>> {
    let mut rules = None;
    if let Some(database) = args.non_null(1) {
        let database = interp.to_string(&database)?;
        if database.contains(&0) {
            let message = format!("{}(): Argument #2 ($magic_database) must not contain any null bytes", args.function.name);
            return Err(interp.value_error(message));
        }
        if !database.is_empty() {
            let function = &args.function.name;
            // `php_check_open_basedir` says that a path is too long.
            if database.len() >= PATH_MAX {
                let restricted = basedir::restricted(interp);
                let shown = String::from_utf8_lossy(&database);
                let long = format!(
                    "{function}(): File name is longer than the maximum allowed path length on this platform ({PATH_MAX}): {shown}"
                );
                return Ok(Some(if restricted { vec![long] } else { Vec::new() }));
            }
            let Some(full) = basedir::checked(interp, function, &database)? else {
                return Ok(Some(Vec::new()));
            };
            let path = basedir::expand(&database);
            // Under a restriction the file read is the one judged.
            let read_from = match basedir::restricted(interp) {
                true => std::path::PathBuf::from(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(full)),
                false => path.clone(),
            };
            let shown = path.to_string_lossy();
            let Ok(found) = std::fs::metadata(&read_from) else {
                // libmagic looks for the source and the compiled database.
                let missing = format!("{function}(): Failed to open stream: No such file or directory");
                let failed = format!("{function}(): Failed to load magic database at \"{shown}\"");
                return Ok(Some(vec![missing.clone(), missing, failed]));
            };
            // `FILEINFO` flags are libmagic's, among them the one that has it
            // check what it loads.
            if args.int(0) & CHECK != 0 && found.is_file() {
                interp.warning(format!("{function}(): using regular magic file `{shown}'"))?;
            }
            let (read, warnings) = magic::open(&read_from);
            let mut warnings: Vec<String> =
                warnings.into_iter().map(|warning| format!("{function}(): {warning}")).collect();
            let Ok(read) = read else {
                warnings.push(format!("{function}(): Failed to load magic database at \"{shown}\""));
                return Ok(Some(warnings));
            };
            rules = read;
        }
    }
    object.set_internal(Rc::new(Finfo { flags: Cell::new(args.int(0)), database: rules }));
    Ok(None)
}

fn finfo_open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let object = interp.new_internal_object(b"finfo")?;
    Ok(match load(interp, args, &object)? {
        None => Value::Object(object),
        Some(warnings) => {
            for warning in warnings {
                interp.warning(warning)?;
            }
            Value::Bool(false)
        }
    })
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    if let Some(object) = args.this.clone()
        && let Some(warnings) = load(interp, args, &object)?
    {
        // What would be the first warning is thrown.
        let message = warnings.into_iter().next().unwrap_or_else(|| "Constructor failed".to_string());
        return Err(interp.throw_new("Exception", message));
    }
    Ok(Value::Null)
}

fn finfo(interp: &Interp, object: Option<Object>) -> Result<Rc<Finfo>> {
    object.and_then(|o| o.internal::<Finfo>()).ok_or_else(|| interp.error("Invalid finfo object"))
}

fn set_flags(interp: &Interp, object: Option<Object>, flags: i64) -> Result<Value> {
    finfo(interp, object)?.flags.set(flags);
    Ok(Value::Bool(true))
}

/// Whether the whole is a JSON object or array.
fn is_json(interp: &Interp, data: &[u8]) -> Result<bool> {
    let start = data.iter().find(|b| !b.is_ascii_whitespace());
    Ok(matches!(start, Some(b'{' | b'[')) && crate::ext::json::decode::decode(interp, data, 0, 512, false)?.is_ok())
}

/// What the flags ask to be said about the contents, by the program's database
/// if it has one.
fn answer(interp: &Interp, function: &str, data: &[u8], flags: i64, database: Option<&magic::Database>) -> Result<Value> {
    if let Some(database) = database {
        return Ok(match magic::identify(database, data, flags, is_json(interp, data)?) {
            Ok(text) => Value::str(text),
            Err(failure) => {
                interp.warning(format!("{function}(): Failed identify data 0:{failure}"))?;
                Value::Bool(false)
            }
        });
    }
    let found = detect::detect(data, is_json(interp, data)?);
    let text = match (flags & MIME_TYPE != 0, flags & MIME_ENCODING != 0) {
        (true, true) => format!("{}; charset={}", found.mime, found.encoding.mime()),
        (true, false) => found.mime.to_string(),
        (false, true) => found.encoding.mime().to_string(),
        (false, false) if flags & APPLE != 0 => found.apple().to_string(),
        (false, false) if flags & EXTENSIONS != 0 => found.extensions.to_string(),
        (false, false) => found.description,
    };
    Ok(Value::str(text))
}

/// The answer about the file at `path`, or `false` after a warning.
fn about_path(
    interp: &Interp,
    function: &str,
    path: &[u8],
    context: &Value,
    flags: i64,
    database: Option<&magic::Database>,
) -> Result<Value> {
    if std::fs::metadata(std::ffi::OsStr::from_bytes(path)).is_ok_and(|m| m.is_dir()) {
        return Ok(Value::str(match (flags & MIME_TYPE != 0, flags & MIME_ENCODING != 0) {
            (false, true) => "binary",
            _ => "directory",
        }));
    }
    let Some(mut stream) = open_with_context(interp, function, path, b"rb", false, context)? else {
        return Ok(Value::Bool(false));
    };
    // The stream of a folder in an archive says that it is one
    // (`php_zip_ops_stat`).
    if path.starts_with(b"zip://") && path.ends_with(b"/") {
        close_stream(interp, stream)?;
        return Ok(Value::str("directory"));
    }
    let data = stream.read_through(interp, LIMIT);
    close_stream(interp, stream)?;
    answer(interp, function, &data.unwrap_or_default(), flags, database)
}

/// `first` is where the file name is: methods have no object argument.
fn file(interp: &Interp, args: &mut Args, object: Option<Object>, first: usize) -> Result<Value> {
    let finfo = finfo(interp, object)?;
    let path = args.str(first);
    let function = &args.function.name;
    if path.is_empty() {
        let message = format!("{function}(): Argument #{} ($filename) must not be empty", first + 1);
        return Err(interp.value_error(message));
    }
    if path.contains(&0) {
        let message = format!("{function}(): Argument #{} ($filename) must not contain any null bytes", first + 1);
        return Err(interp.value_error(message));
    }
    let flags = match args.int(first + 1) {
        0 => finfo.flags.get(),
        flags => flags,
    };
    about_path(interp, function, &path, &args.get(first + 2), flags, finfo.database.as_ref())
}

fn buffer(interp: &Interp, args: &mut Args, object: Option<Object>, first: usize) -> Result<Value> {
    if args.len() == first + 3 {
        let function = &args.function.name;
        interp.deprecated(format!("{function}(): The $context parameter has no effect for finfo_buffer()"))?;
    }
    let finfo = finfo(interp, object)?;
    let flags = match args.int(first + 1) {
        0 => finfo.flags.get(),
        flags => flags,
    };
    answer(interp, &args.function.name, &args.str(first), flags, finfo.database.as_ref())
}

fn mime_content_type(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "mime_content_type";
    match args.get(0) {
        Value::String(path) if path.is_empty() => {
            Err(interp.value_error(format!("{function}(): Argument #1 ($filename) must not be empty")))
        }
        Value::String(path) if path.contains(&0) => {
            Err(interp.type_error(format!("{function}(): Argument #1 ($filename) must not contain any null bytes")))
        }
        Value::String(path) => about_path(interp, function, &path, &Value::Null, MIME_TYPE, None),
        resource @ Value::Resource(_) => {
            // All of the stream, leaving it where it was.
            let at = interp.call_value(&Value::str("ftell"), vec![resource.clone()])?;
            let whole = vec![resource.clone(), Value::Int(LIMIT as i64), Value::Int(0)];
            let data = interp.call_value(&Value::str("stream_get_contents"), whole)?;
            interp.call_value(&Value::str("fseek"), vec![resource, at])?;
            answer(interp, function, &interp.to_string(&data)?, MIME_TYPE, None)
        }
        other => Err(interp.type_error(format!(
            "{function}(): Argument #1 ($filename) must be of type resource|string, {} given",
            other.type_name()
        ))),
    }
}
