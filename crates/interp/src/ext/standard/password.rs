//! `password_hash` and its kind, following `ext/standard/password.c` of
//! php-src (see THIRD_PARTY_NOTICES).

use crate::builtin::{Args, Table};
use crate::control::{Result, Unwind};
use crate::ext::standard::crypt::crypt;
use crate::interp::Interp;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::{Algorithm, Argon2, Params, Version};
use blitz_runtime::{Array, Value};

pub fn register(table: &mut Table) {
    table.add("password_hash", password_hash);
    table.add("password_verify", password_verify);
    table.add("password_get_info", password_get_info);
    table.add("password_needs_rehash", password_needs_rehash);
    table.add("password_algos", password_algos);
}

const BCRYPT_COST: i64 = 12;
const MEMORY_COST: i64 = 65536;
const TIME_COST: i64 = 4;
const THREADS: i64 = 1;
/// KiB. More than this is refused rather than allocated.
const MEMORY_LIMIT: i64 = 1 << 21;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Bcrypt,
    Argon2i,
    Argon2id,
}

impl Kind {
    /// The algorithm an argument names: a string, or the old numbers.
    fn named(algo: Option<Value>) -> Option<Kind> {
        match algo {
            None | Some(Value::Int(0 | 1)) => Some(Kind::Bcrypt),
            Some(Value::Int(2)) => Some(Kind::Argon2i),
            Some(Value::Int(3)) => Some(Kind::Argon2id),
            Some(Value::String(name)) => match name.as_slice() {
                b"2y" => Some(Kind::Bcrypt),
                b"argon2i" => Some(Kind::Argon2i),
                b"argon2id" => Some(Kind::Argon2id),
                _ => None,
            },
            Some(_) => None,
        }
    }

    /// The algorithm that wrote a hash.
    fn of(hash: &[u8]) -> Option<Kind> {
        if bcrypt_cost(hash).is_some() {
            Some(Kind::Bcrypt)
        } else if hash.starts_with(b"$argon2i$") {
            Some(Kind::Argon2i)
        } else if hash.starts_with(b"$argon2id$") {
            Some(Kind::Argon2id)
        } else {
            None
        }
    }

    fn name(self) -> &'static str {
        match self {
            Kind::Bcrypt => "bcrypt",
            Kind::Argon2i => "argon2i",
            Kind::Argon2id => "argon2id",
        }
    }

    fn id(self) -> &'static str {
        match self {
            Kind::Bcrypt => "2y",
            Kind::Argon2i => "argon2i",
            Kind::Argon2id => "argon2id",
        }
    }
}

/// The cost written in a `$2y$` hash.
fn bcrypt_cost(hash: &[u8]) -> Option<i64> {
    let [b'$', b'2', b'y', b'$', tens @ b'0'..=b'9', ones @ b'0'..=b'9', b'$', ..] = hash else {
        return None;
    };
    let cost = i64::from((tens - b'0') * 10 + (ones - b'0'));
    (hash.len() == 60 && (4..=31).contains(&cost)).then_some(cost)
}

/// The memory cost, time cost and threads of an argon2 hash.
fn argon2_costs(hash: &[u8]) -> (i64, i64, i64) {
    let text = String::from_utf8_lossy(hash);
    let part = |name: &str, default: i64| {
        text.split(['$', ','])
            .find_map(|part| part.strip_prefix(name))
            .and_then(|number| number.parse().ok())
            .unwrap_or(default)
    };
    (part("m=", MEMORY_COST), part("t=", TIME_COST), part("p=", THREADS))
}

fn option(options: &Array, name: &str, default: i64) -> i64 {
    options.get_str(name).map_or(default, |value| blitz_runtime::convert::to_int(&value))
}

fn options_of(args: &Args, index: usize) -> Array {
    match args.get(index) {
        Value::Array(options) => (*options).clone(),
        _ => Array::new(),
    }
}

fn salt<const N: usize>() -> [u8; N] {
    let mut salt = [0; N];
    // The system's generator does not fail once it is there.
    let _ = getrandom::fill(&mut salt);
    salt
}

