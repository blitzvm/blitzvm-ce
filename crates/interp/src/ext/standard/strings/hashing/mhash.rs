//! The `mhash*` functions, deprecated names for some of `hash`.
//!
//! Translated from php-src 8.6 ext/hash/hash.c (Copyright The PHP Group and
//! Contributors; authors Sara Golemon, Rasmus Lerdorf and others), Modified
//! BSD License (BSD-3-Clause).

use super::algorithms::{Algorithm, Seed};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

/// The constant's name and the `hash` algorithm, by the number `mhash` takes.
const BY_NUMBER: [Option<(&str, &str)>; 42] = [
    Some(("CRC32", "crc32")),
    Some(("MD5", "md5")),
    Some(("SHA1", "sha1")),
    Some(("HAVAL256", "haval256,3")),
    None,
    Some(("RIPEMD160", "ripemd160")),
    None,
    Some(("TIGER", "tiger192,3")),
    Some(("GOST", "gost")),
    Some(("CRC32B", "crc32b")),
    Some(("HAVAL224", "haval224,3")),
    Some(("HAVAL192", "haval192,3")),
    Some(("HAVAL160", "haval160,3")),
    Some(("HAVAL128", "haval128,3")),
    Some(("TIGER128", "tiger128,3")),
    Some(("TIGER160", "tiger160,3")),
    Some(("MD4", "md4")),
    Some(("SHA256", "sha256")),
    Some(("ADLER32", "adler32")),
    Some(("SHA224", "sha224")),
    Some(("SHA512", "sha512")),
    Some(("SHA384", "sha384")),
    Some(("WHIRLPOOL", "whirlpool")),
    Some(("RIPEMD128", "ripemd128")),
    Some(("RIPEMD256", "ripemd256")),
    Some(("RIPEMD320", "ripemd320")),
    None,
    Some(("SNEFRU256", "snefru256")),
    Some(("MD2", "md2")),
    Some(("FNV132", "fnv132")),
    Some(("FNV1A32", "fnv1a32")),
    Some(("FNV164", "fnv164")),
    Some(("FNV1A64", "fnv1a64")),
    Some(("JOAAT", "joaat")),
    Some(("CRC32C", "crc32c")),
    Some(("MURMUR3A", "murmur3a")),
    Some(("MURMUR3C", "murmur3c")),
    Some(("MURMUR3F", "murmur3f")),
    Some(("XXH32", "xxh32")),
    Some(("XXH64", "xxh64")),
    Some(("XXH3", "xxh3")),
    Some(("XXH128", "xxh128")),
];

pub(super) fn register(table: &mut Table) {
    table.add("mhash", mhash);
    table.add("mhash_count", count);
    table.add("mhash_get_block_size", block_size);
    table.add("mhash_get_hash_name", hash_name);
    table.add("mhash_keygen_s2k", keygen_s2k);
}

fn entry(number: i64) -> Option<(&'static str, &'static Algorithm)> {
    let (name, algorithm) = BY_NUMBER.get(usize::try_from(number).ok()?).copied().flatten()?;
    Some((name, Algorithm::find(algorithm.as_bytes())?))
}

fn mhash(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some((_, algorithm)) = entry(args.int(0)) else {
        return Ok(Value::Bool(false));
    };
    let data = args.str(1);
    Ok(Value::str(match args.non_null(2) {
        Some(_) => algorithm.hmac(&args.str(2), &data),
        None => algorithm.digest(&data, &Seed::None),
    }))
}

fn count(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(BY_NUMBER.len() as i64 - 1))
}

fn block_size(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(match entry(args.int(0)) {
        Some((_, algorithm)) => Value::Int(algorithm.digest(b"", &Seed::None).len() as i64),
        None => Value::Bool(false),
    })
}

fn hash_name(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(entry(args.int(0)).map_or(Value::Bool(false), |(name, _)| Value::from(name)))
}

/// The salted S2K key derivation of RFC 4880.
fn keygen_s2k(interp: &Interp, args: &mut Args) -> Result<Value> {
    // PHP keeps only the low half of the length.
    let length = args.int(3) as i32;
    let Ok(length @ 1..) = usize::try_from(length) else {
        return Err(interp.value_error("mhash_keygen_s2k(): Argument #4 ($length) must be a greater than 0"));
    };
    let Some((_, algorithm)) = entry(args.int(0)) else {
        return Ok(Value::Bool(false));
    };
    interp.check_allocation(length)?;
    let password = args.str(1);
    let mut salt = args.str(2).to_vec();
    salt.resize(8, 0);
    let mut key = Vec::new();
    let mut zeros = 0;
    while key.len() < length {
        let mut input = vec![0; zeros];
        input.extend_from_slice(&salt);
        input.extend_from_slice(&password);
        key.extend(algorithm.digest(&input, &Seed::None));
        zeros += 1;
    }
    key.truncate(length);
    Ok(Value::str(key))
}
