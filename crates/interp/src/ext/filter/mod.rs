//! A close port of php-src 8.6 ext/filter (BSD-3-Clause, The PHP Group and
//! Contributors), filter.c.

mod flags;
mod sanitize;
mod validate;

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::ext::standard::file::uri_parser::UriParser;
use crate::ext::standard::strings::encoding::url::Url;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Slot, Value};
use flags::*;
use std::rc::Rc;

pub const PRELUDE: &str = "<?php
namespace Filter;
class FilterException extends \\Exception {}
class FilterFailedException extends FilterException {}
";

const DEFAULT: i64 = 516;
const CALLBACK: i64 = 1024;

/// The filters by name, in PHP's order.
const FILTERS: [(&str, i64); 21] = [
    ("int", 257),
    ("boolean", 258),
    ("float", 259),
    ("validate_regexp", 272),
    ("validate_domain", 277),
    ("validate_url", 273),
    ("validate_email", 274),
    ("validate_ip", 275),
    ("validate_mac", 276),
    ("string", 513),
    ("stripped", 513),
    ("encoded", 514),
    ("special_chars", 515),
    ("full_special_chars", 522),
    ("unsafe_raw", DEFAULT),
    ("email", 517),
    ("url", 518),
    ("number_int", 519),
    ("number_float", 520),
    ("add_slashes", 523),
    ("callback", CALLBACK),
];

fn name_of(id: i64) -> &'static str {
    FILTERS.iter().find(|f| f.1 == id).map_or("unsafe_raw", |f| f.0)
}

/// What a filter did with a value.
pub enum Outcome {
    Value(Value),
    Failed,
}

impl Outcome {
    fn keep_if(good: bool, s: &[u8]) -> Outcome {
        if good { Outcome::Value(Value::str(s)) } else { Outcome::Failed }
    }
}

/// One filter with its flags and options, as `filter_var` was given it.
pub struct Call<'a> {
    interp: &'a Interp,
    function: &'a str,
    filter: i64,
    flags: i64,
    options: Option<Value>,
}

