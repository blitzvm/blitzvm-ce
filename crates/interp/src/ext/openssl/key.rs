//! Asymmetric keys: reading, making, writing out and describing them.
//!
//! Follows `ext/openssl/openssl.c`, `ext/openssl/openssl_backend_v3.c` and `ext/openssl/openssl_backend_common.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::config::{self, Request};
use super::{
    Key, assign, boolean, inside, key_object, noted, path, store, store_pending, string, text_or_file,
    value_error, warn, write_file,
};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_openssl::openssl::bn::{BigNum, BigNumContext, BigNumRef};
use blitz_openssl::openssl::derive::Deriver;
use blitz_openssl::openssl::dh::Dh;
use blitz_openssl::openssl::dsa::Dsa;
use blitz_openssl::openssl::ec::{Asn1Flag, EcGroup, EcKey, EcPoint};
use blitz_openssl::openssl::error::ErrorStack;
use blitz_openssl::openssl::pkey::{HasPublic, Id, PKey, PKeyRef, Private, Public};
use blitz_openssl::openssl::rsa::{Rsa, RsaPrivateKeyBuilder};
use blitz_openssl::openssl::symm;
use blitz_openssl::openssl::x509::X509;
use blitz_runtime::{Array, Value};

/// The shortest RSA, DSA and DH keys made.
const MIN_KEY_LENGTH: i64 = 384;

// The `OPENSSL_KEYTYPE_*` numbers.
const RSA: i64 = 0;
const DSA: i64 = 1;
const DH: i64 = 2;
const EC: i64 = 3;
const X25519: i64 = 4;
const ED25519: i64 = 5;
const X448: i64 = 6;
const ED448: i64 = 7;

pub fn register(table: &mut Table) {
    table.add("openssl_pkey_new", pkey_new);
    table.add("openssl_pkey_export", pkey_export);
    table.add("openssl_pkey_export_to_file", pkey_export_to_file);
    table.add("openssl_pkey_get_public", pkey_get_public);
    table.alias("openssl_get_publickey", "openssl_pkey_get_public");
    table.add("openssl_pkey_get_private", pkey_get_private);
    table.alias("openssl_get_privatekey", "openssl_pkey_get_private");
    table.add("openssl_pkey_free", pkey_free);
    table.add("openssl_free_key", pkey_free);
    table.add("openssl_pkey_get_details", pkey_get_details);
    table.add("openssl_dh_compute_key", dh_compute_key);
    table.add("openssl_pkey_derive", pkey_derive);
}

/// What a key parameter may be: a key object, a certificate object, PEM text,
/// a `file://` name, or any of these with a passphrase as `[key, phrase]`.
/// `public` says which half is wanted. `None` when there is no such key.
pub fn key_from(
    interp: &Interp,
    args: &Args,
    value: &Value,
    public: bool,
    passphrase: Option<&[u8]>,
    position: usize,
) -> Result<Option<Key>> {
    let mut value = value.clone();
    let mut passphrase = passphrase.map(<[u8]>::to_vec);
    if let Value::Array(pair) = &value {
        let element = |index| pair.get(&blitz_runtime::Key::Int(index));
        let wrong = || interp.value_error("Key array must be of the form array(0 => key, 1 => phrase)");
        let phrase = element(1).ok_or_else(wrong)?;
        passphrase = Some(interp.to_string(&phrase)?.to_vec());
        value = element(0).ok_or_else(wrong)?;
    }
    if let Some(key) = inside::<Key>(&value) {
        return Ok(match (&*key, public) {
            (Key::Public(_), false) => {
                warn(interp, args, "Supplied key param is a public key")?;
                None
            }
            (Key::Private(_), true) => {
                warn(interp, args, "Don't know how to get public key from this private key")?;
                None
            }
            (key, _) => Some(key.clone()),
        });
    }
    let found = if let Some(certificate) = inside::<X509>(&value) {
        public.then(|| noted(interp, certificate.public_key()).map(Key::Public)).flatten()
    } else {
        if !matches!(value, Value::String(_) | Value::Object(_)) {
            return Ok(None);
        }
        let text = interp.to_string(&value)?;
        let Some(pem) = text_or_file(interp, args, position, &text)? else { return Ok(None) };
        if public {
            // A certificate is asked first; that it is none is no error.
            match X509::from_pem(&pem) {
                Ok(certificate) => noted(interp, certificate.public_key()).map(Key::Public),
                Err(_) => noted(interp, PKey::public_key_from_pem(&pem)).map(Key::Public),
            }
        } else {
            // A NUL-free prompt is never asked for: no phrase is the empty one.
            let phrase = passphrase.unwrap_or_default();
            let read = PKey::private_key_from_pem_callback(&pem, |buffer| {
                let length = phrase.len().min(buffer.len());
                buffer[..length].copy_from_slice(&phrase[..length]);
                Ok(length)
            });
            noted(interp, read).map(Key::Private)
        }
    };
    if found.is_none() {
        store_pending(interp);
    }
    Ok(found)
}

