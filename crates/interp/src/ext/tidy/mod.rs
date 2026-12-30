//! The tidy extension: checking and repairing HTML with libtidy, which is
//! loaded when the program runs. Without it the extension is not there.
//!
//! Behaviour and messages follow php-src ext/tidy/tidy.c (BSD-3-Clause, The
//! PHP Group and Contributors; see THIRD_PARTY_NOTICES.md).

mod node;
mod options;
mod output;

use crate::builtin::{declared, Args, Builtin, Handler, Table};
use crate::control::Result;
use crate::ext::optional::Extension;
use crate::ext::standard::file::{basedir, check_path, read_file};
use crate::interp::Interp;
use blitz_runtime::object::Scalar;
use blitz_runtime::{Key, Object, Str, Value};
use blitz_tidy::Document;
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

pub use output::{is_handler, start_handler};

pub const EXTENSION: Extension = Extension {
    name: "tidy",
    listed: true,
    functions: register,
    methods,
    prelude: include_str!("tidy.php"),
    constants: include_str!("constants.tsv"),
    ini: &[("tidy.default_config", ""), ("tidy.clean_output", "0")],
    owns: |name| name.starts_with("tidy_"),
    start: output::start,
    alter: output::alter,
};

/// What a `tidy` object and the nodes taken from it share.
struct Parsed {
    document: RefCell<Document>,
    /// Something has been parsed.
    initialized: Cell<bool>,
}

fn register(table: &mut Table) {
    let list: [(&str, Handler); 24] = [
        ("tidy_parse_string", parse_string),
        ("tidy_parse_file", parse_file),
        ("tidy_repair_string", repair_string),
        ("tidy_repair_file", repair_file),
        ("tidy_get_error_buffer", get_error_buffer),
        ("tidy_get_output", get_output),
        ("tidy_clean_repair", clean_repair),
        ("tidy_diagnose", diagnose),
        ("tidy_get_release", get_release),
        ("tidy_get_opt_doc", get_opt_doc),
        ("tidy_get_config", options::get_config),
        ("tidy_getopt", options::get_opt),
        ("tidy_get_status", |interp, args| number(interp, args, Document::status)),
        ("tidy_get_html_ver", |interp, args| Ok(Value::Int(initialized(interp, args)?.document.borrow().html_version()))),
        ("tidy_is_xhtml", |interp, args| Ok(Value::Bool(initialized(interp, args)?.document.borrow().is_xhtml()))),
        ("tidy_is_xml", |interp, args| Ok(Value::Bool(initialized(interp, args)?.document.borrow().is_xml()))),
        ("tidy_error_count", |interp, args| number(interp, args, Document::error_count)),
        ("tidy_warning_count", |interp, args| number(interp, args, Document::warning_count)),
        ("tidy_access_count", |interp, args| number(interp, args, Document::access_count)),
        ("tidy_config_count", |interp, args| number(interp, args, Document::config_count)),
        ("tidy_get_root", |interp, args| tree_node(interp, args, Document::root)),
        ("tidy_get_html", |interp, args| tree_node(interp, args, Document::html)),
        ("tidy_get_head", |interp, args| tree_node(interp, args, Document::head)),
        ("tidy_get_body", |interp, args| tree_node(interp, args, Document::body)),
    ];
    for (name, handler) in list {
        table.add(name, handler);
    }
}

fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let list: [(&str, Handler); 20] = [
        ("__construct", construct),
        ("getOpt", options::get_opt),
        ("cleanRepair", clean_repair),
        ("parseFile", method_parse_file),
        ("parseString", method_parse_string),
        ("repairString", repair_string),
        ("repairFile", repair_file),
        ("diagnose", diagnose),
        ("getRelease", get_release),
        ("getConfig", options::get_config),
        ("getStatus", |interp, args| number(interp, args, Document::status)),
        ("getHtmlVer", |interp, args| Ok(Value::Int(initialized(interp, args)?.document.borrow().html_version()))),
        ("getOptDoc", get_opt_doc),
        ("isXhtml", |interp, args| Ok(Value::Bool(initialized(interp, args)?.document.borrow().is_xhtml()))),
        ("isXml", |interp, args| Ok(Value::Bool(initialized(interp, args)?.document.borrow().is_xml()))),
        ("root", |interp, args| tree_node(interp, args, Document::root)),
        ("head", |interp, args| tree_node(interp, args, Document::head)),
        ("html", |interp, args| tree_node(interp, args, Document::html)),
        ("body", |interp, args| tree_node(interp, args, Document::body)),
        ("__toString", to_string),
    ];
    for (name, handler) in list {
        let name = format!("tidy::{name}");
        table.insert(name.clone(), Rc::new(declared(&name, handler)));
    }
    node::methods(table);
}

