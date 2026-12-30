//! The configuration options: setting them from a file or an array and
//! reading them back.

use super::{config_loaded, subject, this, Parsed};
use crate::builtin::Args;
use crate::control::Result;
use crate::ext::standard::file::basedir;
use crate::interp::Interp;
use blitz_runtime::convert::to_int;
use blitz_runtime::numeric::{self, Number};
use blitz_runtime::{Array, Key, Value};
use blitz_tidy::{OptionType, Setting, SettingValue};

/// Applies the `$config` argument at `index`: the name of a file or an array
/// of options. `false` when the library refused it (php_tidy_apply_config).
pub(super) fn apply(interp: &Interp, args: &Args, parsed: &Parsed, index: usize) -> Result<bool> {
    let function = &args.function.name;
    match args.non_null(index) {
        None => Ok(true),
        Some(Value::Array(options)) => {
            for (key, slot) in options.iter() {
                let Key::Str(name) = key else {
                    let text = "must be of type array with keys as string";
                    return Err(argument_type_error(interp, args, index, text.as_bytes()));
                };
                if !set(interp, args, parsed, index, name, slot.get())? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Some(_) => {
            let string = args.str(index);
            let path = c_path(&string);
            if !basedir::allowed(interp, function, path)? {
                return Ok(false);
            }
            let status = parsed.document.borrow_mut().load_config(path);
            config_loaded(interp, function, path, status)?;
            Ok(true)
        }
    }
}

/// The configuration file a string names. PHP hands the string to C as it is
/// (php_tidy_apply_config), so the name ends at the first NUL, and that is the
/// name `open_basedir` has to judge.
pub(super) fn c_path(string: &[u8]) -> &[u8] {
    string.split(|&b| b == 0).next().unwrap_or_default()
}

fn argument_type_error(interp: &Interp, args: &Args, index: usize, text: &[u8]) -> crate::control::Unwind {
    let parameter = args.function.params.get(index).map_or("", |p| p.name.as_str());
    let head = format!("{}(): Argument #{} (${parameter}) ", args.function.name, index + 1);
    interp.type_error([head.as_bytes(), text].concat())
}

/// php_tidy_set_tidy_opt.
fn set(interp: &Interp, args: &Args, parsed: &Parsed, index: usize, name: &[u8], value: Value) -> Result<bool> {
    let shown = String::from_utf8_lossy(name);
    let setting = parsed.document.borrow().setting(name);
    let Some(setting) = setting else {
        return Err(interp.argument_value_error(args, index, &format!("Unknown Tidy configuration option \"{shown}\"")));
    };
    if parsed.document.borrow().is_internal(setting) {
        let text = format!("Attempting to set read-only option \"{shown}\"");
        return Err(interp.argument_value_error(args, index, &text));
    }
    match setting.kind {
        OptionType::Text => {
            let text = interp.to_string(&value)?;
            if !parsed.document.borrow_mut().set_text(setting, &text) {
                return Err(refused(interp, args, index, name, &text));
            }
            Ok(true)
        }
        // A number, or the name of one of the choices.
        OptionType::Integer => {
            if !matches!(value, Value::String(_) | Value::Object(_)) {
                return Ok(parsed.document.borrow_mut().set_integer(setting, to_int(&value)));
            }
            let text = interp.to_string(&value)?;
            let number = match numeric::parse(&text) {
                Some(Number::Int(number)) => Some(number),
                Some(Number::Float(number)) => Some(number as i64),
                None => None,
            };
            if let Some(number) = number {
                return Ok(parsed.document.borrow_mut().set_integer(setting, number));
            }
            if !parsed.document.borrow_mut().set_text(setting, &text) {
                return Err(refused(interp, args, index, name, &text));
            }
            Ok(true)
        }
        OptionType::Boolean => Ok(parsed.document.borrow_mut().set_boolean(setting, to_int(&value) != 0)),
    }
}

fn refused(interp: &Interp, args: &Args, index: usize, name: &[u8], value: &[u8]) -> crate::control::Unwind {
    let text = [b"option \"".as_slice(), name, b"\" does not accept \"", value, b"\" as a value"].concat();
    argument_type_error(interp, args, index, &text)
}

/// The option the `$option` argument names.
pub(super) fn named(interp: &Interp, args: &Args, parsed: &Parsed) -> Result<Setting> {
    let (_, index) = subject(args);
    let name = args.str(index);
    let setting = parsed.document.borrow().setting(&name);
    setting.ok_or_else(|| {
        let name = String::from_utf8_lossy(&name);
        interp.argument_value_error(args, index, &format!("is an invalid configuration option, \"{name}\" given"))
    })
}

fn value_of(parsed: &Parsed, setting: Setting) -> Value {
    match parsed.document.borrow().value(setting) {
        SettingValue::Text(text) => Value::str(text),
        SettingValue::Integer(number) => Value::Int(number as i64),
        SettingValue::Boolean(on) => Value::Bool(on),
    }
}

pub(super) fn get_opt(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, parsed) = this(interp, args)?;
    let setting = named(interp, args, &parsed)?;
    Ok(value_of(&parsed, setting))
}

pub(super) fn get_config(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (_, parsed) = this(interp, args)?;
    let settings = parsed.document.borrow().settings();
    let mut config = Array::new();
    for (name, setting) in settings {
        config.set(Key::from_bytes(&name), value_of(&parsed, setting));
    }
    Ok(Value::array(config))
}