/// The private key of a parameter, with the warning when there is none.
pub fn private_key(
    interp: &Interp,
    args: &Args,
    value: &Value,
    passphrase: Option<&[u8]>,
    position: usize,
    complaint: &str,
) -> Result<Option<PKey<Private>>> {
    match key_from(interp, args, value, false, passphrase, position)? {
        Some(Key::Private(key)) => Ok(Some(key)),
        _ => {
            warn(interp, args, complaint)?;
            Ok(None)
        }
    }
}

/// The public key of a parameter, with the warning when there is none.
pub fn public_key(
    interp: &Interp,
    args: &Args,
    value: &Value,
    position: usize,
    complaint: &str,
) -> Result<Option<PKey<Public>>> {
    match key_from(interp, args, value, true, None, position)? {
        Some(Key::Public(key)) => Ok(Some(key)),
        _ => {
            warn(interp, args, complaint)?;
            Ok(None)
        }
    }
}

fn number(bytes: &[u8]) -> std::result::Result<BigNum, ErrorStack> {
    BigNum::from_slice(bytes)
}

/// A number given as its big-endian bytes under `name`.
fn part(data: &Array, name: &str) -> Option<BigNum> {
    match data.get_str(name) {
        Some(Value::String(bytes)) => number(&bytes).ok(),
        _ => None,
    }
}

fn private<T>(result: std::result::Result<PKey<T>, ErrorStack>, wrap: fn(PKey<T>) -> Key) -> std::result::Result<Key, ErrorStack> {
    result.map(wrap)
}

/// An RSA key of its parts; the modulus and private exponent are needed.
fn rsa_of(data: &Array) -> Option<std::result::Result<Key, ErrorStack>> {
    let (n, d) = (part(data, "n")?, part(data, "d")?);
    let e = part(data, "e").map_or_else(|| BigNum::from_u32(65537), Ok);
    Some((|| {
        let mut builder = RsaPrivateKeyBuilder::new(n, e?, d)?;
        if let (Some(p), Some(q)) = (part(data, "p"), part(data, "q")) {
            builder = builder.set_factors(p, q)?;
        }
        if let (Some(a), Some(b), Some(c)) = (part(data, "dmp1"), part(data, "dmq1"), part(data, "iqmp")) {
            builder = builder.set_crt_params(a, b, c)?;
        }
        private(PKey::from_rsa(builder.build()), Key::Private)
    })())
}

fn copy(value: &BigNumRef) -> std::result::Result<BigNum, ErrorStack> {
    value.to_owned()
}

/// A DSA key: of its public key if given, else a new one for the parameters.
fn dsa_of(data: &Array) -> Option<std::result::Result<Key, ErrorStack>> {
    let (p, q, g) = (part(data, "p")?, part(data, "q")?, part(data, "g")?);
    let (public, secret) = (part(data, "pub_key"), part(data, "priv_key"));
    Some((|| match (public, secret) {
        (Some(public), Some(secret)) => {
            private(PKey::from_dsa(Dsa::from_private_components(p, q, g, secret, public)?), Key::Private)
        }
        (Some(public), None) => {
            private(PKey::from_dsa(Dsa::from_public_components(p, q, g, public)?), Key::Public)
        }
        (None, _) => private(PKey::from_dsa(Dsa::from_pqg(p, q, g)?.generate_key()?), Key::Private),
    })())
}