/// A new document with the settings every one starts with.
fn new_document(interp: &Interp, function: &str) -> Result<Document> {
    let Some(mut document) = Document::new() else {
        return Err(interp.fatal(format!("{function}(): Could not set Tidy error buffer")));
    };
    for (name, value) in [(b"force-output".as_slice(), true), (b"tidy-mark", false)] {
        if let Some(setting) = document.setting(name) {
            document.set_boolean(setting, value);
        }
    }
    let config = interp.ini.get("tidy.default_config").unwrap_or_default();
    if !config.is_empty() {
        let status = document.load_config(&config);
        config_loaded(interp, function, &config, status)?;
    }
    Ok(document)
}

/// What is said about a configuration file (php_tidy_load_config).
fn config_loaded(interp: &Interp, function: &str, path: &[u8], status: i32) -> Result<()> {
    let path = String::from_utf8_lossy(path);
    if status < 0 {
        interp.warning(format!("{function}(): Could not load the Tidy configuration file \"{path}\""))?;
    } else if status > 0 {
        interp.notice(format!("{function}(): There were errors while parsing the Tidy configuration file \"{path}\""))?;
    }
    Ok(())
}

/// What the object holds, made when it is first needed.
fn parsed_of(interp: &Interp, function: &str, object: &Object) -> Result<Rc<Parsed>> {
    if let Some(parsed) = object.internal::<Parsed>() {
        return Ok(parsed);
    }
    let document = new_document(interp, function)?;
    let parsed = Rc::new(Parsed { document: RefCell::new(document), initialized: Cell::new(false) });
    object.set_internal(Rc::clone(&parsed) as Rc<dyn std::any::Any>);
    object.set_scalar(cast);
    Ok(parsed)
}

/// As a number the object is 0, as a condition true.
fn cast(_: &Object, wanted: Scalar) -> Option<Value> {
    Some(match wanted {
        Scalar::Bool => Value::Bool(true),
        // Read from the text, as for the other numbers.
        Scalar::Int => return None,
        Scalar::Text => Value::str(b"0".to_vec()),
    })
}

/// The object a method is called on, or a function is given first, and where
/// the other arguments begin.
fn subject(args: &Args) -> (Object, usize) {
    match &args.this {
        Some(object) => (object.clone(), 0),
        None => (args.object(0).expect("the stub requires a tidy object"), 1),
    }
}

fn this(interp: &Interp, args: &Args) -> Result<(Object, Rc<Parsed>)> {
    let (object, _) = subject(args);
    let parsed = parsed_of(interp, &args.function.name, &object)?;
    Ok((object, parsed))
}

fn initialized(interp: &Interp, args: &Args) -> Result<Rc<Parsed>> {
    let (_, parsed) = this(interp, args)?;
    if !parsed.initialized.get() {
        return Err(interp.error("tidy object is not initialized"));
    }
    Ok(parsed)
}

fn number(interp: &Interp, args: &mut Args, read: fn(&Document) -> i64) -> Result<Value> {
    let (_, parsed) = this(interp, args)?;
    let number = read(&parsed.document.borrow());
    Ok(Value::Int(number))
}

fn tree_node(interp: &Interp, args: &mut Args, find: fn(&Document) -> Option<blitz_tidy::Node>) -> Result<Value> {
    let (_, parsed) = this(interp, args)?;
    let found = find(&parsed.document.borrow());
    match found {
        Some(found) => node::object(interp, &parsed, found),
        None => Ok(Value::Null),
    }
}

/// All but the last byte: the NUL or newline the library ends a text with.
fn chopped(mut bytes: Vec<u8>) -> Vec<u8> {
    bytes.pop();
    bytes
}

fn set_property(object: &Object, name: &str, value: Value) {
    let key = Key::from_bytes(name.as_bytes());
    let old = object.props.borrow().get(&key);
    object.props.borrow_mut().set(key, value);
    drop(old);
}

/// `value` and `errorBuffer` after the document changed.
fn update_properties(object: &Object, parsed: &Parsed) {
    let (output, errors) = {
        let mut document = parsed.document.borrow_mut();
        (document.save(), document.errors())
    };
    if !output.is_empty() {
        set_property(object, "value", Value::str(chopped(output)));
    }
    if let Some(errors) = errors.filter(|errors| !errors.is_empty()) {
        set_property(object, "errorBuffer", Value::str(chopped(errors)));
    }
}

