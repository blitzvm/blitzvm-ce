//! Digests, symmetric encryption, key stretching and random bytes.
//!
//! Follows `ext/openssl/openssl.c` and `ext/openssl/openssl_backend_common.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{assign, boolean, list, noted, store, string, value_error, warn};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_openssl::names;
use blitz_openssl::openssl::cipher::Cipher;
use blitz_openssl::openssl::cipher_ctx::CipherCtx;
use blitz_openssl::openssl::error::ErrorStack;
use blitz_openssl::openssl::hash::{Hasher, MessageDigest};
use blitz_openssl::openssl::nid::Nid;
use blitz_runtime::Value;

const RAW_DATA: i64 = 1;
const ZERO_PADDING: i64 = 2;
const DONT_ZERO_PAD_KEY: i64 = 4;

pub fn register(table: &mut Table) {
    table.add("openssl_digest", digest);
    table.add("openssl_encrypt", encrypt);
    table.add("openssl_decrypt", decrypt);
    table.add("openssl_cipher_iv_length", cipher_iv_length);
    table.add("openssl_cipher_key_length", cipher_key_length);
    table.add("openssl_get_cipher_methods", get_cipher_methods);
    table.add("openssl_get_md_methods", get_md_methods);
    table.add("openssl_get_curve_names", get_curve_names);
    table.add("openssl_pbkdf2", pbkdf2);
    table.add("openssl_random_pseudo_bytes", random_pseudo_bytes);
}

/// The digest of a name, such as `sha256` or `RSA-SHA256`.
pub fn digest_by_name(name: &[u8]) -> Option<MessageDigest> {
    let name = std::str::from_utf8(name).ok()?;
    blitz_openssl::openssl::init();
    let found = MessageDigest::from_name(name).or_else(|| MessageDigest::from_name(&name.to_ascii_lowercase()));
    // A name with a NUL is none.
    found.filter(|_| !name.contains('\0'))
}

/// The digest of an `OPENSSL_ALGO_*` number.
pub fn digest_by_number(number: i64) -> Option<MessageDigest> {
    Some(match number {
        1 => MessageDigest::sha1(),
        2 => MessageDigest::md5(),
        3 => digest_by_name(b"md4")?,
        6 => MessageDigest::sha224(),
        7 => MessageDigest::sha256(),
        8 => MessageDigest::sha384(),
        9 => MessageDigest::sha512(),
        10 => MessageDigest::ripemd160(),
        _ => return None,
    })
}

pub fn cipher_by_name(name: &[u8]) -> Option<Cipher> {
    let name = std::str::from_utf8(name).ok().filter(|name| !name.contains('\0'))?;
    blitz_openssl::openssl::init();
    let found = Cipher::fetch(None, name, None).ok();
    // An unknown name is no error of the caller's.
    drop(ErrorStack::get());
    found
}

/// The cipher of an `OPENSSL_CIPHER_*` number.
pub fn cipher_by_number(number: i64) -> Option<Cipher> {
    const NAMES: [&str; 8] =
        ["RC2-40-CBC", "RC2-CBC", "RC2-64-CBC", "DES-CBC", "DES-EDE3-CBC", "AES-128-CBC", "AES-192-CBC", "AES-256-CBC"];
    cipher_by_name(NAMES.get(usize::try_from(number).ok()?)?.as_bytes())
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn digest(interp: &Interp, args: &mut Args) -> Result<Value> {
    // A digest no provider offers is still known by name, and fails in use.
    let name = args.str(1);
    let legacy = || MessageDigest::from_name(std::str::from_utf8(&name).ok().filter(|n| !n.contains('\0'))?);
    let Some(kind) = digest_by_name(&name).or_else(legacy) else {
        warn(interp, args, "Unknown digest algorithm")?;
        return boolean(false);
    };
    let data = args.str(0);
    let found = Hasher::new(kind).and_then(|mut hasher| {
        hasher.update(&data)?;
        hasher.finish()
    });
    Ok(match noted(interp, found) {
        Some(sum) if args.bool(2) => string(sum.to_vec()),
        Some(sum) => string(hex(&sum)),
        None => Value::Bool(false),
    })
}

// The modes of ciphers, as `EVP_CIPH_*_MODE`.
const CCM: i32 = 7;
const GCM: i32 = 6;
const SIV: i32 = 0x10004;
const OCB: i32 = 0x10003;
const WRAP: i32 = 0x10002;

struct Mode {
    number: i32,
    aead: bool,
}

fn mode_of(cipher: &Cipher) -> Mode {
    let number = names::cipher_mode(cipher);
    let aead = matches!(number, CCM | GCM | SIV | OCB) || names::cipher_nid(cipher) == Nid::from_raw(1018);
    Mode { number, aead }
}

/// The key, the IV and the settings of one encryption or decryption.
struct Job<'a> {
    cipher: Cipher,
    mode: Mode,
    password: &'a [u8],
    iv: &'a [u8],
    options: i64,
}