fn dh_of(data: &Array) -> Option<std::result::Result<Key, ErrorStack>> {
    let (p, g) = (part(data, "p")?, part(data, "g")?);
    let q = part(data, "q");
    let (public, secret) = (part(data, "pub_key"), part(data, "priv_key"));
    Some((|| match (public, secret) {
        (public, Some(secret)) => {
            let public = match public {
                Some(public) => public,
                None => {
                    let mut public = BigNum::new()?;
                    let mut context = BigNumContext::new()?;
                    public.mod_exp(&g, &secret, &p, &mut context)?;
                    public
                }
            };
            private(PKey::from_dh(Dh::from_pqg(p, q, g)?.set_key(public, secret)?), Key::Private)
        }
        (Some(public), None) => private(PKey::from_dh(Dh::from_pqg(p, q, g)?.set_public_key(public)?), Key::Public),
        (None, None) => private(PKey::from_dh(Dh::from_pqg(p, q, g)?.generate_key()?), Key::Private),
    })())
}

/// An elliptic curve key: a named curve or its equation, with the key if given.
fn ec_of(interp: &Interp, args: &Args, data: &Array) -> Result<Option<Key>> {
    let group = match data.get_str("curve_name") {
        Some(Value::String(name)) if !name.is_empty() => {
            let Some(nid) = blitz_openssl::names::nid_of(&name) else {
                warn(interp, args, &format!("Unknown elliptic curve (short) name {}", String::from_utf8_lossy(&name)))?;
                return Ok(None);
            };
            noted(interp, EcGroup::from_curve_name(nid))
        }
        _ => {
            let (p, a, b, order) = (part(data, "p"), part(data, "a"), part(data, "b"), part(data, "order"));
            let (Some(p), Some(a), Some(b), Some(order)) = (&p, &a, &b, &order) else {
                let none = p.is_none() && a.is_none() && b.is_none() && order.is_none();
                let missing = if none { "curve_name" } else { "curve_name or p, a, b, order" };
                warn(interp, args, &format!("Missing params: {missing}"))?;
                return Ok(None);
            };
            explicit_group(interp, args, data, [p, a, b, order])?
        }
    };
    let Some(mut group) = group else { return Ok(None) };
    let named = group.curve_name().is_some();
    group.set_asn1_flag(if named { Asn1Flag::NAMED_CURVE } else { Asn1Flag::EXPLICIT_CURVE });
    let (secret, x, y) = (part(data, "d"), part(data, "x"), part(data, "y"));
    let built = (|| -> std::result::Result<Key, ErrorStack> {
        let context = BigNumContext::new()?;
        Ok(match (secret, x, y) {
            (Some(secret), ..) => {
                let mut point = EcPoint::new(&group)?;
                point.mul_generator(&group, &secret, &context)?;
                Key::Private(PKey::from_ec_key(EcKey::from_private_components(&group, &secret, &point)?)?)
            }
            (None, Some(x), Some(y)) => {
                Key::Public(PKey::from_ec_key(EcKey::from_public_key_affine_coordinates(&group, &x, &y)?)?)
            }
            _ => Key::Private(PKey::from_ec_key(EcKey::generate(&group)?)?),
        })
    })();
    Ok(noted(interp, built))
}

