//! Stream contexts: a context keeps the options and parameters it is given,
//! which the http wrapper and the sockets read. Follows php-src 8.6
//! ext/standard/streamsfuncs.c (BSD-3-Clause, The PHP Group and
//! Contributors).

use super::stream::{Backend, Stream};
use crate::builtin::{callback_reason, Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Resource, Value};
use std::cell::RefCell;
use std::rc::Rc;

/// What a context resource holds.
#[derive(Default)]
struct Context {
    options: Array,
    /// The `notification` parameter.
    notification: Option<Value>,
    /// Bytes counted and expected, once a wrapper has begun to count.
    progress: Option<(u64, u64)>,
}

// STREAM_NOTIFY_* codes and severities.
pub const CONNECT: i64 = 2;
pub const AUTH_REQUIRED: i64 = 3;
pub const MIME_TYPE_IS: i64 = 4;
pub const FILE_SIZE_IS: i64 = 5;
pub const REDIRECTED: i64 = 6;
const PROGRESS: i64 = 7;
const COMPLETED: i64 = 8;
pub const FAILURE: i64 = 9;
pub const AUTH_RESULT: i64 = 10;
pub const INFO: i64 = 0;
pub const ERROR: i64 = 2;

/// Calls the `notification` callback of a context.
#[allow(clippy::too_many_arguments)]
pub fn notify(
    interp: &Interp,
    context: &Value,
    code: i64,
    severity: i64,
    message: Option<&[u8]>,
    message_code: i64,
    so_far: u64,
    expected: u64,
) -> Result<()> {
    let Value::Resource(resource) = context else { return Ok(()) };
    let Some(Some(callback)) = held(resource, |c| c.notification.clone()) else { return Ok(()) };
    let message = message.map_or(Value::Null, |m| Value::str(m.to_vec()));
    let numbers = |n: u64| Value::Int(n as i64);
    let arguments = vec![
        Value::Int(code),
        Value::Int(severity),
        message,
        Value::Int(message_code),
        numbers(so_far),
        numbers(expected),
    ];
    interp.call_value(&callback, arguments)?;
    Ok(())
}

/// Begins to count the bytes of an answer.
pub fn start_progress(interp: &Interp, context: &Value, expected: u64) -> Result<()> {
    let Value::Resource(resource) = context else { return Ok(()) };
    if held(resource, |c| c.notification.is_some()) != Some(true) {
        return Ok(());
    }
    held(resource, |c| c.progress = Some((0, expected)));
    notify(interp, context, PROGRESS, INFO, None, 0, 0, expected)
}

/// The answer has come to its end.
pub fn completed(interp: &Interp, context: &Value) -> Result<()> {
    let Value::Resource(resource) = context else { return Ok(()) };
    let (so_far, expected) = held(resource, |c| c.progress).flatten().unwrap_or_default();
    notify(interp, context, COMPLETED, INFO, None, 0, so_far, expected)
}

pub fn add_progress(interp: &Interp, context: &Value, bytes: u64) -> Result<()> {
    let Value::Resource(resource) = context else { return Ok(()) };
    let counted = held(resource, |c| {
        c.progress = c.progress.map(|(so_far, expected)| (so_far + bytes, expected));
        c.progress
    });
    match counted.flatten() {
        Some((so_far, expected)) => notify(interp, context, PROGRESS, INFO, None, 0, so_far, expected),
        None => Ok(()),
    }
}

/// The context of `stream_context_get_default`.
#[derive(Default)]
struct DefaultContext(RefCell<Option<Rc<Resource>>>);

pub fn register(table: &mut Table) {
    table.add("stream_context_create", stream_context_create);
    table.add("stream_context_get_default", stream_context_get_default);
    table.add("stream_context_set_default", stream_context_set_default);
    table.add("stream_context_get_options", stream_context_get_options);
    table.add("stream_context_set_option", stream_context_set_option);
    table.add("stream_context_set_options", stream_context_set_options);
    table.add("stream_context_get_params", stream_context_get_params);
    table.add("stream_context_set_params", stream_context_set_params);
}

fn new_context(interp: &Interp) -> Rc<Resource> {
    interp.new_resource("stream-context", Box::new(Context::default()))
}

/// Calls `action` on what a context resource holds; `None` for another
/// resource.
fn held<T>(resource: &Resource, action: impl FnOnce(&mut Context) -> T) -> Option<T> {
    let mut data = resource.data.try_borrow_mut().ok()?;
    data.as_mut().and_then(|d| d.downcast_mut::<Context>()).map(action)
}

