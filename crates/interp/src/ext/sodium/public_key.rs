//! Public keys: `box`, `sign`, `kx` and `scalarmult`. A key pair is one string,
//! the secret key followed by the public one.
//!
//! Behaviour and messages follow php-src ext/sodium (BSD-3-Clause, Frank
//! Denis; see THIRD_PARTY_NOTICES.md).

use super::{done, failed, fixed, invalid, string, string_or_false};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};
use blitz_sodium as sodium;

pub fn register(table: &mut Table) {
    table.add("sodium_crypto_box", crypto_box);
    table.add("sodium_crypto_box_keypair", box_keypair);
    table.add("sodium_crypto_box_keypair_from_secretkey_and_publickey", box_keypair_from_keys);
    table.add("sodium_crypto_box_open", box_open);
    table.add("sodium_crypto_box_publickey", box_publickey);
    table.add("sodium_crypto_box_publickey_from_secretkey", box_publickey_from_secretkey);
    table.add("sodium_crypto_box_seal", box_seal);
    table.add("sodium_crypto_box_seal_open", box_seal_open);
    table.add("sodium_crypto_box_secretkey", box_secretkey);
    table.add("sodium_crypto_box_seed_keypair", box_seed_keypair);
    table.add("sodium_crypto_kx_client_session_keys", client_session_keys);
    table.add("sodium_crypto_kx_keypair", kx_keypair);
    table.add("sodium_crypto_kx_publickey", kx_publickey);
    table.add("sodium_crypto_kx_secretkey", kx_secretkey);
    table.add("sodium_crypto_kx_seed_keypair", kx_seed_keypair);
    table.add("sodium_crypto_kx_server_session_keys", server_session_keys);
    table.add("sodium_crypto_scalarmult", scalarmult);
    table.add("sodium_crypto_scalarmult_base", scalarmult_base);
    table.add("sodium_crypto_sign", sign);
    table.add("sodium_crypto_sign_detached", sign_detached);
    table.add("sodium_crypto_sign_ed25519_pk_to_curve25519", public_to_curve25519);
    table.add("sodium_crypto_sign_ed25519_sk_to_curve25519", secret_to_curve25519);
    table.add("sodium_crypto_sign_keypair", sign_keypair);
    table.add("sodium_crypto_sign_keypair_from_secretkey_and_publickey", sign_keypair_from_keys);
    table.add("sodium_crypto_sign_open", sign_open);
    table.add("sodium_crypto_sign_publickey", sign_publickey);
    table.add("sodium_crypto_sign_publickey_from_secretkey", sign_publickey_from_secretkey);
    table.add("sodium_crypto_sign_secretkey", sign_secretkey);
    table.add("sodium_crypto_sign_seed_keypair", sign_seed_keypair);
    table.add("sodium_crypto_sign_verify_detached", sign_verify_detached);
}

fn pair(interp: &Interp, pair: Option<sodium::Pair<32>>) -> Result<Value> {
    let (secret, public) = done(interp, pair)?;
    Ok(string([secret, public].concat()))
}

fn box_keypair(interp: &Interp, _: &mut Args) -> Result<Value> {
    pair(interp, sodium::box_keypair(None))
}

fn box_seed_keypair(interp: &Interp, args: &mut Args) -> Result<Value> {
    let seed = fixed(interp, args, 0, "SODIUM_CRYPTO_BOX_SEEDBYTES")?;
    pair(interp, sodium::box_keypair(Some(&seed)))
}

/// Two strings of the sizes their constants name, put together.
fn joined<const S: usize>(interp: &Interp, args: &Args, secret: &str, public: &str) -> Result<Value> {
    let secret: [u8; S] = fixed(interp, args, 0, secret)?;
    let public: [u8; 32] = fixed(interp, args, 1, public)?;
    Ok(string([&secret[..], &public[..]].concat()))
}

fn box_keypair_from_keys(interp: &Interp, args: &mut Args) -> Result<Value> {
    joined::<32>(interp, args, "SODIUM_CRYPTO_BOX_SECRETKEYBYTES", "SODIUM_CRYPTO_BOX_PUBLICKEYBYTES")
}

/// The secret and public keys of the key pair at `index`, whose size is named
/// by `constant`.
fn keys<const S: usize>(interp: &Interp, args: &Args, index: usize, constant: &str) -> Result<([u8; S], [u8; 32])> {
    let text = args.str(index);
    let split = text.split_first_chunk::<S>().and_then(|(secret, public)| Some((*secret, public.try_into().ok()?)));
    split.ok_or_else(|| invalid(interp, args, index, &format!("must be {constant} bytes long")))
}