impl Call<'_> {
    /// The URL's components, by the parser the `uri_parser_class` option names.
    fn url_parts(&self, text: &[u8]) -> Result<Option<(UriParser, Url)>> {
        let option = self.option(b"uri_parser_class").filter(|value| matches!(value, Value::String(_)));
        let Some(parser) = UriParser::named(option.as_ref()) else {
            let message = format!("{}(): \"uri_parser_class\" option has invalid value", self.function);
            return Err(self.interp.value_error(message));
        };
        Ok(parser.parse(self.interp, text)?.map(|(url, _)| (parser, url)))
    }

    fn option(&self, name: &[u8]) -> Option<Value> {
        match &self.options {
            Some(Value::Array(options)) => options.get(&Key::from_bytes(name)),
            _ => None,
        }
    }

    fn int_option(&self, name: &[u8]) -> Option<i64> {
        self.option(name).map(|v| blitz_runtime::convert::to_int(&v))
    }

    fn float_option(&self, name: &[u8]) -> Option<f64> {
        self.option(name).map(|v| blitz_runtime::convert::to_float(&v))
    }

    fn string_option(&self, name: &[u8]) -> Option<Vec<u8>> {
        match self.option(name) {
            Some(Value::String(text)) => Some(text.to_vec()),
            _ => None,
        }
    }

    fn value_error(&self, message: &str) -> Unwind {
        self.interp.value_error(format!("{}(): {message}", self.function))
    }

    /// Calls another builtin function.
    fn function(&self, name: &[u8], arguments: Vec<Value>) -> Result<Value> {
        self.interp.call_value(&Value::str(name), arguments)
    }

    fn matches(&self, pattern: &[u8], subject: &[u8]) -> Result<bool> {
        let found = self.function(b"preg_match", vec![Value::str(pattern), Value::str(subject)])?;
        Ok(matches!(found, Value::Int(n) if n > 0))
    }

    fn run(&self, s: &[u8]) -> Result<Outcome> {
        Ok(match self.filter {
            257 => validate::int(self, s)?,
            258 => validate::boolean(s),
            259 => validate::float(self, s)?,
            272 => validate::regexp(self, s)?,
            277 => Outcome::keep_if(validate::domain(s, self.flags & HOSTNAME != 0), s),
            273 => validate::url(self, s)?,
            274 => validate::email(self, s)?,
            275 => validate::ip(self, s),
            276 => validate::mac(self, s)?,
            513 => sanitize::string(self, s)?,
            514 => sanitize::encoded(self, s),
            515 => sanitize::special_chars(self, s),
            522 => sanitize::full_special_chars(self, s)?,
            517 => sanitize::email(s),
            518 => Outcome::Value(Value::str(sanitize::url(s))),
            519 => sanitize::number_int(s),
            520 => sanitize::number_float(self, s),
            523 => sanitize::add_slashes(s),
            CALLBACK => {
                let callback = self.options.clone().unwrap_or(Value::Null);
                let Ok(target) = self.interp.resolve_callable(&callback)? else {
                    let function = self.function;
                    return Err(self.interp.type_error(format!("{function}(): Option must be a valid callback")));
                };
                let arguments = vec![crate::call::Passed::value(Value::str(s))];
                Outcome::Value(self.interp.call_with_values(&target, arguments)?)
            }
            _ => sanitize::unsafe_raw(self, s),
        })
    }

    fn failure(&self) -> Value {
        if self.flags & NULL_ON_FAILURE != 0 { Value::Null } else { Value::Bool(false) }
    }

    fn failed(&self, message: String) -> Unwind {
        self.interp.throw_new("Filter\\FilterFailedException", &message)
    }

    /// Filters one value that is no array.
    fn scalar(&self, value: &Value) -> Result<Value> {
        let no_text = matches!(value, Value::Object(o) if self.interp.class_of(o).method(b"__tostring").is_none());
        let result = if no_text {
            if self.flags & THROW_ON_FAILURE != 0 {
                return Err(self.failed(format!(
                    "filter validation failed: object of type {} has no __toString() method",
                    match value {
                        Value::Object(o) => String::from_utf8_lossy(&self.interp.class_of(o).name).into_owned(),
                        _ => String::new(),
                    }
                )));
            }
            self.failure()
        } else {
            let text = self.interp.to_string(value)?;
            match self.run(&text)? {
                Outcome::Value(value) => value,
                Outcome::Failed if self.flags & THROW_ON_FAILURE != 0 => {
                    return Err(self.failed(format!(
                        "filter validation failed: filter {} not satisfied by '{}'",
                        name_of(self.filter),
                        String::from_utf8_lossy(&text)
                    )));
                }
                Outcome::Failed => self.failure(),
            }
        };
        let is_failure = match result {
            Value::Null => self.flags & NULL_ON_FAILURE != 0,
            Value::Bool(false) => self.flags & NULL_ON_FAILURE == 0,
            _ => false,
        };
        match self.option(b"default") {
            Some(default) if is_failure => Ok(default),
            _ => Ok(result),
        }
    }

    fn recursive(&self, value: &Value, depth: usize) -> Result<Value> {
        let Value::Array(array) = value else {
            return self.scalar(value);
        };
        self.interp.check_nesting(depth, 98)?;
        let mut out = Array::new();
        for (key, item) in array.iter() {
            match item {
                // As PHP, what a reference in the array stands for is filtered
                // where it is.
                Slot::Ref(cell) if Rc::strong_count(cell) > 1 => {
                    let value = cell.borrow().clone();
                    drop(cell.replace(self.recursive(&value, depth + 1)?));
                    out.set_slot(key.clone(), Slot::Ref(cell.clone()));
                }
                _ => out.set(key.clone(), self.recursive(&item.get(), depth + 1)?),
            }
        }
        Ok(Value::array(out))
    }

    fn apply(&self, value: Value) -> Result<Value> {
        if matches!(value, Value::Array(_)) {
            if self.flags & REQUIRE_SCALAR != 0 {
                if self.flags & THROW_ON_FAILURE != 0 {
                    return Err(self.failed("filter validation failed: not a scalar value (got an array)".to_string()));
                }
                return Ok(self.failure());
            }
            return self.recursive(&value, 0);
        }
        if self.flags & REQUIRE_ARRAY != 0 {
            if self.flags & THROW_ON_FAILURE != 0 {
                let got = type_name(&value);
                return Err(self.failed(format!("filter validation failed: not an array (got {got})")));
            }
            return Ok(self.failure());
        }
        let result = self.scalar(&value)?;
        Ok(if self.flags & FORCE_ARRAY != 0 { Value::array(Array::from_values([result])) } else { result })
    }
}

fn type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Int(_) => "int",
        Value::Float(_) => "float",
        Value::String(_) => "string",
        _ => "value",
    }
}

