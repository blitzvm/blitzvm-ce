//! `hash_init()` and the functions working on a `HashContext`. The context
//! keeps the bytes fed to it and hashes them at the end.
//!
//! Follows `ext/hash/hash.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::algorithms::{Algorithm, Seed};
use super::{options_seed, output, read_file};
use crate::builtin::Args;
use crate::control::Result;
use crate::ext::standard::file::read_resource;
use crate::interp::Interp;
use blitz_runtime::object::mangle;
use blitz_runtime::{Key, Object, Value};
use std::rc::Rc;

const CLASS: &[u8] = b"HashContext";

fn property(name: &str) -> Key {
    Key::from_bytes(&mangle(name.as_bytes(), Some(CLASS)))
}

fn get(object: &Object, name: &str) -> Value {
    object.props.borrow().get(&property(name)).unwrap_or_default()
}

fn set(object: &Object, name: &str, value: Value) {
    let old = object.props.borrow_mut().get_slot_mut(&property(name)).map(|slot| {
        let old = slot.get();
        slot.set(value);
        old
    });
    drop(old);
}

/// The context argument with its algorithm; a finalized one is refused.
fn open_context(interp: &Interp, args: &Args) -> Result<(Object, &'static Algorithm)> {
    let object = args.object(0).filter(|o| !get(o, "data").is_null());
    let algorithm = object.as_ref().and_then(|o| match get(o, "algo") {
        Value::String(name) => Algorithm::find(&name),
        _ => None,
    });
    match (object, algorithm) {
        (Some(object), Some(algorithm)) => Ok((object, algorithm)),
        _ => Err(interp.type_error(format!(
            "{}(): Argument #1 ($context) must be a valid, non-finalized HashContext",
            args.function.name
        ))),
    }
}

fn append(object: &Object, more: &[u8]) {
    let mut props = object.props.borrow_mut();
    let Some(slot) = props.get_slot_mut(&property("data")) else {
        return;
    };
    let mut value = slot.get();
    slot.set(Value::Null);
    if let Value::String(data) = &mut value {
        Rc::make_mut(data).extend_from_slice(more);
    }
    slot.set(value);
}

pub fn hash_init(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(algorithm) = Algorithm::find(&args.str(0)) else {
        return Err(interp.value_error("hash_init(): Argument #1 ($algo) must be a valid hashing algorithm"));
    };
    let hmac = args.int(1) & 1 != 0;
    let key = args.str(2);
    if hmac {
        if !algorithm.cryptographic {
            return Err(interp.value_error(
                "hash_init(): Argument #1 ($algo) must be a cryptographic hashing algorithm if HMAC is requested",
            ));
        }
        if key.is_empty() {
            return Err(interp.value_error("hash_init(): Argument #3 ($key) must not be empty when HMAC is requested"));
        }
    }
    let seed = options_seed(interp, algorithm, args, 3)?;

    let object = interp.new_internal_object(CLASS)?;
    set(&object, "algo", Value::from(algorithm.name));
    let mut data = Vec::new();
    if hmac {
        // HMAC's inner hash starts with the padded key.
        let block = algorithm.hmac_key(&key);
        data.extend(block.iter().map(|b| b ^ 0x36));
        set(&object, "key", Value::str(block));
    }
    set(&object, "data", Value::str(data));
    match seed {
        Seed::None => {}
        Seed::Number(n) => set(&object, "seed", Value::Int(n)),
        Seed::Secret(secret) => set(&object, "seed", Value::str(secret)),
    }
    Ok(Value::Object(object))
}

pub fn hash_update(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = open_context(interp, args)?;
    append(&object, &args.str(1));
    Ok(Value::Bool(true))
}

pub fn hash_update_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = open_context(interp, args)?;
    let Some(data) = read_file(interp, args, 1)? else {
        return Ok(Value::Bool(false));
    };
    append(&object, &data);
    Ok(Value::Bool(true))
}

pub fn hash_update_stream(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = open_context(interp, args)?;
    let length = args.int_or(2, -1);
    let limit = usize::try_from(length).unwrap_or(usize::MAX);
    let read = read_resource(interp, "hash_update_stream", args.resource(1), limit)?.unwrap_or_default();
    append(&object, &read);
    Ok(Value::Int(read.len() as i64))
}

pub fn hash_final(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, algorithm) = open_context(interp, args)?;
    let Value::String(data) = get(&object, "data") else {
        return Ok(Value::Null);
    };
    let seed = match get(&object, "seed") {
        Value::Int(n) => Seed::Number(n),
        Value::String(secret) => Seed::Secret(secret.to_vec()),
        _ => Seed::None,
    };
    let mut digest = algorithm.digest(&data, &seed);
    if let Value::String(key) = get(&object, "key")
        && !key.is_empty()
    {
        digest = algorithm.hmac_outer(&key, &digest);
    }
    set(&object, "data", Value::Null);
    Ok(output(digest, args.bool(1)))
}

pub fn hash_copy(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (object, _) = open_context(interp, args)?;
    let copy = interp.new_internal_object(CLASS)?;
    let props = object.props.borrow().clone();
    let old = copy.props.replace(props);
    drop(old);
    Ok(Value::Object(copy))
}