fn box_keys(interp: &Interp, args: &Args, index: usize) -> Result<([u8; 32], [u8; 32])> {
    keys(interp, args, index, "SODIUM_CRYPTO_BOX_KEYPAIRBYTES")
}

fn box_secretkey(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(string(box_keys(interp, args, 0)?.0))
}

fn box_publickey(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(string(box_keys(interp, args, 0)?.1))
}

fn box_publickey_from_secretkey(interp: &Interp, args: &mut Args) -> Result<Value> {
    let secret = fixed(interp, args, 0, "SODIUM_CRYPTO_BOX_SECRETKEYBYTES")?;
    Ok(string(done(interp, sodium::scalarmult_base(&secret))?))
}

fn crypto_box(interp: &Interp, args: &mut Args) -> Result<Value> {
    let nonce = fixed(interp, args, 1, "SODIUM_CRYPTO_BOX_NONCEBYTES")?;
    let (secret, public) = box_keys(interp, args, 2)?;
    Ok(string(done(interp, sodium::box_easy(&args.str(0), &nonce, &public, &secret))?))
}

fn box_open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let nonce = fixed(interp, args, 1, "SODIUM_CRYPTO_BOX_NONCEBYTES")?;
    let (secret, public) = box_keys(interp, args, 2)?;
    Ok(string_or_false(sodium::box_open(&args.str(0), &nonce, &public, &secret)))
}

fn box_seal(interp: &Interp, args: &mut Args) -> Result<Value> {
    let public = fixed(interp, args, 1, "SODIUM_CRYPTO_BOX_PUBLICKEYBYTES")?;
    Ok(string(done(interp, sodium::box_seal(&args.str(0), &public))?))
}

fn box_seal_open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (secret, public) = box_keys(interp, args, 1)?;
    Ok(string_or_false(sodium::box_seal_open(&args.str(0), &public, &secret)))
}

fn sign_pair(interp: &Interp, pair: Option<sodium::Pair<64>>) -> Result<Value> {
    let (secret, public) = done(interp, pair)?;
    Ok(string([&secret[..], &public[..]].concat()))
}

fn sign_keypair(interp: &Interp, _: &mut Args) -> Result<Value> {
    sign_pair(interp, sodium::sign_keypair(None))
}

fn sign_seed_keypair(interp: &Interp, args: &mut Args) -> Result<Value> {
    let seed = fixed(interp, args, 0, "SODIUM_CRYPTO_SIGN_SEEDBYTES")?;
    sign_pair(interp, sodium::sign_keypair(Some(&seed)))
}

fn sign_keypair_from_keys(interp: &Interp, args: &mut Args) -> Result<Value> {
    joined::<64>(interp, args, "SODIUM_CRYPTO_SIGN_SECRETKEYBYTES", "SODIUM_CRYPTO_SIGN_PUBLICKEYBYTES")
}

fn sign_keys(interp: &Interp, args: &Args) -> Result<([u8; 64], [u8; 32])> {
    keys(interp, args, 0, "SODIUM_CRYPTO_SIGN_KEYPAIRBYTES")
}

fn sign_secretkey(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(string(sign_keys(interp, args)?.0))
}

fn sign_publickey(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(string(sign_keys(interp, args)?.1))
}

fn sign_publickey_from_secretkey(interp: &Interp, args: &mut Args) -> Result<Value> {
    let secret = fixed(interp, args, 0, "SODIUM_CRYPTO_SIGN_SECRETKEYBYTES")?;
    Ok(string(done(interp, sodium::sign_public_key(&secret))?))
}

fn sign(interp: &Interp, args: &mut Args) -> Result<Value> {
    let secret = fixed(interp, args, 1, "SODIUM_CRYPTO_SIGN_SECRETKEYBYTES")?;
    Ok(string(done(interp, sodium::sign(&args.str(0), &secret))?))
}

fn sign_open(interp: &Interp, args: &mut Args) -> Result<Value> {
    let public = fixed(interp, args, 1, "SODIUM_CRYPTO_SIGN_PUBLICKEYBYTES")?;
    Ok(string_or_false(sodium::sign_open(&args.str(0), &public)))
}

fn sign_detached(interp: &Interp, args: &mut Args) -> Result<Value> {
    let secret = fixed(interp, args, 1, "SODIUM_CRYPTO_SIGN_SECRETKEYBYTES")?;
    let signature = sodium::sign_detached(&args.str(0), &secret);
    signature.map(string).ok_or_else(|| failed(interp, "signature creation failed"))
}