/// Filters `value` as `specification` says: the flags, or an array with
/// `filter`, `flags` and `options`. `filter` is `None` for the entries of an
/// array definition, where the number names the filter.
fn filtered(
    interp: &Interp,
    function: &str,
    value: Value,
    filter: Option<i64>,
    specification: &Value,
    position: u32,
) -> Result<Value> {
    let mut call = Call { interp, function, filter: filter.unwrap_or(DEFAULT), flags: 0, options: None };
    let required = |flags: i64| {
        if flags & (REQUIRE_ARRAY | FORCE_ARRAY) == 0 { flags | REQUIRE_SCALAR } else { flags }
    };
    match specification {
        Value::Array(spec) => {
            if let Some(id) = spec.get_str("filter") {
                call.filter = blitz_runtime::convert::to_int(&id);
            }
            if let Some(options) = spec.get_str("options") {
                if call.filter == CALLBACK || matches!(options, Value::Array(_)) {
                    call.options = Some(options);
                }
            }
            match spec.get_str("flags") {
                Some(flags) => call.flags = required(blitz_runtime::convert::to_int(&flags)),
                None if filter.is_some() => call.flags = REQUIRE_SCALAR,
                None => {}
            }
            // A callback gets whatever there is, unless a scalar is asked for.
            if call.filter == CALLBACK {
                let asked = spec.get_str("flags").map_or(0, |v| blitz_runtime::convert::to_int(&v));
                call.flags = if asked & REQUIRE_SCALAR != 0 { asked } else { 0 };
            }
        }
        other => {
            let number = blitz_runtime::convert::to_int(other);
            match filter {
                Some(_) => call.flags = required(number),
                None => {
                    call.filter = number;
                    call.flags = REQUIRE_SCALAR;
                }
            }
        }
    }
    if call.flags & NULL_ON_FAILURE != 0 && call.flags & THROW_ON_FAILURE != 0 {
        return Err(interp.value_error(format!(
            "{function}(): Argument #{position} ($options) cannot use both FILTER_NULL_ON_FAILURE and FILTER_THROW_ON_FAILURE"
        )));
    }
    call.apply(value)
}

/// What `filter.default` makes of a value that comes in from outside
/// (`php_sapi_filter`); `None` to take it as it is.
pub fn default_filtered(interp: &Interp, value: &[u8]) -> Result<Option<Value>> {
    let Some(name) = interp.ini.configured("filter.default") else { return Ok(None) };
    let found = FILTERS.iter().find(|f| f.0.as_bytes() == name.as_slice());
    let Some(&(_, filter)) = found.filter(|f| f.1 != DEFAULT) else { return Ok(None) };
    let flags = interp
        .ini
        .configured("filter.default_flags")
        .map_or(NO_ENCODE_QUOTES, |flags| blitz_runtime::convert::to_int(&Value::str(flags)));
    let call = Call { interp, function: "parse_str", filter, flags, options: None };
    let filtered = call.scalar(&Value::str(value))?;
    Ok(Some(Value::String(interp.to_string(&filtered)?)))
}

pub fn register(table: &mut Table) {
    table.add("filter_var", filter_var);
    table.add("filter_var_array", filter_var_array);
    table.add("filter_input", filter_input);
    table.add("filter_input_array", filter_input_array);
    table.add("filter_has_var", filter_has_var);
    table.add("filter_list", filter_list);
    table.add("filter_id", filter_id);
}

fn known(interp: &Interp, function: &str, id: i64) -> Result<bool> {
    let exists = FILTERS.iter().any(|f| f.1 == id);
    if !exists {
        interp.warning(format!("{function}(): Unknown filter with ID {id}"))?;
    }
    Ok(exists)
}

fn filter_var(interp: &Interp, args: &mut Args) -> Result<Value> {
    let filter = args.int_or(1, DEFAULT);
    if !known(interp, "filter_var", filter)? {
        return Ok(Value::Bool(false));
    }
    let options = if args.len() > 2 { args.get(2) } else { Value::Int(0) };
    filtered(interp, "filter_var", args.get(0), Some(filter), &options, 3)
}

