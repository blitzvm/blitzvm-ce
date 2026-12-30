//! `md5`, `sha1`, `crc32`, the `hash*` functions and `uniqid`.
//!
//! Translated from php-src 8.6 ext/hash/hash.c and ext/standard/uniqid.c (argument checks and
//! messages)
//! (Copyright The PHP Group and Contributors; authors Sara Golemon, Rasmus Lerdorf and others),
//! Modified BSD License (BSD-3-Clause).

mod algorithms;
mod checksums;
mod context;
mod haval;
mod haval_tables;
mod mhash;
mod snefru;
mod snefru_tables;
mod tiger;
mod tiger_tables;

/// The HashContext class, declared before every script.
pub const PRELUDE: &str = include_str!("hashing/hash_context.php");

use crate::builtin::{method, Args, Table};
use crate::control::Result;
use crate::ext::standard::file::{open_with_context, read_to_end, read_whole, Stream};
use crate::interp::Interp;
use algorithms::{Algorithm, Seed, ALGORITHMS};
use blitz_runtime::{Array, Key, Value};
use std::rc::Rc;
use std::cell::Cell;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn register(table: &mut Table) {
    table.add("md5", md5);
    table.add("md5_file", md5_file);
    table.add("sha1", sha1);
    table.add("sha1_file", sha1_file);
    table.add("crc32", crc32);
    table.add("hash", hash);
    table.add("hash_file", hash_file);
    table.add("hash_hmac", hash_hmac);
    table.add("hash_hmac_file", hash_hmac_file);
    table.add("hash_algos", hash_algos);
    table.add("hash_hmac_algos", hash_hmac_algos);
    table.add("hash_pbkdf2", hash_pbkdf2);
    table.add("hash_hkdf", hash_hkdf);
    table.add("hash_init", context::hash_init);
    table.add("hash_update", context::hash_update);
    table.add("hash_update_file", context::hash_update_file);
    table.add("hash_update_stream", context::hash_update_stream);
    table.add("hash_final", context::hash_final);
    table.add("hash_copy", context::hash_copy);
    table.add("uniqid", uniqid);
    mhash::register(table);
    // PHP refuses anything but strings here instead of converting, so the
    // parameters are declared as `mixed` and checked by the handler.
    let mut equals = method("hash_equals", "known_string:mixed:;user_string:mixed:", 2, hash_equals);
    // Both are `#[\SensitiveParameter]`.
    equals.secret = 0b11;
    table.functions.insert(b"hash_equals".to_vec(), Rc::new(equals));
}

pub fn hex(bytes: &[u8]) -> Vec<u8> {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes.iter().flat_map(|&b| [DIGITS[usize::from(b >> 4)], DIGITS[usize::from(b & 15)]]).collect()
}

/// A digest as the `$binary` parameter wants it.
fn output(digest: Vec<u8>, binary: bool) -> Value {
    Value::str(if binary { digest } else { hex(&digest) })
}

fn plain_digest(name: &str, data: &[u8]) -> Vec<u8> {
    Algorithm::find(name.as_bytes()).map(|a| a.digest(data, &Seed::None)).unwrap_or_default()
}

/// The contents of the file named by argument `index`; `None` after the
/// warning PHP gives when it cannot be opened.
fn read_file(interp: &Interp, args: &Args, index: usize) -> Result<Option<Vec<u8>>> {
    open_file(interp, args, index)?.map(|stream| read_whole(interp, stream)).transpose()
}

fn open_file(interp: &Interp, args: &Args, index: usize) -> Result<Option<Stream>> {
    let name = args.str(index);
    let function = &args.function.name;
    if name.contains(&0) {
        let parameter = &args.function.params[index].name;
        return Err(interp.value_error(format!(
            "{function}(): Argument #{} (${parameter}) must not contain any null bytes",
            index + 1
        )));
    }
    if name.is_empty() {
        return Err(interp.value_error("Path must not be empty"));
    }
    open_with_context(interp, function, &name, b"rb", false, &Value::Null)
}

fn md5(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(output(plain_digest("md5", &args.str(0)), args.bool(1)))
}

fn sha1(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(output(plain_digest("sha1", &args.str(0)), args.bool(1)))
}

fn file_digest(interp: &Interp, args: &mut Args, algorithm: &str) -> Result<Value> {
    let data = match open_file(interp, args, 0)? {
        Some(stream) => read_to_end(interp, &args.function.name, stream)?,
        None => None,
    };
    Ok(match data {
        Some(data) => output(plain_digest(algorithm, &data), args.bool(1)),
        None => Value::Bool(false),
    })
}

fn md5_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    file_digest(interp, args, "md5")
}

