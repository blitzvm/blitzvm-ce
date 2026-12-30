//! The algorithms of the hash extension, in `hash_algos()` order.
//!
//! Follows `ext/hash/hash.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{checksums, haval, snefru, tiger};
use sha2::Digest;

/// What the `options` array of `hash()` can carry.
#[derive(Clone)]
pub enum Seed {
    None,
    Number(i64),
    Secret(Vec<u8>),
}

pub struct Algorithm {
    pub name: &'static str,
    /// The block length HMAC pads keys to.
    pub block_size: usize,
    /// Only these may be used with HMAC, PBKDF2 and HKDF.
    pub cryptographic: bool,
    digest: fn(&[u8], &Seed) -> Vec<u8>,
}

impl Algorithm {
    pub fn find(name: &[u8]) -> Option<&'static Algorithm> {
        ALGORITHMS.iter().find(|a| a.name.as_bytes().eq_ignore_ascii_case(name))
    }

    pub fn digest(&self, data: &[u8], seed: &Seed) -> Vec<u8> {
        (self.digest)(data, seed)
    }

    /// The algorithms whose options include a seed.
    pub fn takes_seed(&self) -> bool {
        self.name.starts_with("murmur") || self.name.starts_with("xxh")
    }

    /// HMAC (RFC 2104): `H(key ^ opad, H(key ^ ipad, message))`.
    pub fn hmac(&self, key: &[u8], message: &[u8]) -> Vec<u8> {
        let pad = self.hmac_key(key);
        let mut inner: Vec<u8> = pad.iter().map(|b| b ^ 0x36).collect();
        inner.extend_from_slice(message);
        self.hmac_outer(&pad, &self.digest(&inner, &Seed::None))
    }

    /// The key as one block: longer keys are hashed first.
    pub fn hmac_key(&self, key: &[u8]) -> Vec<u8> {
        let mut block = if key.len() > self.block_size { self.digest(key, &Seed::None) } else { key.to_vec() };
        block.resize(self.block_size, 0);
        block
    }

    pub fn hmac_outer(&self, key_block: &[u8], inner_digest: &[u8]) -> Vec<u8> {
        let mut outer: Vec<u8> = key_block.iter().map(|b| b ^ 0x5C).collect();
        outer.extend_from_slice(inner_digest);
        self.digest(&outer, &Seed::None)
    }
}

fn of<H: Digest>(data: &[u8]) -> Vec<u8> {
    H::digest(data).to_vec()
}

fn number(seed: &Seed) -> u64 {
    match seed {
        Seed::Number(n) => *n as u64,
        _ => 0,
    }
}

fn xxh3(data: &[u8], seed: &Seed) -> Vec<u8> {
    use xxhash_rust::xxh3::{xxh3_64_with_secret, xxh3_64_with_seed};
    let hash = match seed {
        Seed::Secret(secret) => xxh3_64_with_secret(data, secret),
        other => xxh3_64_with_seed(data, number(other)),
    };
    hash.to_be_bytes().to_vec()
}

fn xxh128(data: &[u8], seed: &Seed) -> Vec<u8> {
    use xxhash_rust::xxh3::{xxh3_128_with_secret, xxh3_128_with_seed};
    let hash = match seed {
        Seed::Secret(secret) => xxh3_128_with_secret(data, secret),
        other => xxh3_128_with_seed(data, number(other)),
    };
    hash.to_be_bytes().to_vec()
}

macro_rules! algorithms {
    ($($name:literal, $block:literal, $crypto:literal, $digest:expr;)*) => {
        pub const ALGORITHMS: &[Algorithm] =
            &[$(Algorithm { name: $name, block_size: $block, cryptographic: $crypto, digest: $digest }),*];
    };
}