/// A resource given as a context must be one.
pub fn check(interp: &Interp, function: &str, context: &Value) -> Result<()> {
    match context {
        Value::Resource(resource) if held(resource, |_| ()).is_none() => {
            Err(interp.type_error(format!("{function}(): supplied resource is not a valid Stream-Context resource")))
        }
        _ => Ok(()),
    }
}

/// The context a function was given, else the default one.
pub fn or_default(interp: &Interp, context: &Value) -> Value {
    if !matches!(context, Value::Null) {
        return context.clone();
    }
    Value::Resource(default_context(interp))
}

fn default_context(interp: &Interp) -> Rc<Resource> {
    let state = interp.state::<DefaultContext>();
    let existing = state.0.borrow().clone();
    existing.unwrap_or_else(|| {
        let context = new_context(interp);
        state.0.replace(Some(context.clone()));
        context
    })
}

/// The options of one wrapper in a context.
pub fn group(context: &Value, wrapper: &str) -> Array {
    if let Value::Resource(resource) = context
        && let Some(Some(Value::Array(group))) = held(resource, |c| c.options.get_str(wrapper))
    {
        return (*group).clone();
    }
    Array::new()
}

pub fn option(context: &Value, wrapper: &str, name: &str) -> Option<Value> {
    group(context, wrapper).get_str(name)
}

pub fn set(context: &Value, wrapper: &str, name: &str, value: Value) {
    if let Value::Resource(resource) = context {
        let (wrapper, name) = (Key::from_bytes(wrapper.as_bytes()), Key::from_bytes(name.as_bytes()));
        held(resource, |c| set_option(&mut c.options, wrapper, name, value));
    }
}

/// The context of a stream; one is made for a stream that has none.
fn of_stream(interp: &Interp, resource: &Resource) -> Option<Rc<Resource>> {
    let mut data = resource.data.try_borrow_mut().ok()?;
    let stream = data.as_mut()?.downcast_mut::<Stream>()?;
    if let Backend::Socket(socket) = &stream.backend
        && let Value::Resource(context) = &socket.context
    {
        return Some(context.clone());
    }
    Some(stream.context.get_or_insert_with(|| new_context(interp)).clone())
}

/// The context resource in the first argument, or that of a stream.
fn given(interp: &Interp, args: &Args) -> Result<Rc<Resource>> {
    if let Some(resource) = args.resource(0) {
        let resource = of_stream(interp, &resource).unwrap_or(resource);
        if held(&resource, |_| ()).is_some() {
            return Ok(resource);
        }
    }
    let name: &str = &args.function.name;
    let what = match name {
        "stream_context_set_options" | "stream_context_set_params" | "stream_context_set_option" => "stream/context",
        "stream_context_get_params" => "stream/context",
        _ => "stream context",
    };
    Err(interp.type_error(format!("{name}(): Argument #1 ($context) must be a valid {what}")))
}

/// Sets `options[wrapper][name]`.
fn set_option(options: &mut Array, wrapper: Key, name: Key, value: Value) {
    let mut inner = match options.get(&wrapper) {
        Some(Value::Array(a)) => (*a).clone(),
        _ => Array::new(),
    };
    inner.set(name, value);
    options.set(wrapper, Value::array(inner));
}

/// Takes in `["wrappername"]["optionname"] => value`.
fn add_options(interp: &Interp, context: &Resource, options: &Array) -> Result<()> {
    for (wrapper, names) in options.pairs() {
        let names = match names {
            Value::Array(names) if matches!(wrapper, Key::Str(_)) => names,
            _ => {
                return Err(interp.value_error("Options should have the form [\"wrappername\"][\"optionname\"] = $value"));
            }
        };
        // A list names no options.
        for (name, value) in names.pairs() {
            if matches!(name, Key::Str(_)) {
                held(context, |c| set_option(&mut c.options, wrapper.clone(), name, value));
            }
        }
    }
    Ok(())
}

