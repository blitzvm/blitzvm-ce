//! `deflate_init` and `inflate_init`, and what works on their contexts.
//!
//! Follows `ext/zlib/zlib.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::codec::{is_encoding, size_guess};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{convert, Array, Key, Object, Value};
use blitz_zlib::{Deflate, Inflate};
use std::cell::RefCell;
use std::rc::Rc;

const CHUNK: usize = 8192;

struct Compressor(RefCell<Deflate>);

struct Decompressor(RefCell<Decompression>);

struct Decompression {
    inflate: Inflate,
    /// Set until the data asks for it.
    dictionary: Option<Vec<u8>>,
    /// What the last step returned.
    status: i32,
}

pub fn register(table: &mut Table) {
    table.add("deflate_init", deflate_init);
    table.add("deflate_add", deflate_add);
    table.add("inflate_init", inflate_init);
    table.add("inflate_add", inflate_add);
    table.add("inflate_get_status", inflate_get_status);
    table.add("inflate_get_read_len", inflate_get_read_len);
}

/// The options, given as an array or as an object's properties.
fn options(interp: &Interp, args: &Args) -> Result<Array> {
    Ok(match args.get(1) {
        Value::Array(array) => (*array).clone(),
        Value::Object(object) => {
            interp.deprecated(format!(
                "{}(): Passing an object for argument #2 $option to {}() is deprecated, call get_object_vars() first instead",
                args.function.name, args.function.name
            ))?;
            let mut set = Array::new();
            for (name, slot) in object.props.borrow().iter() {
                if !matches!(slot.get(), Value::Uninit) {
                    set.set_slot(name.clone(), slot.clone());
                }
            }
            set
        }
        _ => Array::new(),
    })
}

/// An option that has to be a number.
fn int_option(interp: &Interp, args: &Args, options: &Array, name: &str, default: i64) -> Result<i64> {
    let Some(value) = options.get(&Key::from_bytes(name.as_bytes())) else {
        return Ok(default);
    };
    let numeric = match &value {
        Value::String(text) => blitz_runtime::numeric::parse(text).is_some(),
        Value::Array(_) | Value::Object(_) | Value::Resource(_) => false,
        _ => true,
    };
    if !numeric {
        return Err(interp.type_error(format!(
            "{}(): Argument #2 ($options) the value for option \"{name}\" must be of type int, {} given",
            args.function.name,
            value.type_name()
        )));
    }
    Ok(convert::to_int(&value))
}

/// The preset dictionary: a string, or strings put together each with a NUL.
fn dictionary(interp: &Interp, args: &Args, options: &Array) -> Result<Vec<u8>> {
    let function = &args.function.name;
    match options.get(&Key::from_bytes(b"dictionary")) {
        None => Ok(Vec::new()),
        Some(Value::String(text)) => Ok(text.to_vec()),
        Some(Value::Array(list)) => {
            let mut all = Vec::new();
            for (_, slot) in list.iter() {
                let text = interp.to_string(&slot.get())?;
                if text.is_empty() {
                    return Err(interp.value_error(format!("{function}(): Argument #2 ($options) must not contain empty strings")));
                }
                if text.contains(&0) {
                    return Err(interp.value_error(format!(
                        "{function}(): Argument #2 ($options) must not contain strings with null bytes"
                    )));
                }
                all.extend_from_slice(&text);
                all.push(0);
            }
            Ok(all)
        }
        Some(other) => Err(interp.type_error(format!(
            "{function}(): Argument #2 ($options) must be of type zero-terminated string or array, {} given",
            other.type_name()
        ))),
    }
}

/// The window bits zlib is given for an encoding and a window size.
fn window_bits(encoding: i64, window: i64) -> i32 {
    let taken = 15 - window;
    (if encoding < 0 { encoding + taken } else { encoding - taken }) as i32
}

fn wrong_encoding(interp: &Interp, function: &str) -> crate::control::Unwind {
    interp.value_error(format!(
        "{function}(): Argument #1 ($encoding) must be one of ZLIB_ENCODING_RAW, ZLIB_ENCODING_GZIP, or ZLIB_ENCODING_DEFLATE"
    ))
}

