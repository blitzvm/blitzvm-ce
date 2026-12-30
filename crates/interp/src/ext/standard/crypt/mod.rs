//! `crypt()`. The hash schemes, chosen by the start of the salt as in
//! `ext/standard/crypt.c` of php-src. DES and extended DES come from the
//! `pwhash` crate; the MD5 and SHA schemes follow their published
//! descriptions.

mod blowfish;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
use md5::Md5;
use pwhash::{bsdi_crypt, unix_crypt, HashSetup};
use sha2::{Digest, Sha256, Sha512};

pub fn register(table: &mut Table) {
    table.add("crypt", crypt_function);
}

fn crypt_function(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let salt = args.str(1);
    Ok(Value::str(crypt(&args.str(0), &salt).unwrap_or_else(|| {
        if salt.starts_with(b"*0") { b"*1".to_vec() } else { b"*0".to_vec() }
    })))
}

/// The longest salt that is looked at (`PHP_MAX_SALT_LEN`).
pub const MAX_SALT: usize = 123;

/// The alphabet of the hashes and of DES salts.
const ITOA64: &[u8; 64] = b"./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// Both arguments are C strings: they end at a NUL byte. `None` for a salt no
/// scheme takes.
pub fn crypt(password: &[u8], salt: &[u8]) -> Option<Vec<u8>> {
    let password = c_string(password);
    let salt = c_string(&salt[..salt.len().min(MAX_SALT)]);
    match salt {
        [b'*', b'0' | b'1', ..] => None,
        [b'$', b'1', b'$', rest @ ..] => Some(md5_crypt(password, rest)),
        [b'$', b'5', b'$', rest @ ..] => sha_crypt::<Sha256>(password, rest, "$5$", &SHA256_ORDER),
        [b'$', b'6', b'$', rest @ ..] => sha_crypt::<Sha512>(password, rest, "$6$", &SHA512_ORDER),
        [b'$', b'2', ..] => blowfish::hash(password, salt),
        [b'_', rest @ ..] => extended_des(password, rest),
        [a, b, ..] if ITOA64.contains(a) && ITOA64.contains(b) => {
            #[allow(deprecated)]
            let hash = unix_crypt::hash_with(std::str::from_utf8(&salt[..2]).ok()?, password);
            hash.ok().map(String::into_bytes)
        }
        _ => None,
    }
}

fn c_string(text: &[u8]) -> &[u8] {
    text.split(|&b| b == 0).next().unwrap_or_default()
}

/// `_`, four characters of count and four of salt.
fn extended_des(password: &[u8], rest: &[u8]) -> Option<Vec<u8>> {
    let setting = rest.get(..8)?;
    let digit = |b: &u8| ITOA64.iter().position(|c| c == b).map(|n| n as u32);
    let count = setting[..4].iter().rev().try_fold(0, |n, b| Some(n << 6 | digit(b)?))?;
    setting[4..].iter().try_for_each(|b| digit(b).map(|_| ()))?;
    if count == 0 {
        return None;
    }
    let salt = std::str::from_utf8(&setting[4..]).ok()?;
    #[allow(deprecated)]
    let hash = bsdi_crypt::hash_with(HashSetup { salt: Some(salt), rounds: Some(count) }, password);
    hash.ok().map(String::into_bytes)
}

/// Appends `count` characters for the bits of `value`, lowest first.
fn to64(out: &mut Vec<u8>, mut value: u32, count: usize) {
    for _ in 0..count {
        out.push(ITOA64[value as usize & 63]);
        value >>= 6;
    }
}

/// The digest repeated or cut to `length` bytes.
fn stretched(digest: &[u8], length: usize) -> Vec<u8> {
    digest.iter().copied().cycle().take(length).collect()
}