/// Sets up the context as PHP does; `None` after a warning or an error.
fn start(
    interp: &Interp,
    args: &Args,
    job: &Job,
    encrypting: bool,
    tag: Option<&[u8]>,
    tag_length: usize,
) -> Result<Option<CipherCtx>> {
    let Job { cipher, mode, password, iv, options } = job;
    let iv_length = cipher.iv_length();
    if encrypting && iv.is_empty() && iv_length > 0 && !mode.aead {
        warn(interp, args, "Using an empty Initialization Vector (iv) is potentially insecure and not recommended")?;
    }
    let Some(mut context) = noted(interp, CipherCtx::new()) else { return Ok(None) };
    let init = |context: &mut CipherCtx, key, vector| {
        if encrypting { context.encrypt_init(None, key, vector) } else { context.decrypt_init(None, key, vector) }
    };
    let chosen = if encrypting {
        context.encrypt_init(Some(cipher), None, None)
    } else {
        context.decrypt_init(Some(cipher), None, None)
    };
    if noted(interp, chosen).is_none() {
        return Ok(None);
    }
    if mode.number == WRAP {
        context.set_flags(blitz_openssl::openssl::cipher_ctx::CipherCtxFlags::FLAG_WRAP_ALLOW);
    }

    let mut vector = iv.to_vec();
    if mode.aead {
        if context.set_iv_length(iv.len()).is_err() {
            drop(ErrorStack::get());
            warn(interp, args, "Setting of IV length for AEAD mode failed")?;
            return Ok(None);
        }
    } else if iv.len() != iv_length {
        if !iv.is_empty() {
            let message = if iv.len() < iv_length {
                format!(
                    "IV passed is only {} bytes long, cipher expects an IV of precisely {iv_length} bytes, padding with \\0",
                    iv.len()
                )
            } else {
                format!(
                    "IV passed is {} bytes long which is longer than the {iv_length} expected by selected cipher, truncating",
                    iv.len()
                )
            };
            warn(interp, args, &message)?;
        }
        vector.resize(iv_length, 0);
    }

    // OCB always needs the length of the tag, CCM when encrypting.
    if (mode.number == OCB || (encrypting && mode.number == CCM)) && context.set_tag_length(tag_length).is_err() {
        drop(ErrorStack::get());
        warn(interp, args, "Setting tag length for AEAD cipher failed")?;
        return Ok(None);
    }
    if !encrypting && let Some(tag) = tag.filter(|tag| !tag.is_empty()) {
        if !mode.aead {
            warn(interp, args, "The tag cannot be used because the cipher algorithm does not support AEAD")?;
        } else if context.set_tag(tag).is_err() {
            drop(ErrorStack::get());
            warn(interp, args, "Setting tag for AEAD cipher decryption failed")?;
            return Ok(None);
        }
    }

    let key_length = cipher.key_length();
    let mut key = password.to_vec();
    if key_length > password.len() {
        if options & DONT_ZERO_PAD_KEY != 0
            && let Err(errors) = context.set_key_length(password.len())
        {
            store(interp, errors);
            warn(interp, args, "Key length cannot be set for the cipher algorithm")?;
            return Ok(None);
        }
        key.resize(context.key_length(), 0);
    } else if password.len() > key_length
        && let Err(errors) = context.set_key_length(password.len())
    {
        store(interp, errors);
        key.truncate(key_length);
    }
    let vector = (iv_length > 0 || mode.aead).then_some(vector.as_slice()).filter(|v| !v.is_empty());
    if noted(interp, init(&mut context, Some(key.as_slice()), vector)).is_none() {
        return Ok(None);
    }
    if options & ZERO_PADDING != 0 {
        context.set_padding(false);
    }
    Ok(Some(context))
}