fn new_object<T: 'static>(interp: &Interp, class: &str, inside: T) -> Result<Value> {
    let object = interp.new_internal_object(class.as_bytes())?;
    object.set_internal(Rc::new(inside));
    Ok(Value::Object(object))
}

fn deflate_init(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = args.int(0);
    let options = options(interp, args)?;
    let level = int_option(interp, args, &options, "level", -1)?;
    if !(-1..=9).contains(&level) {
        return Err(interp.value_error("deflate_init(): \"level\" option must be between -1 and 9"));
    }
    let memory = int_option(interp, args, &options, "memory", 8)?;
    if !(1..=9).contains(&memory) {
        return Err(interp.value_error("deflate_init(): \"memory\" option must be between 1 and 9"));
    }
    let window = int_option(interp, args, &options, "window", 15)?;
    if !(8..=15).contains(&window) {
        return Err(interp.value_error("deflate_init(): \"window\" option must be between 8 and 15"));
    }
    let strategy = int_option(interp, args, &options, "strategy", 0)?;
    if !(0..=4).contains(&strategy) {
        return Err(interp.value_error(
            "deflate_init(): \"strategy\" option must be one of ZLIB_FILTERED, ZLIB_HUFFMAN_ONLY, ZLIB_RLE, ZLIB_FIXED, or ZLIB_DEFAULT_STRATEGY",
        ));
    }
    if !is_encoding(encoding) {
        return Err(wrong_encoding(interp, "deflate_init"));
    }
    let dictionary = dictionary(interp, args, &options)?;
    let Ok(mut deflate) = Deflate::new(level as i32, window_bits(encoding, window), memory as i32, strategy as i32) else {
        interp.warning("deflate_init(): Failed allocating zlib.deflate context")?;
        return Ok(Value::Bool(false));
    };
    if !dictionary.is_empty() {
        deflate.set_dictionary(&dictionary);
    }
    new_object(interp, "DeflateContext", Compressor(RefCell::new(deflate)))
}

/// The state inside the context object given first.
fn context<T: 'static>(interp: &Interp, args: &Args, class: &str) -> Result<Rc<T>> {
    args.object(0).as_ref().and_then(Object::internal::<T>).ok_or_else(|| {
        interp.type_error(format!(
            "{}(): Argument #1 ($context) must be of type {class}, {} given",
            args.function.name,
            args.get(0).type_name()
        ))
    })
}

fn flush_mode(interp: &Interp, args: &Args) -> Result<i32> {
    let mode = args.int_or(2, i64::from(blitz_zlib::SYNC_FLUSH));
    if !(0..=5).contains(&mode) {
        return Err(interp.value_error(format!(
            "{}(): Argument #3 ($flush_mode) must be one of ZLIB_NO_FLUSH, ZLIB_PARTIAL_FLUSH, ZLIB_SYNC_FLUSH, ZLIB_FULL_FLUSH, ZLIB_BLOCK, or ZLIB_FINISH",
            args.function.name
        )));
    }
    Ok(mode as i32)
}

fn deflate_add(interp: &Interp, args: &mut Args) -> Result<Value> {
    let context = context::<Compressor>(interp, args, "DeflateContext")?;
    let data = args.str(1);
    let flush = flush_mode(interp, args)?;
    if data.is_empty() && flush != blitz_zlib::FINISH {
        return Ok(Value::str(""));
    }
    let mut deflate = context.0.borrow_mut();
    interp.check_allocation(size_guess(data.len()).max(64))?;
    let mut out = vec![0; size_guess(data.len()).max(64)];
    let (mut taken, mut used) = (0, 0);
    let status = loop {
        if used == out.len() {
            out.resize(used + 64, 0);
        }
        let step = deflate.run(&data[taken..], &mut out[used..], flush);
        taken += step.consumed;
        used += step.produced;
        if !(step.status == blitz_zlib::OK && used == out.len()) {
            break step.status;
        }
    };
    match status {
        blitz_zlib::OK => {}
        blitz_zlib::STREAM_END => deflate.reset(),
        status => {
            drop(deflate);
            interp.warning(format!("deflate_add(): zlib error ({})", blitz_zlib::error_text(status)))?;
            return Ok(Value::Bool(false));
        }
    }
    out.truncate(used);
    Ok(Value::str(out))
}