fn sha1_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    file_digest(interp, args, "sha1")
}

fn crc32(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(i64::from(checksums::crc32_value(&args.str(0)))))
}

/// The `options` array of `hash()`: a `seed`, or for xxh3 a `secret`.
fn options_seed(interp: &Interp, algorithm: &Algorithm, args: &Args, index: usize) -> Result<Seed> {
    if !algorithm.takes_seed() {
        return Ok(Seed::None);
    }
    let options = args.array(index);
    let seed = options.get(&Key::from("seed"));
    let secret = match algorithm.name {
        "xxh3" | "xxh128" => options.get(&Key::from("secret")),
        _ => None,
    };
    let name = algorithm.name;
    let function = &args.function.name;
    if seed.is_some() && secret.is_some() {
        return Err(interp.error(format!("{name}: Only one of seed or secret is to be passed for initialization")));
    }
    match seed {
        Some(Value::Int(n)) => return Ok(Seed::Number(n)),
        Some(_) => {
            let consequence = if name == "xxh3" || name == "xxh128" {
                "it is ignored"
            } else {
                "it is the same as setting the seed to 0"
            };
            interp.deprecated(format!(
                "{function}(): Passing a seed of a type other than int is deprecated because {consequence}"
            ))?;
        }
        None => {}
    }
    let Some(secret) = secret else {
        return Ok(Seed::None);
    };
    if !matches!(secret, Value::String(_)) {
        interp.deprecated(format!(
            "{function}(): Passing a secret of a type other than string is deprecated because it implicitly converts to a string, potentially hiding bugs"
        ))?;
    }
    let mut secret = interp.to_string(&secret)?.to_vec();
    if secret.len() < 136 {
        return Err(interp.error(format!("{name}: Secret length must be >= 136 bytes, {} bytes passed", secret.len())));
    }
    if secret.len() > 256 {
        interp.warning(format!("{function}(): {name}: Secret content exceeding 256 bytes discarded"))?;
        secret.truncate(256);
    }
    Ok(Seed::Secret(secret))
}

fn any_algorithm(interp: &Interp, args: &Args) -> Result<&'static Algorithm> {
    Algorithm::find(&args.str(0)).ok_or_else(|| {
        interp.value_error(format!("{}(): Argument #1 ($algo) must be a valid hashing algorithm", args.function.name))
    })
}

fn cryptographic_algorithm(interp: &Interp, args: &Args) -> Result<&'static Algorithm> {
    Algorithm::find(&args.str(0)).filter(|a| a.cryptographic).ok_or_else(|| {
        interp.value_error(format!(
            "{}(): Argument #1 ($algo) must be a valid cryptographic hashing algorithm",
            args.function.name
        ))
    })
}

fn hash(interp: &Interp, args: &mut Args) -> Result<Value> {
    let algorithm = any_algorithm(interp, args)?;
    let seed = options_seed(interp, algorithm, args, 3)?;
    Ok(output(algorithm.digest(&args.str(1), &seed), args.bool(2)))
}

fn hash_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let algorithm = any_algorithm(interp, args)?;
    let Some(data) = read_file(interp, args, 1)? else {
        return Ok(Value::Bool(false));
    };
    let seed = options_seed(interp, algorithm, args, 3)?;
    Ok(output(algorithm.digest(&data, &seed), args.bool(2)))
}

fn hash_hmac(interp: &Interp, args: &mut Args) -> Result<Value> {
    let algorithm = cryptographic_algorithm(interp, args)?;
    Ok(output(algorithm.hmac(&args.str(2), &args.str(1)), args.bool(3)))
}

fn hash_hmac_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let algorithm = cryptographic_algorithm(interp, args)?;
    Ok(match read_file(interp, args, 1)? {
        Some(data) => output(algorithm.hmac(&args.str(2), &data), args.bool(3)),
        None => Value::Bool(false),
    })
}

fn names(cryptographic_only: bool) -> Value {
    let names = ALGORITHMS.iter().filter(|a| a.cryptographic || !cryptographic_only).map(|a| Value::from(a.name));
    Value::array(Array::from_values(names))
}

fn hash_algos(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(names(false))
}

fn hash_hmac_algos(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(names(true))
}