/// Parses `data`; `false` after the warning that says why not.
fn parse(
    interp: &Interp,
    function: &str,
    object: &Object,
    parsed: &Parsed,
    data: &[u8],
    encoding: Option<Str>,
) -> Result<bool> {
    if let Some(encoding) = encoding
        && !set_encoding(interp, function, &mut parsed.document.borrow_mut(), &encoding)?
    {
        return Ok(false);
    }
    parsed.initialized.set(true);
    if !parsed.document.borrow_mut().parse(data) {
        parse_failed(interp, function, &parsed.document.borrow())?;
        return Ok(false);
    }
    update_properties(object, parsed);
    Ok(true)
}

fn set_encoding(interp: &Interp, function: &str, document: &mut Document, encoding: &[u8]) -> Result<bool> {
    let known = document.set_encoding(encoding);
    if !known {
        let encoding = String::from_utf8_lossy(encoding);
        interp.warning(format!("{function}(): Could not set encoding \"{encoding}\""))?;
    }
    Ok(known)
}

fn parse_failed(interp: &Interp, function: &str, document: &Document) -> Result<()> {
    let errors = document.errors().unwrap_or_default();
    let text = errors.split(|&b| b == 0).next().unwrap_or_default();
    interp.warning([function.as_bytes(), b"(): ", text].concat())
}

/// An optional encoding argument.
fn encoding(args: &Args, index: usize) -> Option<Str> {
    args.non_null(index).map(|_| args.str(index))
}

fn too_long(interp: &Interp, data: &[u8]) -> Result<()> {
    if u32::try_from(data.len()).is_err() {
        return Err(interp.value_error("File content is too long"));
    }
    Ok(())
}

fn parse_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "tidy_parse_string";
    let data = args.str(0);
    too_long(interp, &data)?;
    let object = interp.new_internal_object(b"tidy")?;
    let parsed = parsed_of(interp, function, &object)?;
    let good = options::apply(interp, args, &parsed, 1)?
        && parse(interp, function, &object, &parsed, &data, encoding(args, 2))?;
    Ok(if good { Value::Object(object) } else { Value::Bool(false) })
}

/// The file the first argument names, or `None`. It is opened without error
/// reporting (php_tidy_file_to_mem); only `open_basedir` still speaks. With
/// `say`, a warning tells that it cannot be loaded.
fn contents(interp: &Interp, args: &Args, include_path: bool, say: bool) -> Result<Option<Vec<u8>>> {
    let function = args.function.name.clone();
    let path = args.str(0);
    check_path(interp, &function, 1, "filename", &path)?;
    let plain = !path.windows(3).any(|w| w == b"://");
    let shut_out = plain && !include_path && !path.is_empty() && !basedir::allowed(interp, &function, &path)?;
    let contents = match shut_out {
        true => None,
        false => interp.silenced(|| read_file(interp, &function, &path, include_path))?,
    };
    if contents.is_none() && say {
        let path = String::from_utf8_lossy(&path);
        let using = if include_path { " (using include path)" } else { "" };
        interp.warning(format!("{function}(): Cannot load \"{path}\" into memory{using}"))?;
    }
    Ok(contents)
}

fn parse_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let function = "tidy_parse_file";
    let Some(data) = contents(interp, args, args.bool(3), true)? else {
        return Ok(Value::Bool(false));
    };
    too_long(interp, &data)?;
    let object = interp.new_internal_object(b"tidy")?;
    let parsed = parsed_of(interp, function, &object)?;
    let good = options::apply(interp, args, &parsed, 1)?
        && parse(interp, function, &object, &parsed, &data, encoding(args, 2))?;
    Ok(if good { Value::Object(object) } else { Value::Bool(false) })
}