fn inflate_init(interp: &Interp, args: &mut Args) -> Result<Value> {
    let encoding = args.int(0);
    let options = options(interp, args)?;
    let window = int_option(interp, args, &options, "window", 15)?;
    if !(8..=15).contains(&window) {
        return Err(interp.value_error(format!("zlib window size (logarithm) ({window}) must be within 8..15")));
    }
    if !is_encoding(encoding) {
        return Err(wrong_encoding(interp, "inflate_init"));
    }
    let dictionary = dictionary(interp, args, &options)?;
    let Ok(mut inflate) = Inflate::new(window_bits(encoding, window)) else {
        interp.warning("inflate_init(): Failed allocating zlib.inflate context")?;
        return Ok(Value::Bool(false));
    };
    let mut dictionary = (!dictionary.is_empty()).then_some(dictionary);
    // Data without a header cannot ask for its dictionary.
    if encoding == super::codec::RAW
        && let Some(given) = dictionary.take()
        && inflate.set_dictionary(&given) == blitz_zlib::DATA_ERROR
    {
        interp.warning("inflate_init(): Dictionary does not match expected dictionary (incorrect adler32 hash)")?;
    }
    let state = Decompression { inflate, dictionary, status: blitz_zlib::OK };
    new_object(interp, "InflateContext", Decompressor(RefCell::new(state)))
}

fn inflate_add(interp: &Interp, args: &mut Args) -> Result<Value> {
    let context = context::<Decompressor>(interp, args, "InflateContext")?;
    let data = args.str(1);
    let flush = flush_mode(interp, args)?;
    let outcome = inflate(interp, &mut context.0.borrow_mut(), &data, flush)?;
    match outcome {
        Ok(out) => Ok(Value::str(out)),
        Err(why) => {
            interp.warning(format!("inflate_add(): {why}"))?;
            Ok(Value::Bool(false))
        }
    }
}

fn inflate(
    interp: &Interp,
    state: &mut Decompression,
    data: &[u8],
    flush: i32,
) -> Result<std::result::Result<Vec<u8>, String>> {
    // Reset only now, so that the length read stays readable until here.
    if state.status == blitz_zlib::STREAM_END {
        state.status = blitz_zlib::OK;
        state.inflate.reset();
    }
    if data.is_empty() && flush != blitz_zlib::FINISH {
        return Ok(Ok(Vec::new()));
    }
    let mut out = vec![0; data.len().max(CHUNK)];
    let (mut taken, mut used) = (0, 0);
    loop {
        let step = state.inflate.run(&data[taken..], &mut out[used..], flush);
        taken += step.consumed;
        used += step.produced;
        state.status = step.status;
        let full = used == out.len();
        match step.status {
            blitz_zlib::OK if full => {}
            blitz_zlib::BUF_ERROR if flush == blitz_zlib::FINISH && full => {}
            blitz_zlib::OK | blitz_zlib::STREAM_END | blitz_zlib::BUF_ERROR => break,
            blitz_zlib::NEED_DICT => {
                let Some(dictionary) = state.dictionary.take() else {
                    return Ok(Err(
                        "Inflating this data requires a preset dictionary, please specify it in the options array of inflate_init()".into(),
                    ));
                };
                if state.inflate.set_dictionary(&dictionary) == blitz_zlib::DATA_ERROR {
                    return Ok(Err("Dictionary does not match expected dictionary (incorrect adler32 hash)".into()));
                }
                continue;
            }
            status => return Ok(Err(blitz_zlib::error_text(status))),
        }
        interp.check_allocation(out.len() + CHUNK)?;
        out.resize(out.len() + CHUNK, 0);
    }
    out.truncate(used);
    Ok(Ok(out))
}

fn inflate_get_status(interp: &Interp, args: &mut Args) -> Result<Value> {
    let context = context::<Decompressor>(interp, args, "InflateContext")?;
    let status = context.0.borrow().status;
    Ok(Value::Int(i64::from(status)))
}

fn inflate_get_read_len(interp: &Interp, args: &mut Args) -> Result<Value> {
    let context = context::<Decompressor>(interp, args, "InflateContext")?;
    let length = context.0.borrow().inflate.total_in();
    Ok(Value::Int(length as i64))
}