fn explicit_group(
    interp: &Interp,
    args: &Args,
    data: &Array,
    [p, a, b, order]: [&BigNum; 4],
) -> Result<Option<EcGroup>> {
    let start = (|| -> std::result::Result<_, ErrorStack> {
        let mut context = BigNumContext::new()?;
        let group = EcGroup::from_components(copy(p)?, copy(a)?, copy(b)?, &mut context)?;
        Ok((context, group))
    })();
    let Some((mut context, mut group)) = noted(interp, start) else { return Ok(None) };
    let point = match data.get_str("generator") {
        Some(Value::String(bytes)) if !bytes.is_empty() => {
            noted(interp, EcPoint::from_bytes(&group, &bytes, &mut context))
        }
        _ => {
            let (Some(x), Some(y)) = (part(data, "g_x"), part(data, "g_y")) else {
                warn(interp, args, "Missing params: generator or g_x and g_y")?;
                return Ok(None);
            };
            let made = EcPoint::new(&group).and_then(|mut point| {
                point.set_affine_coordinates_gfp(&group, &x, &y, &mut context)?;
                Ok(point)
            });
            noted(interp, made)
        }
    };
    let Some(point) = point else { return Ok(None) };
    let cofactor = part(data, "cofactor").map_or_else(|| BigNum::from_u32(1), Ok);
    let set = cofactor.and_then(|cofactor| group.set_generator(point, copy(order)?, cofactor));
    Ok(noted(interp, set).map(|()| group))
}

/// An X25519, Ed25519, X448 or Ed448 key of its raw bytes, or a new one.
fn curve_of(data: &Array, id: Id) -> std::result::Result<Key, ErrorStack> {
    let bytes = |name: &str| match data.get_str(name) {
        Some(Value::String(bytes)) if !bytes.is_empty() => Some(bytes),
        _ => None,
    };
    match (bytes("priv_key"), bytes("pub_key")) {
        (Some(secret), _) => PKey::private_key_from_raw_bytes(&secret, id).map(Key::Private),
        (None, Some(public)) => PKey::public_key_from_raw_bytes(&public, id).map(Key::Public),
        (None, None) => generate_curve(id).map(Key::Private),
    }
}

fn generate_curve(id: Id) -> std::result::Result<PKey<Private>, ErrorStack> {
    match id {
        Id::X25519 => PKey::generate_x25519(),
        Id::ED25519 => PKey::generate_ed25519(),
        Id::X448 => PKey::generate_x448(),
        _ => PKey::generate_ed448(),
    }
}

/// A new key as a request's settings describe it.
pub fn generate(interp: &Interp, args: &Args, request: &Request) -> Result<Option<PKey<Private>>> {
    let bits = request.bits;
    if matches!(request.key_type, RSA | DH | DSA) && bits < MIN_KEY_LENGTH {
        let message = format!("Private key length must be at least {MIN_KEY_LENGTH} bits, configured to {bits}");
        warn(interp, args, &message)?;
        return Ok(None);
    }
    let bits = u32::try_from(bits.min(65536)).unwrap_or(0);
    let made = match request.key_type {
        RSA => Rsa::generate(bits).and_then(PKey::from_rsa),
        DSA => Dsa::generate(bits).and_then(PKey::from_dsa),
        DH => Dh::generate_params(bits, 2).and_then(|p| p.generate_key()).and_then(PKey::from_dh),
        EC => {
            let Some(curve) = request.curve else {
                warn(interp, args, "Missing configuration value: \"curve_name\" not set")?;
                return Ok(None);
            };
            EcGroup::from_curve_name(curve).and_then(|mut group| {
                group.set_asn1_flag(Asn1Flag::NAMED_CURVE);
                PKey::from_ec_key(EcKey::generate(&group)?)
            })
        }
        X25519 => generate_curve(Id::X25519),
        ED25519 => generate_curve(Id::ED25519),
        X448 => generate_curve(Id::X448),
        ED448 => generate_curve(Id::ED448),
        _ => {
            warn(interp, args, "Unsupported private key type")?;
            return Ok(None);
        }
    };
    Ok(noted(interp, made))
}

fn optional_array(args: &Args, index: usize) -> Option<std::rc::Rc<Array>> {
    args.non_null(index).map(|_| args.array(index))
}