fn md5_crypt(password: &[u8], rest: &[u8]) -> Vec<u8> {
    let salt = rest.split(|&b| b == b'$').next().unwrap_or_default();
    let salt = &salt[..salt.len().min(8)];
    let alternate = Md5::new().chain_update(password).chain_update(salt).chain_update(password).finalize();
    let mut first = Md5::new().chain_update(password).chain_update(b"$1$").chain_update(salt);
    first.update(stretched(&alternate, password.len()));
    let mut length = password.len();
    while length > 0 {
        first.update(if length & 1 == 1 { &[0][..] } else { &password[..1] });
        length >>= 1;
    }
    let mut digest = first.finalize();
    for round in 0..1000 {
        let mut next = Md5::new();
        next.update(if round & 1 == 1 { password } else { &digest[..] });
        if round % 3 != 0 {
            next.update(salt);
        }
        if round % 7 != 0 {
            next.update(password);
        }
        next.update(if round & 1 == 1 { &digest[..] } else { password });
        digest = next.finalize();
    }
    let mut out = [b"$1$", salt, b"$"].concat();
    for [a, b, c] in [[0, 6, 12], [1, 7, 13], [2, 8, 14], [3, 9, 15], [4, 10, 5]] {
        to64(&mut out, u32::from(digest[a]) << 16 | u32::from(digest[b]) << 8 | u32::from(digest[c]), 4);
    }
    to64(&mut out, u32::from(digest[11]), 2);
    out
}

/// The bytes of the digest in the order they are written, three at a time.
const SHA256_ORDER: [usize; 32] = [
    0, 10, 20, 21, 1, 11, 12, 22, 2, 3, 13, 23, 24, 4, 14, 15, 25, 5, 6, 16, 26, 27, 7, 17, 18, 28, 8, 9, 19, 29, 31,
    30,
];
const SHA512_ORDER: [usize; 64] = [
    0, 21, 42, 22, 43, 1, 44, 2, 23, 3, 24, 45, 25, 46, 4, 47, 5, 26, 6, 27, 48, 28, 49, 7, 50, 8, 29, 9, 30, 51, 31,
    52, 10, 53, 11, 32, 12, 33, 54, 34, 55, 13, 56, 14, 35, 15, 36, 57, 37, 58, 16, 59, 17, 38, 18, 39, 60, 40, 61,
    19, 62, 20, 41, 63,
];

fn sha_crypt<D: Digest>(password: &[u8], mut rest: &[u8], magic: &str, order: &[usize]) -> Option<Vec<u8>> {
    let mut rounds = 5000;
    let mut stated = false;
    if let Some(number) = rest.strip_prefix(b"rounds=") {
        let digits = number.iter().take_while(|b| b.is_ascii_digit()).count();
        if number.get(digits) == Some(&b'$') {
            let text = std::str::from_utf8(&number[..digits]).ok()?;
            rounds = if text.is_empty() { 0 } else { text.parse::<u64>().unwrap_or(u64::MAX) };
            if !(1000..=999_999_999).contains(&rounds) {
                return None;
            }
            stated = true;
            rest = &number[digits + 1..];
        }
    }
    let salt = rest.split(|&b| b == b'$').next().unwrap_or_default();
    let salt = &salt[..salt.len().min(16)];

    let alternate = D::new().chain_update(password).chain_update(salt).chain_update(password).finalize();
    let mut first = D::new().chain_update(password).chain_update(salt);
    first.update(stretched(&alternate, password.len()));
    let mut length = password.len();
    while length > 0 {
        first.update(if length & 1 == 1 { &alternate[..] } else { password });
        length >>= 1;
    }
    let mut digest = first.finalize();

    let mut of_password = D::new();
    for _ in 0..password.len() {
        of_password.update(password);
    }
    let password_bytes = stretched(&of_password.finalize(), password.len());
    let mut of_salt = D::new();
    for _ in 0..16 + usize::from(digest[0]) {
        of_salt.update(salt);
    }
    let salt_bytes = stretched(&of_salt.finalize(), salt.len());

    for round in 0..rounds {
        let mut next = D::new();
        next.update(if round & 1 == 1 { &password_bytes[..] } else { &digest[..] });
        if round % 3 != 0 {
            next.update(&salt_bytes);
        }
        if round % 7 != 0 {
            next.update(&password_bytes);
        }
        next.update(if round & 1 == 1 { &digest[..] } else { &password_bytes[..] });
        digest = next.finalize();
    }

    let mut out = magic.as_bytes().to_vec();
    if stated {
        out.extend(format!("rounds={rounds}$").bytes());
    }
    out.extend_from_slice(salt);
    out.push(b'$');
    for group in order.chunks(3) {
        let value = group.iter().fold(0, |n, &i| n << 8 | u32::from(digest[i]));
        to64(&mut out, value, [2, 3, 4][group.len() - 1]);
    }
    Some(out)
}