/// `filter_var_array` and `filter_input_array` once they have their array.
fn filter_entries(interp: &Interp, function: &str, data: &Array, options: Value, add_empty: bool) -> Result<Value> {
    let definition = match options {
        Value::Array(definition) => definition,
        other => {
            let filter = blitz_runtime::convert::to_int(&other);
            if !known(interp, function, filter)? {
                return Ok(Value::Bool(false));
            }
            return filtered(interp, function, Value::array(data.clone()), Some(filter), &Value::Int(REQUIRE_ARRAY), 2);
        }
    };
    let mut out = Array::new();
    for (key, specification) in definition.iter() {
        match key {
            Key::Int(_) => {
                return Err(interp.type_error(format!(
                    "{function}(): Argument #2 ($options) must contain only string keys"
                )));
            }
            key => {
                if matches!(key.to_value(), Value::String(ref name) if name.is_empty()) {
                    return Err(interp.value_error(format!(
                        "{function}(): Argument #2 ($options) cannot contain empty keys"
                    )));
                }
                match data.get(key) {
                    Some(value) => {
                        // The value is then filtered by the default filter.
                        let named = specification.get();
                        if !matches!(named, Value::Array(_)) {
                            known(interp, function, blitz_runtime::convert::to_int(&named))?;
                        }
                        let value = filtered(interp, function, value, None, &specification.get(), 2)?;
                        out.set(key.clone(), value);
                    }
                    None if add_empty => out.set(key.clone(), Value::Null),
                    None => {}
                }
            }
        }
    }
    Ok(Value::array(out))
}

fn filter_var_array(interp: &Interp, args: &mut Args) -> Result<Value> {
    let options = if args.len() > 1 { args.get(1) } else { Value::Int(DEFAULT) };
    let add_empty = args.len() < 3 || args.bool(2);
    filter_entries(interp, "filter_var_array", &args.array(0), options, add_empty)
}

/// The request variables of an `INPUT_*` source. Run from the command line,
/// only the environment and the server variables have entries.
fn input(interp: &Interp, function: &str, source: i64) -> Result<std::rc::Rc<Array>> {
    let name = match source {
        0 => "_POST",
        1 => "_GET",
        2 => "_COOKIE",
        4 => "_ENV",
        5 => "_SERVER",
        _ => {
            let parameter = if function == "filter_has_var" { "input_type" } else { "type" };
            return Err(interp.value_error(format!("{function}(): Argument #1 (${parameter}) must be an INPUT_* constant")));
        }
    };
    Ok(interp.web.input.borrow().get(name).cloned().unwrap_or_default())
}

fn filter_input(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = input(interp, "filter_input", args.int(0))?;
    let filter = args.int_or(2, DEFAULT);
    if !known(interp, "filter_input", filter)? {
        return Ok(Value::Bool(false));
    }
    let options = if args.len() > 3 { args.get(3) } else { Value::Int(0) };
    match data.get(&Key::from_bytes(&args.str(1))) {
        Some(value) => filtered(interp, "filter_input", value, Some(filter), &options, 4),
        None => {
            let (flags, default) = match &options {
                Value::Array(spec) => {
                    let default = match spec.get_str("options") {
                        Some(Value::Array(inner)) => inner.get_str("default"),
                        _ => None,
                    };
                    (spec.get_str("flags").map_or(0, |v| blitz_runtime::convert::to_int(&v)), default)
                }
                other => (blitz_runtime::convert::to_int(other), None),
            };
            if flags & NULL_ON_FAILURE != 0 && flags & THROW_ON_FAILURE != 0 {
                return Err(interp.value_error(
                    "filter_input(): Argument #4 ($options) cannot use both FILTER_NULL_ON_FAILURE and FILTER_THROW_ON_FAILURE",
                ));
            }
            if let Some(default) = default {
                return Ok(default);
            }
            if flags & THROW_ON_FAILURE != 0 {
                let name = String::from_utf8_lossy(&args.str(1)).into_owned();
                return Err(interp.throw_new("Filter\\FilterFailedException", format!("input value '{name}' not found")));
            }
            // Unset is the other failure value: null for false and back.
            Ok(if flags & NULL_ON_FAILURE != 0 { Value::Bool(false) } else { Value::Null })
        }
    }
}

fn filter_input_array(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = input(interp, "filter_input_array", args.int(0))?;
    if data.is_empty() {
        return Ok(Value::Null);
    }
    let options = if args.len() > 1 { args.get(1) } else { Value::Int(DEFAULT) };
    let add_empty = args.len() < 3 || args.bool(2);
    filter_entries(interp, "filter_input_array", &data, options, add_empty)
}

fn filter_has_var(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = input(interp, "filter_has_var", args.int(0))?;
    Ok(Value::Bool(data.get(&Key::from_bytes(&args.str(1))).is_some()))
}

fn filter_list(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    let names = FILTERS.iter().map(|f| Value::from(f.0));
    Ok(Value::array(Array::from_values(names)))
}

fn filter_id(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let name = args.str(0);
    let found = FILTERS.iter().find(|f| f.0.as_bytes() == name.as_slice());
    Ok(found.map_or(Value::Bool(false), |f| Value::Int(f.1)))
}