fn pkey_new(interp: &Interp, args: &mut Args) -> Result<Value> {
    let options = optional_array(args, 0);
    if let Some(options) = &options {
        let part = |name: &str| match options.get_str(name) {
            Some(Value::Array(data)) => Some(data),
            _ => None,
        };
        let made = if let Some(data) = part("rsa") {
            Some(rsa_of(&data))
        } else if let Some(data) = part("dsa") {
            Some(dsa_of(&data))
        } else if let Some(data) = part("dh") {
            Some(dh_of(&data))
        } else if let Some(data) = part("ec") {
            return Ok(match ec_of(interp, args, &data)? {
                Some(key) => key_object(interp, key)?,
                None => Value::Bool(false),
            });
        } else {
            [("x25519", Id::X25519), ("ed25519", Id::ED25519), ("x448", Id::X448), ("ed448", Id::ED448)]
                .into_iter()
                .find_map(|(name, id)| part(name).map(|data| Some(curve_of(&data, id))))
        };
        if let Some(made) = made {
            return Ok(match made.and_then(|key| noted(interp, key)) {
                Some(key) => key_object(interp, key)?,
                None => Value::Bool(false),
            });
        }
    }
    let Some(request) = config::parse(interp, args, options.as_deref())? else { return boolean(false) };
    match generate(interp, args, &request)? {
        Some(key) => key_object(interp, Key::Private(key)),
        None => boolean(false),
    }
}

/// A private key as PEM, encrypted if there is a passphrase and the settings
/// ask for that.
fn private_pem(
    interp: &Interp,
    args: &Args,
    key: &PKeyRef<Private>,
    passphrase: Option<&[u8]>,
    options: Option<&Array>,
) -> Result<Option<Vec<u8>>> {
    let Some(request) = config::parse(interp, args, options)? else { return Ok(None) };
    let pem = match passphrase.filter(|_| request.encrypt) {
        Some(passphrase) => {
            let cipher = request
                .cipher
                .as_ref()
                .and_then(|c| symm::Cipher::from_nid(blitz_openssl::names::cipher_nid(c)))
                .unwrap_or_else(symm::Cipher::des_ede3_cbc);
            key.private_key_to_pem_pkcs8_passphrase(cipher, passphrase)
        }
        None => key.private_key_to_pem_pkcs8(),
    };
    Ok(noted(interp, pem))
}

fn pkey_export(interp: &Interp, args: &mut Args) -> Result<Value> {
    let passphrase = args.non_null(2).map(|_| args.str(2));
    let passphrase = passphrase.as_ref().map(|p| p.as_slice());
    let options = optional_array(args, 3);
    let value = args.get(0);
    let Some(key) = private_key(interp, args, &value, passphrase, 1, "Cannot get key from parameter 1")? else {
        return boolean(false);
    };
    let Some(pem) = private_pem(interp, args, &key, passphrase, options.as_deref())? else { return boolean(false) };
    assign(args, 1, string(pem));
    boolean(true)
}

fn pkey_export_to_file(interp: &Interp, args: &mut Args) -> Result<Value> {
    let passphrase = args.non_null(2).map(|_| args.str(2));
    let passphrase = passphrase.as_ref().map(|p| p.as_slice());
    let options = optional_array(args, 3);
    let value = args.get(0);
    let Some(key) = private_key(interp, args, &value, passphrase, 1, "Cannot get key from parameter 1")? else {
        return boolean(false);
    };
    let file = args.str(1);
    if path(interp, args, 2, &file)?.is_none() {
        return boolean(false);
    }
    let Some(pem) = private_pem(interp, args, &key, passphrase, options.as_deref())? else { return boolean(false) };
    Ok(Value::Bool(write_file(interp, args, 2, &file, &pem)?))
}

fn pkey_get_public(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(0);
    match key_from(interp, args, &value, true, None, 1)? {
        Some(key) => key_object(interp, key),
        None => boolean(false),
    }
}

fn pkey_get_private(interp: &Interp, args: &mut Args) -> Result<Value> {
    let value = args.get(0);
    let passphrase = args.non_null(1).map(|_| args.str(1));
    let passphrase = passphrase.as_ref().map(|p| p.as_slice());
    match key_from(interp, args, &value, false, passphrase, 1)? {
        Some(key) => key_object(interp, key),
        None => boolean(false),
    }
}

fn pkey_free(_: &Interp, _: &mut Args) -> Result<Value> {
    Ok(Value::Null)
}