/// Takes in the `notification` and `options` parameters.
fn add_params(interp: &Interp, function: &str, context: &Resource, params: &Array) -> Result<()> {
    if let Some(notification) = params.get_str("notification") {
        if let Err(reason) = interp.resolve_callable(&notification)? {
            let reason = callback_reason(&notification, &reason);
            return Err(interp.type_error(format!(
                "{function}(): Argument #1 ($context) must be an array with valid callbacks as values, {reason}"
            )));
        }
        held(context, |c| c.notification = Some(notification));
    }
    match params.get_str("options") {
        Some(Value::Array(options)) => add_options(interp, context, &options),
        Some(_) => Err(interp.type_error("Invalid stream/context parameter")),
        None => Ok(()),
    }
}

/// The array in an argument that may be left out.
fn array_at(args: &Args, index: usize) -> Option<Rc<Array>> {
    match args.len() > index && args.non_null(index).is_some() {
        true => Some(args.array(index)),
        false => None,
    }
}

fn stream_context_create(interp: &Interp, args: &mut Args) -> Result<Value> {
    let context = new_context(interp);
    if let Some(options) = array_at(args, 0) {
        add_options(interp, &context, &options)?;
    }
    if let Some(params) = array_at(args, 1) {
        add_params(interp, "stream_context_create", &context, &params)?;
    }
    Ok(Value::Resource(context))
}

fn stream_context_get_default(interp: &Interp, args: &mut Args) -> Result<Value> {
    let context = default_context(interp);
    if let Some(options) = array_at(args, 0) {
        add_options(interp, &context, &options)?;
    }
    Ok(Value::Resource(context))
}

fn stream_context_set_default(interp: &Interp, args: &mut Args) -> Result<Value> {
    let context = default_context(interp);
    let options = args.array(0);
    if let Some(Value::Array(stream)) = options.get_str("stream")
        && ["error_mode", "error_store", "error_handler"].iter().any(|name| stream.get_str(name).is_some())
    {
        return Err(interp.value_error("Stream error handling options cannot be set on the default context"));
    }
    add_options(interp, &context, &options)?;
    Ok(Value::Resource(context))
}

fn stream_context_get_options(interp: &Interp, args: &mut Args) -> Result<Value> {
    let context = given(interp, args)?;
    Ok(Value::array(held(&context, |c| c.options.clone()).unwrap_or_default()))
}

fn stream_context_set_option(interp: &Interp, args: &mut Args) -> Result<Value> {
    if args.len() == 2 {
        interp.deprecated(
            "Calling stream_context_set_option() with 2 arguments is deprecated, use stream_context_set_options() instead",
        )?;
    }
    let context = given(interp, args)?;
    let name = (args.len() > 2).then(|| args.non_null(2)).flatten();
    let failed = |position: u32, parameter: &str, why: &str| {
        Err(interp.value_error(format!(
            "stream_context_set_option(): Argument #{position} (${parameter}) {why} when argument #2 ($wrapper_or_options) is {}",
            if matches!(args.get(1), Value::Array(_)) { "an array" } else { "a string" }
        )))
    };
    if let Value::Array(options) = args.get(1) {
        if name.is_some() {
            return failed(3, "option_name", "must be null");
        }
        if args.len() > 3 {
            return failed(4, "value", "cannot be provided");
        }
        add_options(interp, &context, &options)?;
    } else {
        let Some(name) = name else {
            return failed(3, "option_name", "cannot be null");
        };
        if args.len() < 4 {
            return failed(4, "value", "must be provided");
        }
        let wrapper = Key::from_bytes(&args.str(1));
        let name = Key::from_bytes(&interp.to_string(&name)?);
        let value = args.get(3);
        held(&context, |c| set_option(&mut c.options, wrapper, name, value));
    }
    Ok(Value::Bool(true))
}

fn stream_context_set_options(interp: &Interp, args: &mut Args) -> Result<Value> {
    let context = given(interp, args)?;
    add_options(interp, &context, &args.array(1))?;
    Ok(Value::Bool(true))
}

fn stream_context_get_params(interp: &Interp, args: &mut Args) -> Result<Value> {
    let context = given(interp, args)?;
    let out = held(&context, |c| {
        let mut out = Array::new();
        if let Some(notification) = &c.notification {
            out.set_str("notification", notification.clone());
        }
        out.set_str("options", Value::array(c.options.clone()));
        out
    });
    Ok(Value::array(out.unwrap_or_default()))
}

fn stream_context_set_params(interp: &Interp, args: &mut Args) -> Result<Value> {
    let context = given(interp, args)?;
    add_params(interp, "stream_context_set_params", &context, &args.array(1))?;
    Ok(Value::Bool(true))
}