/// Passes the data through the context; `None` if that fails.
fn run(
    interp: &Interp,
    args: &Args,
    mode: &Mode,
    context: &mut CipherCtx,
    data: &[u8],
    aad: Option<&[u8]>,
    encrypting: bool,
) -> Result<Option<Vec<u8>>> {
    // CCM is told the length of the data first.
    if mode.number == CCM {
        let told = context.set_data_len(data.len());
        if noted(interp, told).is_none() {
            warn(interp, args, "Setting of data length failed")?;
            return Ok(None);
        }
    }
    let aad = aad.or((mode.number != SIV).then_some(b"" as &[u8]));
    if mode.aead
        && let Some(aad) = aad
    {
        let added = context.cipher_update(aad, None);
        if noted(interp, added).is_none() {
            warn(interp, args, "Setting of additional application data failed")?;
            return Ok(None);
        }
    }
    // The crate's own sizing is too small for the key wrapping modes, which
    // add up to fifteen bytes.
    let mut out = vec![0; data.len() + 2 * context.block_size() + 16];
    let mut length = match context.cipher_update(data, Some(&mut out)) {
        Ok(length) => length,
        Err(errors) => {
            store(interp, errors);
            return Ok(None);
        }
    };
    // CCM has checked the tag by now; finishing is not for it.
    if !(mode.number == CCM && !encrypting) {
        match context.cipher_final(&mut out[length..]) {
            Ok(more) => length += more,
            Err(errors) => {
                store(interp, errors);
                return Ok(None);
            }
        }
    }
    out.truncate(length);
    Ok(Some(out))
}

fn encrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (data, method, password, iv) = (args.str(0), args.str(1), args.str(2), args.str(4));
    let options = args.int(3);
    let aad = args.non_null(6).map(|_| args.str(6));
    let tag_length = args.int_or(7, 16);
    let wants_tag = args.len() > 5;
    let Some(cipher) = cipher_by_name(&method) else {
        warn(interp, args, "Unknown cipher algorithm")?;
        return boolean(false);
    };
    let mode = mode_of(&cipher);
    let job = Job { cipher, mode, password: &password, iv: &iv, options };
    let tag_length = usize::try_from(tag_length).unwrap_or(usize::MAX).min(4096);
    let Some(mut context) = start(interp, args, &job, true, None, tag_length)? else { return boolean(false) };
    let aad = aad.as_ref().map(|a| a.as_slice());
    let Some(mut out) = run(interp, args, &job.mode, &mut context, &data, aad, true)? else { return boolean(false) };
    if options & RAW_DATA == 0 {
        out = blitz_openssl::openssl::base64::encode_block(&out).into_bytes();
    }
    if job.mode.aead && wants_tag {
        let mut tag = vec![0; tag_length];
        if context.tag(&mut tag).is_err() {
            drop(ErrorStack::get());
            warn(interp, args, "Retrieving verification tag failed")?;
            return boolean(false);
        }
        assign(args, 5, string(tag));
    } else if wants_tag {
        assign(args, 5, Value::Null);
    } else if job.mode.aead {
        warn(interp, args, "A tag should be provided when using AEAD mode")?;
        return boolean(false);
    }
    Ok(string(out))
}