algorithms! {
    "md2", 16, true, |d, _| of::<md2::Md2>(d);
    "md4", 64, true, |d, _| of::<md4::Md4>(d);
    "md5", 64, true, |d, _| of::<md5::Md5>(d);
    "sha1", 64, true, |d, _| of::<sha1::Sha1>(d);
    "sha224", 64, true, |d, _| of::<sha2::Sha224>(d);
    "sha256", 64, true, |d, _| of::<sha2::Sha256>(d);
    "sha384", 128, true, |d, _| of::<sha2::Sha384>(d);
    "sha512/224", 128, true, |d, _| of::<sha2::Sha512_224>(d);
    "sha512/256", 128, true, |d, _| of::<sha2::Sha512_256>(d);
    "sha512", 128, true, |d, _| of::<sha2::Sha512>(d);
    "sha3-224", 144, true, |d, _| of::<sha3::Sha3_224>(d);
    "sha3-256", 136, true, |d, _| of::<sha3::Sha3_256>(d);
    "sha3-384", 104, true, |d, _| of::<sha3::Sha3_384>(d);
    "sha3-512", 72, true, |d, _| of::<sha3::Sha3_512>(d);
    "ripemd128", 64, true, |d, _| of::<ripemd::Ripemd128>(d);
    "ripemd160", 64, true, |d, _| of::<ripemd::Ripemd160>(d);
    "ripemd256", 64, true, |d, _| of::<ripemd::Ripemd256>(d);
    "ripemd320", 64, true, |d, _| of::<ripemd::Ripemd320>(d);
    "whirlpool", 64, true, |d, _| of::<whirlpool::Whirlpool>(d);
    "tiger128,3", 64, true, |d, _| tiger::tiger(d, 3, 16);
    "tiger160,3", 64, true, |d, _| tiger::tiger(d, 3, 20);
    "tiger192,3", 64, true, |d, _| tiger::tiger(d, 3, 24);
    "tiger128,4", 64, true, |d, _| tiger::tiger(d, 4, 16);
    "tiger160,4", 64, true, |d, _| tiger::tiger(d, 4, 20);
    "tiger192,4", 64, true, |d, _| tiger::tiger(d, 4, 24);
    "snefru", 32, true, |d, _| snefru::snefru(d);
    "snefru256", 32, true, |d, _| snefru::snefru(d);
    "gost", 32, true, |d, _| of::<gost94::Gost94Test>(d);
    "gost-crypto", 32, true, |d, _| of::<gost94::Gost94CryptoPro>(d);
    "adler32", 4, false, |d, _| checksums::adler32(d);
    "crc32", 4, false, |d, _| checksums::crc32(d);
    "crc32b", 4, false, |d, _| checksums::crc32b(d);
    "crc32c", 4, false, |d, _| checksums::crc32c(d);
    "fnv132", 4, false, |d, _| checksums::fnv32(d, false);
    "fnv1a32", 4, false, |d, _| checksums::fnv32(d, true);
    "fnv164", 4, false, |d, _| checksums::fnv64(d, false);
    "fnv1a64", 4, false, |d, _| checksums::fnv64(d, true);
    "joaat", 4, false, |d, _| checksums::joaat(d);
    "murmur3a", 4, false, |d, s| checksums::murmur3a(d, number(s) as u32);
    "murmur3c", 4, false, |d, s| checksums::murmur3c(d, number(s) as u32);
    "murmur3f", 8, false, |d, s| checksums::murmur3f(d, number(s));
    "xxh32", 4, false, |d, s| xxhash_rust::xxh32::xxh32(d, number(s) as u32).to_be_bytes().to_vec();
    "xxh64", 8, false, |d, s| xxhash_rust::xxh64::xxh64(d, number(s)).to_be_bytes().to_vec();
    "xxh3", 8, false, xxh3;
    "xxh128", 8, false, xxh128;
    "haval128,3", 128, true, |d, _| haval::haval(d, 3, 128);
    "haval160,3", 128, true, |d, _| haval::haval(d, 3, 160);
    "haval192,3", 128, true, |d, _| haval::haval(d, 3, 192);
    "haval224,3", 128, true, |d, _| haval::haval(d, 3, 224);
    "haval256,3", 128, true, |d, _| haval::haval(d, 3, 256);
    "haval128,4", 128, true, |d, _| haval::haval(d, 4, 128);
    "haval160,4", 128, true, |d, _| haval::haval(d, 4, 160);
    "haval192,4", 128, true, |d, _| haval::haval(d, 4, 192);
    "haval224,4", 128, true, |d, _| haval::haval(d, 4, 224);
    "haval256,4", 128, true, |d, _| haval::haval(d, 4, 256);
    "haval128,5", 128, true, |d, _| haval::haval(d, 5, 128);
    "haval160,5", 128, true, |d, _| haval::haval(d, 5, 160);
    "haval192,5", 128, true, |d, _| haval::haval(d, 5, 192);
    "haval224,5", 128, true, |d, _| haval::haval(d, 5, 224);
    "haval256,5", 128, true, |d, _| haval::haval(d, 5, 256);
}