/// Numbers under their names, as big-endian bytes.
fn numbers(parts: &[(&str, Option<&BigNumRef>)]) -> Array {
    let mut out = Array::new();
    for (name, value) in parts {
        if let Some(value) = value {
            out.set_str(name, string(value.to_vec()));
        }
    }
    out
}

/// The secret numbers, of a private key only.
#[derive(Default)]
struct Secrets(Array);

/// The type of a key. A key on an elliptic curve, SM2 among them, is told by
/// having one: the number the library gives differs with how it was made.
fn kind_of<T: HasPublic>(key: &PKeyRef<T>) -> Id {
    if curve_point(key).is_some() {
        return Id::EC;
    }
    key.id()
}

/// The point of a key on a curve. An SM2 key read from text is given by the
/// library only through its encoding.
fn curve_point<T: HasPublic>(key: &PKeyRef<T>) -> Option<EcKey<Public>> {
    let found = key.public_key_to_der().and_then(|der| EcKey::public_key_from_der(&der));
    // Asking another kind of key is no error of the caller's.
    found.map_err(|_| drop(ErrorStack::get())).ok()
}

fn describe<T: HasPublic>(
    key: &PKeyRef<T>,
    secrets: &Secrets,
) -> std::result::Result<(i64, Option<(&'static str, Array)>), ErrorStack> {
    let with = |mut out: Array, names: &[&str]| {
        for name in names {
            if let Some(value) = secrets.0.get_str(name) {
                out.set_str(name, value);
            }
        }
        out
    };
    Ok(match kind_of(key) {
        Id::RSA => {
            let rsa = key.rsa()?;
            let public = numbers(&[("n", Some(rsa.n())), ("e", Some(rsa.e()))]);
            (RSA, Some(("rsa", with(public, &["d", "p", "q", "dmp1", "dmq1", "iqmp"]))))
        }
        Id::DSA => {
            let dsa = key.dsa()?;
            let mut out = with(numbers(&[("p", Some(dsa.p())), ("q", Some(dsa.q())), ("g", Some(dsa.g()))]), &["priv_key"]);
            out.set_str("pub_key", string(dsa.pub_key().to_vec()));
            (DSA, Some(("dsa", out)))
        }
        Id::DH => {
            let dh = key.dh()?;
            let mut out = with(numbers(&[("p", Some(dh.prime_p())), ("g", Some(dh.generator()))]), &["priv_key"]);
            out.set_str("pub_key", string(dh.public_key().to_vec()));
            (DH, Some(("dh", out)))
        }
        Id::EC => {
            let ec = curve_point(key).ok_or_else(ErrorStack::get)?;
            let mut out = Array::new();
            let group = ec.group();
            if let Some(nid) = group.curve_name() {
                out.set_str("curve_name", string(nid.short_name()?));
                out.set_str("curve_oid", string(blitz_openssl::names::oid_text(nid)));
            }
            let mut context = BigNumContext::new()?;
            let (mut x, mut y) = (BigNum::new()?, BigNum::new()?);
            ec.public_key().affine_coordinates(group, &mut x, &mut y, &mut context)?;
            out.set_str("x", string(x.to_vec()));
            out.set_str("y", string(y.to_vec()));
            (EC, Some(("ec", with(out, &["d"]))))
        }
        id => {
            let found = [(Id::X25519, X25519, "x25519"), (Id::ED25519, ED25519, "ed25519")]
                .into_iter()
                .chain([(Id::X448, X448, "x448"), (Id::ED448, ED448, "ed448")])
                .find(|(known, ..)| *known == id);
            match found {
                Some((_, kind, name)) => {
                    let mut out = with(Array::new(), &["priv_key"]);
                    out.set_str("pub_key", string(key.raw_public_key()?));
                    (kind, Some((name, out)))
                }
                None => (-1, None),
            }
        }
    })
}

fn secrets(key: &PKeyRef<Private>) -> std::result::Result<Secrets, ErrorStack> {
    Ok(Secrets(match kind_of(key) {
        Id::RSA => {
            let rsa = key.rsa()?;
            numbers(&[
                ("d", Some(rsa.d())),
                ("p", rsa.p()),
                ("q", rsa.q()),
                ("dmp1", rsa.dmp1()),
                ("dmq1", rsa.dmq1()),
                ("iqmp", rsa.iqmp()),
            ])
        }
        Id::DSA => numbers(&[("priv_key", Some(key.dsa()?.priv_key()))]),
        Id::DH => numbers(&[("priv_key", Some(key.dh()?.private_key()))]),
        Id::EC => {
            let ec = key.ec_key().or_else(|_| {
                drop(ErrorStack::get());
                EcKey::private_key_from_der(&key.private_key_to_der()?)
            })?;
            numbers(&[("d", Some(ec.private_key()))])
        }
        Id::X25519 | Id::ED25519 | Id::X448 | Id::ED448 => {
            let mut out = Array::new();
            out.set_str("priv_key", string(key.raw_private_key()?));
            out
        }
        _ => Array::new(),
    }))
}

fn details<T: HasPublic>(
    key: &PKeyRef<T>,
    secrets: &Secrets,
) -> std::result::Result<Array, ErrorStack> {
    let mut out = Array::new();
    out.set_str("bits", Value::Int(i64::from(key.bits())));
    out.set_str("key", string(key.public_key_to_pem()?));
    let (kind, parts) = describe(key, secrets)?;
    if let Some((name, parts)) = parts {
        out.set_str(name, Value::array(parts));
    }
    out.set_str("type", Value::Int(kind));
    Ok(out)
}

fn pkey_get_details(interp: &Interp, args: &mut Args) -> Result<Value> {
    let Some(key) = inside::<Key>(&args.get(0)) else { return boolean(false) };
    let found = match &*key {
        Key::Private(key) => secrets(key).and_then(|secrets| details(key, &secrets)),
        Key::Public(key) => details(key, &Secrets::default()),
    };
    Ok(noted(interp, found).map_or(Value::Bool(false), Value::array))
}

/// The secret the two keys share; `length` 0 is all of it.
fn derive<T: HasPublic>(
    key: &PKeyRef<Private>,
    peer: &PKeyRef<T>,
    length: usize,
) -> std::result::Result<Vec<u8>, ErrorStack> {
    let mut deriver = Deriver::new(key)?;
    deriver.set_peer(peer)?;
    let length = if length == 0 { deriver.len()? } else { length };
    let mut out = vec![0; length];
    let written = deriver.derive(&mut out)?;
    out.truncate(written);
    Ok(out)
}

fn dh_compute_key(interp: &Interp, args: &mut Args) -> Result<Value> {
    let public = args.str(0);
    let Some(key) = inside::<Key>(&args.get(1)) else { return boolean(false) };
    let Key::Private(key) = &*key else { return boolean(false) };
    if key.id() != Id::DH {
        return boolean(false);
    }
    let Some(dh) = noted(interp, key.dh()) else { return boolean(false) };
    let Some(public) = noted(interp, number(&public)) else { return boolean(false) };
    // A public value is below the prime; the library's older call does not ask.
    if public.ucmp(dh.prime_p()).is_ge() {
        return boolean(false);
    }
    Ok(noted(interp, dh.compute_key(&public)).map_or(Value::Bool(false), string))
}

fn pkey_derive(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = args.int(2);
    if args.len() == 3 {
        interp.deprecated(
            "openssl_pkey_derive(): the $key_length parameter is deprecated as it is either ignored or truncates the key",
        )?;
    }
    if length < 0 {
        return Err(value_error(interp, args, 3, "must be greater than or equal to 0"));
    }
    let (peer, own) = (args.get(0), args.get(1));
    let Some(Key::Private(key)) = key_from(interp, args, &own, false, None, 2)? else { return boolean(false) };
    let Some(Key::Public(peer)) = key_from(interp, args, &peer, true, None, 1)? else { return boolean(false) };
    let length = usize::try_from(length).unwrap_or(0).min(1 << 20);
    match derive(&key, &peer, length) {
        Ok(secret) => Ok(string(secret)),
        Err(errors) => {
            store(interp, errors);
            boolean(false)
        }
    }
}