fn sign_verify_detached(interp: &Interp, args: &mut Args) -> Result<Value> {
    let signature = fixed(interp, args, 0, "SODIUM_CRYPTO_SIGN_BYTES")?;
    let public = fixed(interp, args, 2, "SODIUM_CRYPTO_SIGN_PUBLICKEYBYTES")?;
    Ok(Value::Bool(sodium::sign_verify_detached(&signature, &args.str(1), &public)))
}

fn secret_to_curve25519(interp: &Interp, args: &mut Args) -> Result<Value> {
    let key = fixed(interp, args, 0, "SODIUM_CRYPTO_SIGN_SECRETKEYBYTES")?;
    let made = sodium::ed25519_secret_to_curve25519(&key);
    made.map(string).ok_or_else(|| failed(interp, "conversion failed"))
}

fn public_to_curve25519(interp: &Interp, args: &mut Args) -> Result<Value> {
    let key = fixed(interp, args, 0, "SODIUM_CRYPTO_SIGN_PUBLICKEYBYTES")?;
    let made = sodium::ed25519_public_to_curve25519(&key);
    made.map(string).ok_or_else(|| failed(interp, "conversion failed"))
}

fn scalarmult(interp: &Interp, args: &mut Args) -> Result<Value> {
    let scalar = fixed(interp, args, 0, "SODIUM_CRYPTO_SCALARMULT_SCALARBYTES")?;
    let point = fixed(interp, args, 1, "SODIUM_CRYPTO_SCALARMULT_BYTES")?;
    Ok(string(done(interp, sodium::scalarmult(&scalar, &point))?))
}

fn scalarmult_base(interp: &Interp, args: &mut Args) -> Result<Value> {
    let scalar = fixed(interp, args, 0, "SODIUM_CRYPTO_BOX_SECRETKEYBYTES")?;
    Ok(string(done(interp, sodium::scalarmult_base(&scalar))?))
}

fn kx_pair(interp: &Interp, secret: [u8; 32]) -> Result<Value> {
    let public = done(interp, sodium::scalarmult_base(&secret))?;
    Ok(string([secret, public].concat()))
}

fn kx_seed_keypair(interp: &Interp, args: &mut Args) -> Result<Value> {
    let seed: [u8; 32] = fixed(interp, args, 0, "SODIUM_CRYPTO_KX_SEEDBYTES")?;
    let secret = done(interp, sodium::generichash(&seed, b"", 32).and_then(|hash| hash.try_into().ok()))?;
    kx_pair(interp, secret)
}

fn kx_keypair(interp: &Interp, _: &mut Args) -> Result<Value> {
    let secret = done(interp, sodium::random(32).try_into().ok())?;
    kx_pair(interp, secret)
}

fn kx_keys(interp: &Interp, args: &Args) -> Result<([u8; 32], [u8; 32])> {
    keys(interp, args, 0, "SODIUM_CRYPTO_KX_KEYPAIRBYTES")
}

fn kx_secretkey(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(string(kx_keys(interp, args)?.0))
}

fn kx_publickey(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(string(kx_keys(interp, args)?.1))
}

/// The two 32 byte keys of a session: a hash of the shared point and both
/// public keys, the client's first.
fn session_keys(interp: &Interp, secret: &[u8; 32], peer: &[u8; 32], client: &[u8; 32], server: &[u8; 32]) -> Result<[Value; 2]> {
    let shared = done(interp, sodium::scalarmult(secret, peer))?;
    let hash = done(interp, sodium::generichash(&[shared, *client, *server].concat(), b"", 64))?;
    Ok([string(&hash[..32]), string(&hash[32..])])
}

fn client_session_keys(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (secret, public) = kx_keys(interp, args)?;
    let server = fixed(interp, args, 1, "SODIUM_CRYPTO_KX_PUBLICKEYBYTES")?;
    let keys = session_keys(interp, &secret, &server, &public, &server)?;
    Ok(Value::array(Array::from_values(keys)))
}

fn server_session_keys(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (secret, public) = kx_keys(interp, args)?;
    let client = fixed(interp, args, 1, "SODIUM_CRYPTO_KX_PUBLICKEYBYTES")?;
    let [first, second] = session_keys(interp, &secret, &client, &client, &public)?;
    Ok(Value::array(Array::from_values([second, first])))
}