fn construct(interp: &Interp, args: &mut Args) -> Result<Value> {
    // The object is made before the constructor runs, so what its default
    // configuration file has to say is not said by the constructor.
    let (object, _) = subject(args);
    let parsed = parsed_of(interp, "main", &object)?;
    if args.non_null(0).is_none() {
        return Ok(Value::Null);
    }
    let function = args.function.name.clone();
    let include_path = args.bool(3);
    let Some(data) = contents(interp, args, include_path, false)? else {
        let path = String::from_utf8_lossy(&args.str(0)).into_owned();
        let using = if include_path { " (using include path)" } else { "" };
        return Err(interp.throw_new("Exception", format!("Cannot load \"{path}\" into memory{using}")));
    };
    too_long(interp, &data)?;
    // A configuration file that cannot be loaded is thrown, not warned about.
    if let Some(Value::String(string)) = args.non_null(1) {
        let path = options::c_path(&string);
        let setting = interp.ini.get("open_basedir").unwrap_or_default();
        if !setting.is_empty() && !basedir::within(&setting, path) {
            let message = format!(
                "{function}(): open_basedir restriction in effect. File({}) is not within the allowed path(s): ({})",
                String::from_utf8_lossy(path),
                String::from_utf8_lossy(&setting)
            );
            return Err(interp.throw_new("Exception", message));
        }
        let status = parsed.document.borrow_mut().load_config(path);
        if status < 0 {
            let path = String::from_utf8_lossy(path);
            let message = format!("{function}(): Could not load the Tidy configuration file \"{path}\"");
            return Err(interp.throw_new("Exception", message));
        }
        config_loaded(interp, &function, path, status)?;
    } else {
        options::apply(interp, args, &parsed, 1)?;
    }
    parse(interp, &function, &object, &parsed, &data, encoding(args, 2))?;
    Ok(Value::Null)
}

fn method_parse_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, parsed) = this(interp, args)?;
    let Some(data) = contents(interp, args, args.bool(3), true)? else {
        return Ok(Value::Bool(false));
    };
    too_long(interp, &data)?;
    let function = args.function.name.clone();
    let good = options::apply(interp, args, &parsed, 1)?
        && parse(interp, &function, &object, &parsed, &data, encoding(args, 2))?;
    Ok(Value::Bool(good))
}

fn method_parse_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, parsed) = this(interp, args)?;
    let data = args.str(0);
    too_long(interp, &data)?;
    let function = args.function.name.clone();
    let good = options::apply(interp, args, &parsed, 1)?
        && parse(interp, &function, &object, &parsed, &data, encoding(args, 2))?;
    Ok(Value::Bool(good))
}

/// Parses, repairs and writes out in one go (php_tidy_quick_repair). A setting
/// or an encoding that is refused does not stop it.
fn repair(interp: &Interp, args: &mut Args, data: &[u8]) -> Result<Value> {
    too_long(interp, data)?;
    let function = args.function.name.clone();
    let parsed = Parsed { document: RefCell::new(new_document(interp, &function)?), initialized: Cell::new(false) };
    if options::apply(interp, args, &parsed, 1)?
        && let Some(encoding) = encoding(args, 2).filter(|encoding| !encoding.is_empty())
    {
        set_encoding(interp, &function, &mut parsed.document.borrow_mut(), &encoding)?;
    }
    if !parsed.document.borrow_mut().parse(data) {
        parse_failed(interp, &function, &parsed.document.borrow())?;
        return Ok(Value::Bool(false));
    }
    let mut document = parsed.document.borrow_mut();
    Ok(match document.clean_and_repair() {
        true => Value::str(chopped(document.save())),
        false => Value::Bool(false),
    })
}

fn repair_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(0);
    repair(interp, args, &data)
}

fn repair_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    match contents(interp, args, args.bool(3), false)? {
        Some(data) if u32::try_from(data.len()).is_err() => {
            Err(interp.argument_value_error(args, 0, "File content is too long"))
        }
        Some(data) => repair(interp, args, &data),
        None => Ok(Value::Bool(false)),
    }
}

fn get_error_buffer(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, parsed) = this(interp, args)?;
    let errors = parsed.document.borrow().errors();
    Ok(errors.map_or(Value::Bool(false), |errors| Value::str(chopped(errors))))
}

fn get_output(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, parsed) = this(interp, args)?;
    let output = parsed.document.borrow_mut().save();
    Ok(Value::str(chopped(output)))
}

/// `(string)` of a document: what it writes out.
fn to_string(interp: &Interp, args: &mut Args) -> Result<Value> {
    get_output(interp, args)
}

fn clean_repair(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, parsed) = this(interp, args)?;
    let good = parsed.document.borrow_mut().clean_and_repair();
    if good {
        update_properties(&object, &parsed);
    }
    Ok(Value::Bool(good))
}

fn diagnose(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, parsed) = this(interp, args)?;
    let good = parsed.initialized.get() && parsed.document.borrow_mut().run_diagnostics();
    if good {
        update_properties(&object, &parsed);
    }
    Ok(Value::Bool(good))
}

fn get_release(_: &Interp, _: &mut Args) -> Result<Value> {
    Ok(Value::str(blitz_tidy::release_date()))
}

fn get_opt_doc(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, parsed) = this(interp, args)?;
    let setting = options::named(interp, args, &parsed)?;
    let description = parsed.document.borrow().description(setting);
    Ok(description.map_or(Value::Bool(false), Value::str))
}