/// PBKDF2 (RFC 2898) with HMAC.
fn hash_pbkdf2(interp: &Interp, args: &mut Args) -> Result<Value> {
    let algorithm = cryptographic_algorithm(interp, args)?;
    let password = args.str(1);
    let salt = args.str(2);
    let iterations = args.int(3);
    let length = args.int(4);
    let binary = args.bool(5);
    if salt.len() > i32::MAX as usize - 4 {
        return Err(interp.value_error("hash_pbkdf2(): Argument #3 ($salt) must be less than or equal to INT_MAX - 4 bytes"));
    }
    if iterations <= 0 {
        return Err(interp.value_error("hash_pbkdf2(): Argument #4 ($iterations) must be greater than 0"));
    }
    if length < 0 {
        return Err(interp.value_error("hash_pbkdf2(): Argument #5 ($length) must be greater than or equal to 0"));
    }
    // `length` counts characters of the output, so half as many bytes of hex.
    let wanted = (length > 0).then_some(length as usize);
    let bytes = wanted.map(|n| if binary { n } else { n.div_ceil(2) });
    interp.check_allocation(wanted.unwrap_or(0))?;

    let mut derived = Vec::new();
    let mut block: u32 = 1;
    loop {
        let mut first = salt.to_vec();
        first.extend_from_slice(&block.to_be_bytes());
        let mut digest = algorithm.hmac(&password, &first);
        let mut result = digest.clone();
        for _ in 1..iterations {
            digest = algorithm.hmac(&password, &digest);
            for (total, byte) in result.iter_mut().zip(&digest) {
                *total ^= byte;
            }
        }
        derived.extend_from_slice(&result);
        if derived.len() >= bytes.unwrap_or(1) {
            break;
        }
        block += 1;
    }
    if let Some(bytes) = bytes {
        derived.truncate(bytes);
    }
    let mut out = if binary { derived } else { hex(&derived) };
    if let Some(wanted) = wanted {
        out.truncate(wanted);
    }
    Ok(Value::str(out))
}

/// HKDF (RFC 5869).
fn hash_hkdf(interp: &Interp, args: &mut Args) -> Result<Value> {
    let algorithm = cryptographic_algorithm(interp, args)?;
    let input = args.str(1);
    let info = args.str(3);
    let salt = args.str(4);
    if input.is_empty() {
        return Err(interp.value_error("hash_hkdf(): Argument #2 ($key) must not be empty"));
    }
    let size = plain_digest(algorithm.name, b"").len();
    let length = match args.int(2) {
        n if n < 0 => {
            return Err(interp.value_error("hash_hkdf(): Argument #3 ($length) must be greater than or equal to 0"))
        }
        0 => size,
        n if n as u64 > size as u64 * 255 => {
            return Err(interp.value_error(format!(
                "hash_hkdf(): Argument #3 ($length) must be less than or equal to {}",
                size * 255
            )))
        }
        n => n as usize,
    };
    let key = algorithm.hmac(&salt, &input);
    let mut derived = Vec::new();
    let mut previous = Vec::new();
    let mut counter: u8 = 1;
    while derived.len() < length {
        let mut message = previous;
        message.extend_from_slice(&info);
        message.push(counter);
        previous = algorithm.hmac(&key, &message);
        derived.extend_from_slice(&previous);
        counter = counter.wrapping_add(1);
    }
    derived.truncate(length);
    Ok(Value::str(derived))
}

fn hash_equals(interp: &Interp, args: &mut Args) -> Result<Value> {
    for (i, name) in ["known_string", "user_string"].iter().enumerate() {
        if !matches!(args.get(i), Value::String(_)) {
            return Err(interp.type_error(format!(
                "hash_equals(): Argument #{} (${name}) must be of type string, {} given",
                i + 1,
                args.get(i).type_name()
            )));
        }
    }
    let (known, user) = (args.str(0), args.str(1));
    // Every byte is looked at, so the time does not say where they differ.
    let different = known.iter().zip(user.iter()).fold(0, |acc, (a, b)| acc | (a ^ b));
    Ok(Value::Bool(known.len() == user.len() && different == 0))
}

/// The time of the last `uniqid()`, so that no two are alike.
#[derive(Default)]
struct LastId(Cell<u128>);

fn uniqid(interp: &Interp, args: &mut Args) -> Result<Value> {
    let microseconds = || SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros());
    let last = interp.state::<LastId>();
    let mut now = microseconds();
    while now == last.0.get() {
        now = microseconds();
    }
    last.0.set(now);
    let mut id = args.str(0).to_vec();
    let seconds = now / 1_000_000;
    let rest = now % 1_000_000;
    id.extend_from_slice(format!("{:08x}{rest:05x}", seconds as u32).as_bytes());
    if args.bool(1) {
        let mut random = [0u8; 4];
        // Without a random source the digits after the dot stay zero.
        let _ = getrandom::fill(&mut random);
        let fraction = f64::from(u32::from_ne_bytes(random)) / f64::from(u32::MAX) * 10.0;
        id.extend_from_slice(format!("{fraction:.8}").as_bytes());
    }
    Ok(Value::str(id))
}
