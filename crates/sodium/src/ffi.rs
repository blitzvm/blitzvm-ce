//! The declarations of sodium.h that are used.

use std::ffi::{c_char, c_int};

type U64 = std::ffi::c_ulonglong;

#[link(name = "sodium")]
unsafe extern "C" {
    pub fn sodium_init() -> c_int;
    pub fn sodium_version_string() -> *const c_char;
    pub fn randombytes_buf(buf: *mut u8, size: usize);

    pub fn sodium_memcmp(a: *const u8, b: *const u8, len: usize) -> c_int;
    pub fn sodium_compare(a: *const u8, b: *const u8, len: usize) -> c_int;
    pub fn sodium_increment(n: *mut u8, len: usize);
    pub fn sodium_add(a: *mut u8, b: *const u8, len: usize);
    pub fn sodium_bin2hex(hex: *mut u8, hex_len: usize, bin: *const u8, bin_len: usize) -> *mut c_char;
    pub fn sodium_hex2bin(bin: *mut u8, max: usize, hex: *const u8, hex_len: usize, ignore: *const c_char, len: *mut usize, end: *mut *const u8) -> c_int;
    pub fn sodium_bin2base64(b64: *mut u8, max: usize, bin: *const u8, bin_len: usize, variant: c_int) -> *mut c_char;
    pub fn sodium_base642bin(bin: *mut u8, max: usize, b64: *const u8, b64_len: usize, ignore: *const c_char, len: *mut usize, end: *mut *const u8, variant: c_int) -> c_int;
    pub fn sodium_base64_encoded_len(len: usize, variant: c_int) -> usize;
    pub fn sodium_pad(padded_len: *mut usize, buf: *mut u8, unpadded_len: usize, block: usize, max: usize) -> c_int;
    pub fn sodium_unpad(unpadded_len: *mut usize, buf: *const u8, padded_len: usize, block: usize) -> c_int;

    pub fn crypto_shorthash(out: *mut u8, m: *const u8, mlen: U64, k: *const u8) -> c_int;
    pub fn crypto_generichash(out: *mut u8, outlen: usize, m: *const u8, mlen: U64, k: *const u8, klen: usize) -> c_int;
    pub fn crypto_generichash_init(state: *mut u8, k: *const u8, klen: usize, outlen: usize) -> c_int;
    pub fn crypto_generichash_update(state: *mut u8, m: *const u8, mlen: U64) -> c_int;
    pub fn crypto_generichash_final(state: *mut u8, out: *mut u8, outlen: usize) -> c_int;
    pub fn crypto_generichash_statebytes() -> usize;
    pub fn crypto_generichash_blake2b_salt_personal(out: *mut u8, outlen: usize, m: *const u8, mlen: U64, k: *const u8, klen: usize, salt: *const u8, personal: *const u8) -> c_int;

    pub fn crypto_secretbox_easy(c: *mut u8, m: *const u8, mlen: U64, n: *const u8, k: *const u8) -> c_int;
    pub fn crypto_secretbox_open_easy(m: *mut u8, c: *const u8, clen: U64, n: *const u8, k: *const u8) -> c_int;
    pub fn crypto_auth(out: *mut u8, m: *const u8, mlen: U64, k: *const u8) -> c_int;
    pub fn crypto_auth_verify(h: *const u8, m: *const u8, mlen: U64, k: *const u8) -> c_int;
    pub fn crypto_stream(c: *mut u8, clen: U64, n: *const u8, k: *const u8) -> c_int;
    pub fn crypto_stream_xor(c: *mut u8, m: *const u8, mlen: U64, n: *const u8, k: *const u8) -> c_int;
    pub fn crypto_stream_xchacha20(c: *mut u8, clen: U64, n: *const u8, k: *const u8) -> c_int;
    pub fn crypto_stream_xchacha20_xor_ic(c: *mut u8, m: *const u8, mlen: U64, n: *const u8, ic: u64, k: *const u8) -> c_int;

    pub fn crypto_aead_aes256gcm_is_available() -> c_int;
    pub fn crypto_aead_aes256gcm_encrypt(c: *mut u8, clen: *mut U64, m: *const u8, mlen: U64, ad: *const u8, adlen: U64, nsec: *const u8, npub: *const u8, k: *const u8) -> c_int;
    pub fn crypto_aead_aes256gcm_decrypt(m: *mut u8, mlen: *mut U64, nsec: *mut u8, c: *const u8, clen: U64, ad: *const u8, adlen: U64, npub: *const u8, k: *const u8) -> c_int;
    pub fn crypto_aead_chacha20poly1305_encrypt(c: *mut u8, clen: *mut U64, m: *const u8, mlen: U64, ad: *const u8, adlen: U64, nsec: *const u8, npub: *const u8, k: *const u8) -> c_int;
    pub fn crypto_aead_chacha20poly1305_decrypt(m: *mut u8, mlen: *mut U64, nsec: *mut u8, c: *const u8, clen: U64, ad: *const u8, adlen: U64, npub: *const u8, k: *const u8) -> c_int;
    pub fn crypto_aead_chacha20poly1305_ietf_encrypt(c: *mut u8, clen: *mut U64, m: *const u8, mlen: U64, ad: *const u8, adlen: U64, nsec: *const u8, npub: *const u8, k: *const u8) -> c_int;
    pub fn crypto_aead_chacha20poly1305_ietf_decrypt(m: *mut u8, mlen: *mut U64, nsec: *mut u8, c: *const u8, clen: U64, ad: *const u8, adlen: U64, npub: *const u8, k: *const u8) -> c_int;
    pub fn crypto_aead_xchacha20poly1305_ietf_encrypt(c: *mut u8, clen: *mut U64, m: *const u8, mlen: U64, ad: *const u8, adlen: U64, nsec: *const u8, npub: *const u8, k: *const u8) -> c_int;
    pub fn crypto_aead_xchacha20poly1305_ietf_decrypt(m: *mut u8, mlen: *mut U64, nsec: *mut u8, c: *const u8, clen: U64, ad: *const u8, adlen: U64, npub: *const u8, k: *const u8) -> c_int;

    pub fn crypto_secretstream_xchacha20poly1305_init_push(state: *mut u8, header: *mut u8, k: *const u8) -> c_int;
    pub fn crypto_secretstream_xchacha20poly1305_push(state: *mut u8, c: *mut u8, clen: *mut U64, m: *const u8, mlen: U64, ad: *const u8, adlen: U64, tag: u8) -> c_int;
    pub fn crypto_secretstream_xchacha20poly1305_init_pull(state: *mut u8, header: *const u8, k: *const u8) -> c_int;
    pub fn crypto_secretstream_xchacha20poly1305_pull(state: *mut u8, m: *mut u8, mlen: *mut U64, tag: *mut u8, c: *const u8, clen: U64, ad: *const u8, adlen: U64) -> c_int;
    pub fn crypto_secretstream_xchacha20poly1305_rekey(state: *mut u8);
    pub fn crypto_secretstream_xchacha20poly1305_statebytes() -> usize;

    pub fn crypto_box_keypair(pk: *mut u8, sk: *mut u8) -> c_int;
    pub fn crypto_box_seed_keypair(pk: *mut u8, sk: *mut u8, seed: *const u8) -> c_int;
    pub fn crypto_box_easy(c: *mut u8, m: *const u8, mlen: U64, n: *const u8, pk: *const u8, sk: *const u8) -> c_int;
    pub fn crypto_box_open_easy(m: *mut u8, c: *const u8, clen: U64, n: *const u8, pk: *const u8, sk: *const u8) -> c_int;
    pub fn crypto_box_seal(c: *mut u8, m: *const u8, mlen: U64, pk: *const u8) -> c_int;
    pub fn crypto_box_seal_open(m: *mut u8, c: *const u8, clen: U64, pk: *const u8, sk: *const u8) -> c_int;

    pub fn crypto_sign_keypair(pk: *mut u8, sk: *mut u8) -> c_int;
    pub fn crypto_sign_seed_keypair(pk: *mut u8, sk: *mut u8, seed: *const u8) -> c_int;
    pub fn crypto_sign_ed25519_sk_to_pk(pk: *mut u8, sk: *const u8) -> c_int;
    pub fn crypto_sign(sm: *mut u8, smlen: *mut U64, m: *const u8, mlen: U64, sk: *const u8) -> c_int;
    pub fn crypto_sign_open(m: *mut u8, mlen: *mut U64, sm: *const u8, smlen: U64, pk: *const u8) -> c_int;
    pub fn crypto_sign_detached(sig: *mut u8, siglen: *mut U64, m: *const u8, mlen: U64, sk: *const u8) -> c_int;
    pub fn crypto_sign_verify_detached(sig: *const u8, m: *const u8, mlen: U64, pk: *const u8) -> c_int;
    pub fn crypto_sign_ed25519_sk_to_curve25519(out: *mut u8, sk: *const u8) -> c_int;
    pub fn crypto_sign_ed25519_pk_to_curve25519(out: *mut u8, pk: *const u8) -> c_int;

    pub fn crypto_scalarmult(q: *mut u8, n: *const u8, p: *const u8) -> c_int;
    pub fn crypto_scalarmult_base(q: *mut u8, n: *const u8) -> c_int;
    pub fn crypto_scalarmult_ristretto255(q: *mut u8, n: *const u8, p: *const u8) -> c_int;
    pub fn crypto_scalarmult_ristretto255_base(q: *mut u8, n: *const u8) -> c_int;

    pub fn crypto_core_ristretto255_add(r: *mut u8, p: *const u8, q: *const u8) -> c_int;
    pub fn crypto_core_ristretto255_sub(r: *mut u8, p: *const u8, q: *const u8) -> c_int;
    pub fn crypto_core_ristretto255_from_hash(p: *mut u8, r: *const u8) -> c_int;
    pub fn crypto_core_ristretto255_is_valid_point(p: *const u8) -> c_int;
    pub fn crypto_core_ristretto255_random(p: *mut u8);
    pub fn crypto_core_ristretto255_scalar_random(r: *mut u8);
    pub fn crypto_core_ristretto255_scalar_add(z: *mut u8, x: *const u8, y: *const u8);
    pub fn crypto_core_ristretto255_scalar_sub(z: *mut u8, x: *const u8, y: *const u8);
    pub fn crypto_core_ristretto255_scalar_mul(z: *mut u8, x: *const u8, y: *const u8);
    pub fn crypto_core_ristretto255_scalar_complement(comp: *mut u8, s: *const u8);
    pub fn crypto_core_ristretto255_scalar_negate(neg: *mut u8, s: *const u8);
    pub fn crypto_core_ristretto255_scalar_invert(recip: *mut u8, s: *const u8) -> c_int;
    pub fn crypto_core_ristretto255_scalar_reduce(r: *mut u8, s: *const u8);

    pub fn crypto_pwhash(out: *mut u8, outlen: U64, passwd: *const u8, passwdlen: U64, salt: *const u8, opslimit: U64, memlimit: usize, alg: c_int) -> c_int;
    pub fn crypto_pwhash_argon2id(out: *mut u8, outlen: U64, passwd: *const u8, passwdlen: U64, salt: *const u8, opslimit: U64, memlimit: usize, alg: c_int) -> c_int;
    pub fn crypto_pwhash_str(out: *mut u8, passwd: *const u8, passwdlen: U64, opslimit: U64, memlimit: usize) -> c_int;
    pub fn crypto_pwhash_str_verify(s: *const u8, passwd: *const u8, passwdlen: U64) -> c_int;
    pub fn crypto_pwhash_str_needs_rehash(s: *const u8, opslimit: U64, memlimit: usize) -> c_int;
    pub fn crypto_pwhash_scryptsalsa208sha256(out: *mut u8, outlen: U64, passwd: *const u8, passwdlen: U64, salt: *const u8, opslimit: U64, memlimit: usize) -> c_int;
    pub fn crypto_pwhash_scryptsalsa208sha256_str(out: *mut u8, passwd: *const u8, passwdlen: U64, opslimit: U64, memlimit: usize) -> c_int;
    pub fn crypto_pwhash_scryptsalsa208sha256_str_verify(s: *const u8, passwd: *const u8, passwdlen: U64) -> c_int;
}