fn password_hash(interp: &Interp, args: &mut Args) -> Result<Value> {
    let password = args.str(0);
    let Some(kind) = Kind::named(args.non_null(1)) else {
        return Err(interp.value_error("password_hash(): Argument #2 ($algo) must be a valid password hashing algorithm"));
    };
    let options = options_of(args, 2);
    let salted = options.get_str("salt").is_some();
    let ignored = || {
        if salted {
            interp.warning("password_hash(): The \"salt\" option has been ignored, since providing a custom salt is no longer supported")
        } else {
            Ok(())
        }
    };
    let hash = match kind {
        Kind::Bcrypt => {
            if password.contains(&0) {
                return Err(interp.value_error("Bcrypt password must not contain null character"));
            }
            let cost = option(&options, "cost", BCRYPT_COST);
            let Some(cost) = u32::try_from(cost).ok().filter(|c| (4..=31).contains(c)) else {
                return Err(interp.value_error(format!("Invalid bcrypt cost parameter specified: {cost}")));
            };
            ignored()?;
            bcrypt::hash_with_salt(password.as_slice(), cost, salt::<16>())
                .map_err(|error| interp.value_error(error.to_string()))?
                .format_for_version(bcrypt::Version::TwoY)
        }
        Kind::Argon2i | Kind::Argon2id => {
            let memory = option(&options, "memory_cost", MEMORY_COST);
            if !(8..=i64::from(u32::MAX)).contains(&memory) {
                return Err(interp.value_error("Memory cost is outside of allowed memory range"));
            }
            let time = option(&options, "time_cost", TIME_COST);
            if !(1..=i64::from(u32::MAX)).contains(&time) {
                return Err(interp.value_error("Time cost is outside of allowed time range"));
            }
            let threads = option(&options, "threads", THREADS);
            if !(1..=0xFF_FFFF).contains(&threads) {
                return Err(interp.value_error("Invalid number of threads"));
            }
            ignored()?;
            if memory > MEMORY_LIMIT {
                return Err(interp.value_error("Memory allocation error"));
            }
            argon2_hash(interp, kind, &password, [memory, time, threads])?
        }
    };
    Ok(Value::from(hash.as_str()))
}

fn argon2_hash(interp: &Interp, kind: Kind, password: &[u8], costs: [i64; 3]) -> Result<String> {
    let failed = |error: String| -> Unwind { interp.value_error(error) };
    let [memory, time, threads] = costs.map(|cost| cost as u32);
    if memory / 8 < threads {
        return Err(failed("Memory cost is too small".to_string()));
    }
    let algorithm = if kind == Kind::Argon2i { Algorithm::Argon2i } else { Algorithm::Argon2id };
    let params = Params::new(memory, time, threads, None).map_err(|e| failed(e.to_string()))?;
    let salt = SaltString::encode_b64(&salt::<16>()).map_err(|e| failed(e.to_string()))?;
    let hash = Argon2::new(algorithm, Version::V0x13, params)
        .hash_password(password, &salt)
        .map_err(|e| failed(e.to_string()))?;
    Ok(hash.to_string())
}

fn password_verify(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let password = args.str(0);
    let hash = args.str(1);
    let Ok(text) = std::str::from_utf8(&hash) else { return Ok(Value::Bool(false)) };
    let matches = if text.starts_with("$argon2i$") || text.starts_with("$argon2id$") {
        let (memory, _, _) = argon2_costs(&hash);
        memory <= MEMORY_LIMIT
            && PasswordHash::new(text).is_ok_and(|hash| Argon2::default().verify_password(&password, &hash).is_ok())
    } else {
        // Every other hash is one of `crypt()`'s.
        hash.len() >= 13 && crypt(&password, &hash).is_some_and(|made| made == *hash)
    };
    Ok(Value::Bool(matches))
}

fn password_get_info(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let hash = args.str(0);
    let kind = Kind::of(&hash);
    let mut options = Array::new();
    match kind {
        Some(Kind::Bcrypt) => options.set_str("cost", bcrypt_cost(&hash).unwrap_or(BCRYPT_COST)),
        Some(Kind::Argon2i | Kind::Argon2id) => {
            let (memory, time, threads) = argon2_costs(&hash);
            options.set_str("memory_cost", memory);
            options.set_str("time_cost", time);
            options.set_str("threads", threads);
        }
        None => {}
    }
    let mut info = Array::new();
    info.set_str("algo", kind.map_or(Value::Null, |k| Value::from(k.id())));
    info.set_str("algoName", kind.map_or("unknown", Kind::name));
    info.set_str("options", Value::array(options));
    Ok(Value::array(info))
}

fn password_needs_rehash(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let hash = args.str(0);
    let Some(wanted) = Kind::named(args.non_null(1)) else { return Ok(Value::Bool(false)) };
    if Kind::of(&hash) != Some(wanted) {
        return Ok(Value::Bool(true));
    }
    let options = options_of(args, 2);
    Ok(Value::Bool(match wanted {
        Kind::Bcrypt => bcrypt_cost(&hash) != Some(option(&options, "cost", BCRYPT_COST)),
        Kind::Argon2i | Kind::Argon2id => {
            let asked = (
                option(&options, "memory_cost", MEMORY_COST),
                option(&options, "time_cost", TIME_COST),
                option(&options, "threads", THREADS),
            );
            argon2_costs(&hash) != asked
        }
    }))
}

fn password_algos(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::array(Array::from_values(["2y", "argon2i", "argon2id"].map(Value::from))))
}