fn decrypt(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (mut data, method, password, iv) = (args.str(0).to_vec(), args.str(1), args.str(2), args.str(4));
    let options = args.int(3);
    let tag = args.non_null(5).map(|_| args.str(5));
    let aad = args.non_null(6).map(|_| args.str(6));
    if method.is_empty() {
        return Err(value_error(interp, args, 2, "must not be empty"));
    }
    let Some(cipher) = cipher_by_name(&method) else {
        warn(interp, args, "Unknown cipher algorithm")?;
        return boolean(false);
    };
    let mode = mode_of(&cipher);
    if options & RAW_DATA == 0 {
        let decoded = crate::ext::standard::strings::encoding::decode_base64(&data, false);
        match decoded {
            Some(decoded) => data = decoded,
            None => {
                warn(interp, args, "Failed to base64 decode the input")?;
                return boolean(false);
            }
        }
    }
    let job = Job { cipher, mode, password: &password, iv: &iv, options };
    let tag = tag.as_ref().map(|t| t.as_slice());
    let tag_length = tag.map_or(0, <[u8]>::len);
    let Some(mut context) = start(interp, args, &job, false, tag, tag_length)? else { return boolean(false) };
    let aad = aad.as_ref().map(|a| a.as_slice());
    Ok(match run(interp, args, &job.mode, &mut context, &data, aad, false)? {
        Some(out) => string(out),
        None => Value::Bool(false),
    })
}

/// The cipher named by the only argument, for its sizes.
fn named(interp: &Interp, args: &Args) -> Result<Option<Cipher>> {
    let name = args.str(0);
    if name.is_empty() {
        return Err(value_error(interp, args, 1, "must not be empty"));
    }
    let found = cipher_by_name(&name);
    if found.is_none() {
        warn(interp, args, "Unknown cipher algorithm")?;
    }
    Ok(found)
}

fn cipher_iv_length(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(named(interp, args)?.map_or(Value::Bool(false), |c| Value::Int(c.iv_length() as i64)))
}

fn cipher_key_length(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(named(interp, args)?.map_or(Value::Bool(false), |c| Value::Int(c.key_length() as i64)))
}

fn get_cipher_methods(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(list(names::ciphers(args.bool(0)).into_iter().map(string)))
}

fn get_md_methods(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(list(names::digests(args.bool(0)).into_iter().map(string)))
}

fn get_curve_names(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(list(names::curves().into_iter().map(string)))
}

/// A length or count that the library takes as a C `int`.
fn small(interp: &Interp, args: &Args, index: usize) -> Result<Option<usize>> {
    match i32::try_from(args.int(index)) {
        Ok(value) => Ok(usize::try_from(value).ok()),
        Err(_) => {
            let name = args.function.params[index].name.clone();
            warn(interp, args, &format!("{name} is too long"))?;
            Ok(None)
        }
    }
}

fn pbkdf2(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (password, salt) = (args.str(0), args.str(1));
    if args.int(2) <= 0 {
        return Err(value_error(interp, args, 3, "must be greater than 0"));
    }
    let (Some(length), Some(rounds)) = (small(interp, args, 2)?, small(interp, args, 3)?) else {
        return boolean(false);
    };
    let method = args.str(4);
    let method: &[u8] = if method.is_empty() { b"sha1" } else { &method };
    let Some(kind) = digest_by_name(method) else {
        warn(interp, args, "Unknown digest algorithm")?;
        return boolean(false);
    };
    interp.check_allocation(length)?;
    let mut out = vec![0; length];
    let done = blitz_openssl::openssl::pkcs5::pbkdf2_hmac(&password, &salt, rounds, kind, &mut out);
    Ok(noted(interp, done).map_or(Value::Bool(false), |()| string(out)))
}

fn random_pseudo_bytes(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = args.int(0);
    if length <= 0 {
        return Err(value_error(interp, args, 1, "must be greater than 0"));
    }
    if length > i64::from(i32::MAX) {
        return Err(value_error(interp, args, 1, &format!("must be less than or equal to {}", i32::MAX)));
    }
    interp.check_allocation(length as usize)?;
    let mut out = vec![0; length as usize];
    if noted(interp, blitz_openssl::openssl::rand::rand_bytes(&mut out)).is_none() {
        if args.len() > 1 {
            assign(args, 1, Value::Bool(false));
        }
        return Err(interp.throw_new("Exception", "Error reading from source device"));
    }
    if args.len() > 1 {
        assign(args, 1, Value::Bool(true));
    }
    Ok(string(out))
}
