//! Safe access to the system's libsodium. The bound functions are the ones
//! declared in `ffi.rs`.
//!
//! Why the calls are sound:
//! - Keys, nonces and the like are arrays of the size the library reads, so a
//!   wrong length cannot be passed.
//! - Every output buffer is made here with the size the library writes.
//! - Messages are passed with their own length.
//! - `init` is called before the generators are used; libsodium makes it safe
//!   to call again.

mod ffi;

use std::ffi::{c_int, CStr, CString};

pub fn init() {
    // SAFETY: may be called any number of times.
    unsafe { ffi::sodium_init() };
}

pub fn version() -> String {
    // SAFETY: a static terminated string.
    unsafe { CStr::from_ptr(ffi::sodium_version_string()) }.to_string_lossy().into_owned()
}

pub fn random(length: usize) -> Vec<u8> {
    init();
    let mut out = vec![0; length];
    // SAFETY: the buffer's own length.
    unsafe { ffi::randombytes_buf(out.as_mut_ptr(), length) };
    out
}

fn len(data: &[u8]) -> u64 {
    data.len() as u64
}

fn when<T>(status: c_int, value: T) -> Option<T> {
    (status == 0).then_some(value)
}

/// Whether two strings of one length are equal, in constant time: 0 or -1.
pub fn memcmp(a: &[u8], b: &[u8]) -> i32 {
    assert_eq!(a.len(), b.len());
    // SAFETY: both have this length.
    unsafe { ffi::sodium_memcmp(a.as_ptr(), b.as_ptr(), a.len()) }
}

/// Compares two little-endian numbers of one length.
pub fn compare(a: &[u8], b: &[u8]) -> i32 {
    assert_eq!(a.len(), b.len());
    // SAFETY: both have this length.
    unsafe { ffi::sodium_compare(a.as_ptr(), b.as_ptr(), a.len()) }
}

pub fn increment(number: &mut [u8]) {
    // SAFETY: the buffer's own length.
    unsafe { ffi::sodium_increment(number.as_mut_ptr(), number.len()) }
}

pub fn add(number: &mut [u8], other: &[u8]) {
    assert_eq!(number.len(), other.len());
    // SAFETY: both have this length.
    unsafe { ffi::sodium_add(number.as_mut_ptr(), other.as_ptr(), number.len()) }
}

pub fn bin2hex(data: &[u8]) -> Vec<u8> {
    let mut hex = vec![0; data.len() * 2 + 1];
    // SAFETY: room for two digits a byte and the terminator.
    unsafe { ffi::sodium_bin2hex(hex.as_mut_ptr(), hex.len(), data.as_ptr(), data.len()) };
    hex.pop();
    hex
}

/// The bytes of `hex`, unless not all of it is hexadecimal digits and ignored
/// characters.
pub fn hex2bin(hex: &[u8], ignore: &[u8]) -> Option<Vec<u8>> {
    let ignore = terminated(ignore);
    let mut out = vec![0; hex.len() / 2];
    let mut written = 0;
    let mut end = std::ptr::null();
    // SAFETY: the sizes of the buffers; `ignore` is terminated.
    let status = unsafe {
        ffi::sodium_hex2bin(out.as_mut_ptr(), out.len(), hex.as_ptr(), hex.len(), ignore.as_ptr(), &mut written, &mut end)
    };
    out.truncate(written);
    when(status, out).filter(|_| end == hex.as_ptr_range().end)
}

/// A string as C reads it: up to the first NUL.
fn terminated(text: &[u8]) -> CString {
    CString::new(text.split(|&byte| byte == 0).next().unwrap_or_default()).unwrap_or_default()
}

/// Whether the number names one of the four base64 variants.
pub fn is_base64_variant(variant: i64) -> bool {
    matches!(variant, 1 | 3 | 5 | 7)
}

pub fn bin2base64(data: &[u8], variant: i64) -> Vec<u8> {
    assert!(is_base64_variant(variant));
    let variant = variant as c_int;
    // SAFETY: a computation on numbers.
    let size = unsafe { ffi::sodium_base64_encoded_len(data.len(), variant) };
    let mut out = vec![0; size];
    // SAFETY: the size the library asks for.
    unsafe { ffi::sodium_bin2base64(out.as_mut_ptr(), size, data.as_ptr(), data.len(), variant) };
    out.pop();
    out
}

pub fn base642bin(text: &[u8], variant: i64, ignore: &[u8]) -> Option<Vec<u8>> {
    assert!(is_base64_variant(variant));
    let ignore = terminated(ignore);
    let mut out = vec![0; text.len() / 4 * 3 + 2];
    let mut written = 0;
    let mut end = std::ptr::null();
    // SAFETY: the sizes of the buffers; `ignore` is terminated.
    let status = unsafe {
        ffi::sodium_base642bin(out.as_mut_ptr(), out.len(), text.as_ptr(), text.len(), ignore.as_ptr(), &mut written, &mut end, variant as c_int)
    };
    out.truncate(written);
    when(status, out).filter(|_| end == text.as_ptr_range().end)
}

/// `data` followed by padding up to a multiple of `block`.
pub fn pad(data: &[u8], block: usize) -> Option<Vec<u8>> {
    assert!(block > 0);
    let size = (data.len() / block + 1).checked_mul(block)?;
    let mut out = Vec::new();
    out.try_reserve_exact(size).ok()?;
    out.resize(size, 0);
    out[..data.len()].copy_from_slice(data);
    let mut padded = 0;
    // SAFETY: the buffer holds the data and has the size passed.
    let status = unsafe { ffi::sodium_pad(&mut padded, out.as_mut_ptr(), data.len(), block, size) };
    out.truncate(padded);
    when(status, out)
}

/// The length `padded` had before padding.
pub fn unpad(padded: &[u8], block: usize) -> Option<usize> {
    assert!(block > 0 && padded.len() >= block);
    let mut length = 0;
    // SAFETY: the buffer's own length.
    let status = unsafe { ffi::sodium_unpad(&mut length, padded.as_ptr(), padded.len(), block) };
    when(status, length)
}

pub fn shorthash(message: &[u8], key: &[u8; 16]) -> Option<[u8; 8]> {
    let mut out = [0; 8];
    // SAFETY: the sizes are those of the arrays.
    let status = unsafe { ffi::crypto_shorthash(out.as_mut_ptr(), message.as_ptr(), len(message), key.as_ptr()) };
    when(status, out)
}

/// BLAKE2b. The library accepts 16 to 64 bytes of output, and no key or one of
/// 16 to 64 bytes.
pub fn generichash(message: &[u8], key: &[u8], length: usize) -> Option<Vec<u8>> {
    assert!((16..=64).contains(&length) && key.len() <= 64);
    let mut out = vec![0; length];
    // SAFETY: the sizes of the buffers.
    let status = unsafe {
        ffi::crypto_generichash(out.as_mut_ptr(), length, message.as_ptr(), len(message), key.as_ptr(), key.len())
    };
    when(status, out)
}

/// The state of a BLAKE2b computation, which PHP keeps in a string.
#[repr(C, align(64))]
pub struct HashState([u8; HashState::SIZE]);

impl HashState {
    pub const SIZE: usize = 384;

    pub fn new(key: &[u8], length: usize) -> Option<HashState> {
        assert!((16..=64).contains(&length) && key.len() <= 64);
        // SAFETY: a number.
        assert_eq!(unsafe { ffi::crypto_generichash_statebytes() }, Self::SIZE);
        let mut state = HashState([0; Self::SIZE]);
        // SAFETY: the state has the library's size and alignment.
        let status = unsafe { ffi::crypto_generichash_init(state.0.as_mut_ptr(), key.as_ptr(), key.len(), length) };
        when(status, state)
    }

    /// The state from the bytes it was saved as.
    pub fn restore(bytes: &[u8]) -> Option<HashState> {
        let mut state = HashState([0; Self::SIZE]);
        state.0.copy_from_slice(bytes.get(..Self::SIZE)?);
        // The buffered length is used as an index by the library.
        let buffered = u64::from_le_bytes(state.0[352..360].try_into().ok()?);
        (bytes.len() == Self::SIZE && buffered <= 256).then_some(state)
    }

    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn update(&mut self, message: &[u8]) -> bool {
        // SAFETY: a state made by `new` or checked by `restore`.
        unsafe { ffi::crypto_generichash_update(self.0.as_mut_ptr(), message.as_ptr(), len(message)) == 0 }
    }

    pub fn finish(&mut self, length: usize) -> Option<Vec<u8>> {
        assert!((16..=64).contains(&length));
        let mut out = vec![0; length];
        // SAFETY: as `update`; the output has the length passed.
        let status = unsafe { ffi::crypto_generichash_final(self.0.as_mut_ptr(), out.as_mut_ptr(), length) };
        when(status, out)
    }
}

/// A subkey of `key`, as `crypto_kdf` derives it.
pub fn kdf(length: usize, id: u64, context: &[u8; 8], key: &[u8; 32]) -> Option<Vec<u8>> {
    assert!((16..=64).contains(&length));
    let (mut salt, mut personal) = ([0; 16], [0; 16]);
    salt[..8].copy_from_slice(&id.to_le_bytes());
    personal[..8].copy_from_slice(context);
    let mut out = vec![0; length];
    // SAFETY: salt and personalisation have their 16 bytes.
    let status = unsafe {
        ffi::crypto_generichash_blake2b_salt_personal(out.as_mut_ptr(), length, std::ptr::null(), 0, key.as_ptr(), key.len(), salt.as_ptr(), personal.as_ptr())
    };
    when(status, out)
}

pub fn secretbox(message: &[u8], nonce: &[u8; 24], key: &[u8; 32]) -> Option<Vec<u8>> {
    let mut out = vec![0; message.len() + 16];
    // SAFETY: room for the message and the authenticator.
    let status = unsafe {
        ffi::crypto_secretbox_easy(out.as_mut_ptr(), message.as_ptr(), len(message), nonce.as_ptr(), key.as_ptr())
    };
    when(status, out)
}

pub fn secretbox_open(sealed: &[u8], nonce: &[u8; 24], key: &[u8; 32]) -> Option<Vec<u8>> {
    let mut out = vec![0; sealed.len().checked_sub(16)?];
    // SAFETY: room for the message.
    let status = unsafe {
        ffi::crypto_secretbox_open_easy(out.as_mut_ptr(), sealed.as_ptr(), len(sealed), nonce.as_ptr(), key.as_ptr())
    };
    when(status, out)
}

pub fn auth(message: &[u8], key: &[u8; 32]) -> Option<[u8; 32]> {
    let mut out = [0; 32];
    // SAFETY: the sizes of the arrays.
    let status = unsafe { ffi::crypto_auth(out.as_mut_ptr(), message.as_ptr(), len(message), key.as_ptr()) };
    when(status, out)
}

pub fn auth_verify(mac: &[u8; 32], message: &[u8], key: &[u8; 32]) -> bool {
    // SAFETY: the sizes of the arrays.
    unsafe { ffi::crypto_auth_verify(mac.as_ptr(), message.as_ptr(), len(message), key.as_ptr()) == 0 }
}

/// A stream of XSalsa20 key bytes.
pub fn stream(length: usize, nonce: &[u8; 24], key: &[u8; 32]) -> Option<Vec<u8>> {
    let mut out = zeroes(length)?;
    // SAFETY: the buffer's own length.
    let status = unsafe { ffi::crypto_stream(out.as_mut_ptr(), length as u64, nonce.as_ptr(), key.as_ptr()) };
    when(status, out)
}

pub fn stream_xor(message: &[u8], nonce: &[u8; 24], key: &[u8; 32]) -> Option<Vec<u8>> {
    let mut out = vec![0; message.len()];
    // SAFETY: the output is as long as the message.
    let status = unsafe {
        ffi::crypto_stream_xor(out.as_mut_ptr(), message.as_ptr(), len(message), nonce.as_ptr(), key.as_ptr())
    };
    when(status, out)
}

pub fn stream_xchacha20(length: usize, nonce: &[u8; 24], key: &[u8; 32]) -> Option<Vec<u8>> {
    let mut out = zeroes(length)?;
    // SAFETY: the buffer's own length.
    let status = unsafe { ffi::crypto_stream_xchacha20(out.as_mut_ptr(), length as u64, nonce.as_ptr(), key.as_ptr()) };
    when(status, out)
}

pub fn stream_xchacha20_xor(message: &[u8], nonce: &[u8; 24], counter: u64, key: &[u8; 32]) -> Option<Vec<u8>> {
    let mut out = vec![0; message.len()];
    // SAFETY: the output is as long as the message.
    let status = unsafe {
        ffi::crypto_stream_xchacha20_xor_ic(out.as_mut_ptr(), message.as_ptr(), len(message), nonce.as_ptr(), counter, key.as_ptr())
    };
    when(status, out)
}

/// A buffer of zeroes, or nothing if there is no memory for it.
fn zeroes(length: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    out.try_reserve_exact(length).ok()?;
    out.resize(length, 0);
    Some(out)
}

pub fn aes256gcm_is_available() -> bool {
    init();
    // SAFETY: asks about the processor.
    unsafe { ffi::crypto_aead_aes256gcm_is_available() == 1 }
}

macro_rules! aead {
    ($encrypt:ident, $decrypt:ident, $raw_encrypt:ident, $raw_decrypt:ident, $nonce:literal) => {
        pub fn $encrypt(message: &[u8], data: &[u8], nonce: &[u8; $nonce], key: &[u8; 32]) -> Option<Vec<u8>> {
            init();
            let mut out = vec![0; message.len() + 16];
            let mut written = 0;
            // SAFETY: room for the message and the authenticator.
            let status = unsafe {
                ffi::$raw_encrypt(out.as_mut_ptr(), &mut written, message.as_ptr(), len(message), data.as_ptr(), len(data), std::ptr::null(), nonce.as_ptr(), key.as_ptr())
            };
            out.truncate(written as usize);
            when(status, out)
        }

        pub fn $decrypt(sealed: &[u8], data: &[u8], nonce: &[u8; $nonce], key: &[u8; 32]) -> Option<Vec<u8>> {
            init();
            let mut out = vec![0; sealed.len().checked_sub(16)?];
            let mut written = 0;
            // SAFETY: room for the message.
            let status = unsafe {
                ffi::$raw_decrypt(out.as_mut_ptr(), &mut written, std::ptr::null_mut(), sealed.as_ptr(), len(sealed), data.as_ptr(), len(data), nonce.as_ptr(), key.as_ptr())
            };
            out.truncate(written as usize);
            when(status, out)
        }
    };
}

// AES-GCM may only be called where `aes256gcm_is_available` holds; elsewhere
// the library's functions abort.
aead!(aes256gcm_encrypt, aes256gcm_decrypt, crypto_aead_aes256gcm_encrypt, crypto_aead_aes256gcm_decrypt, 12);
aead!(chacha20poly1305_encrypt, chacha20poly1305_decrypt, crypto_aead_chacha20poly1305_encrypt, crypto_aead_chacha20poly1305_decrypt, 8);
aead!(chacha20poly1305_ietf_encrypt, chacha20poly1305_ietf_decrypt, crypto_aead_chacha20poly1305_ietf_encrypt, crypto_aead_chacha20poly1305_ietf_decrypt, 12);
aead!(xchacha20poly1305_ietf_encrypt, xchacha20poly1305_ietf_decrypt, crypto_aead_xchacha20poly1305_ietf_encrypt, crypto_aead_xchacha20poly1305_ietf_decrypt, 24);

/// The state of a secret stream, which PHP keeps in a string: the key, the
/// nonce and padding.
pub const STREAM_STATE: usize = 52;
pub const STREAM_HEADER: usize = 24;

fn check_stream_state() {
    // SAFETY: a number.
    assert_eq!(unsafe { ffi::crypto_secretstream_xchacha20poly1305_statebytes() }, STREAM_STATE);
}

pub fn stream_init_push(key: &[u8; 32]) -> Option<([u8; STREAM_STATE], [u8; STREAM_HEADER])> {
    init();
    check_stream_state();
    let (mut state, mut header) = ([0; STREAM_STATE], [0; STREAM_HEADER]);
    // SAFETY: the sizes of the arrays.
    let status = unsafe {
        ffi::crypto_secretstream_xchacha20poly1305_init_push(state.as_mut_ptr(), header.as_mut_ptr(), key.as_ptr())
    };
    when(status, (state, header))
}

pub fn stream_push(state: &mut [u8; STREAM_STATE], message: &[u8], data: &[u8], tag: u8) -> Option<Vec<u8>> {
    check_stream_state();
    let mut out = vec![0; message.len() + 17];
    let mut written = 0;
    // SAFETY: room for the message, the tag and the authenticator.
    let status = unsafe {
        ffi::crypto_secretstream_xchacha20poly1305_push(state.as_mut_ptr(), out.as_mut_ptr(), &mut written, message.as_ptr(), len(message), data.as_ptr(), len(data), tag)
    };
    out.truncate(written as usize);
    when(status, out)
}

pub fn stream_init_pull(header: &[u8; STREAM_HEADER], key: &[u8; 32]) -> Option<[u8; STREAM_STATE]> {
    check_stream_state();
    let mut state = [0; STREAM_STATE];
    // SAFETY: the sizes of the arrays.
    let status = unsafe {
        ffi::crypto_secretstream_xchacha20poly1305_init_pull(state.as_mut_ptr(), header.as_ptr(), key.as_ptr())
    };
    when(status, state)
}

/// The next message and its tag.
pub fn stream_pull(state: &mut [u8; STREAM_STATE], sealed: &[u8], data: &[u8]) -> Option<(Vec<u8>, u8)> {
    check_stream_state();
    let mut out = vec![0; sealed.len().checked_sub(17)?];
    let (mut written, mut tag) = (0, 0);
    // SAFETY: room for the message.
    let status = unsafe {
        ffi::crypto_secretstream_xchacha20poly1305_pull(state.as_mut_ptr(), out.as_mut_ptr(), &mut written, &mut tag, sealed.as_ptr(), len(sealed), data.as_ptr(), len(data))
    };
    out.truncate(written as usize);
    when(status, (out, tag))
}

pub fn stream_rekey(state: &mut [u8; STREAM_STATE]) {
    check_stream_state();
    // SAFETY: the state has the library's size.
    unsafe { ffi::crypto_secretstream_xchacha20poly1305_rekey(state.as_mut_ptr()) }
}

/// A secret key and its public key.
pub type Pair<const SECRET: usize> = ([u8; SECRET], [u8; 32]);

pub fn box_keypair(seed: Option<&[u8; 32]>) -> Option<Pair<32>> {
    init();
    let (mut secret, mut public) = ([0; 32], [0; 32]);
    // SAFETY: the sizes of the arrays.
    let status = unsafe {
        match seed {
            Some(seed) => ffi::crypto_box_seed_keypair(public.as_mut_ptr(), secret.as_mut_ptr(), seed.as_ptr()),
            None => ffi::crypto_box_keypair(public.as_mut_ptr(), secret.as_mut_ptr()),
        }
    };
    when(status, (secret, public))
}

pub fn box_easy(message: &[u8], nonce: &[u8; 24], public: &[u8; 32], secret: &[u8; 32]) -> Option<Vec<u8>> {
    let mut out = vec![0; message.len() + 16];
    // SAFETY: room for the message and the authenticator.
    let status = unsafe {
        ffi::crypto_box_easy(out.as_mut_ptr(), message.as_ptr(), len(message), nonce.as_ptr(), public.as_ptr(), secret.as_ptr())
    };
    when(status, out)
}

pub fn box_open(sealed: &[u8], nonce: &[u8; 24], public: &[u8; 32], secret: &[u8; 32]) -> Option<Vec<u8>> {
    let mut out = vec![0; sealed.len().checked_sub(16)?];
    // SAFETY: room for the message.
    let status = unsafe {
        ffi::crypto_box_open_easy(out.as_mut_ptr(), sealed.as_ptr(), len(sealed), nonce.as_ptr(), public.as_ptr(), secret.as_ptr())
    };
    when(status, out)
}

pub fn box_seal(message: &[u8], public: &[u8; 32]) -> Option<Vec<u8>> {
    init();
    let mut out = vec![0; message.len() + 48];
    // SAFETY: room for the message, the key and the authenticator.
    let status = unsafe { ffi::crypto_box_seal(out.as_mut_ptr(), message.as_ptr(), len(message), public.as_ptr()) };
    when(status, out)
}

pub fn box_seal_open(sealed: &[u8], public: &[u8; 32], secret: &[u8; 32]) -> Option<Vec<u8>> {
    let mut out = vec![0; sealed.len().checked_sub(48)?];
    // SAFETY: room for the message.
    let status = unsafe {
        ffi::crypto_box_seal_open(out.as_mut_ptr(), sealed.as_ptr(), len(sealed), public.as_ptr(), secret.as_ptr())
    };
    when(status, out)
}

pub fn sign_keypair(seed: Option<&[u8; 32]>) -> Option<Pair<64>> {
    init();
    let (mut secret, mut public) = ([0; 64], [0; 32]);
    // SAFETY: the sizes of the arrays.
    let status = unsafe {
        match seed {
            Some(seed) => ffi::crypto_sign_seed_keypair(public.as_mut_ptr(), secret.as_mut_ptr(), seed.as_ptr()),
            None => ffi::crypto_sign_keypair(public.as_mut_ptr(), secret.as_mut_ptr()),
        }
    };
    when(status, (secret, public))
}

pub fn sign_public_key(secret: &[u8; 64]) -> Option<[u8; 32]> {
    let mut public = [0; 32];
    // SAFETY: the sizes of the arrays.
    let status = unsafe { ffi::crypto_sign_ed25519_sk_to_pk(public.as_mut_ptr(), secret.as_ptr()) };
    when(status, public)
}

pub fn sign(message: &[u8], secret: &[u8; 64]) -> Option<Vec<u8>> {
    let mut out = vec![0; message.len() + 64];
    let mut written = 0;
    // SAFETY: room for the signature and the message.
    let status = unsafe {
        ffi::crypto_sign(out.as_mut_ptr(), &mut written, message.as_ptr(), len(message), secret.as_ptr())
    };
    out.truncate(written as usize);
    when(status, out)
}

pub fn sign_open(signed: &[u8], public: &[u8; 32]) -> Option<Vec<u8>> {
    let mut out = vec![0; signed.len()];
    let mut written = 0;
    // SAFETY: the message is no longer than the signed one.
    let status = unsafe {
        ffi::crypto_sign_open(out.as_mut_ptr(), &mut written, signed.as_ptr(), len(signed), public.as_ptr())
    };
    out.truncate(written as usize);
    when(status, out)
}

pub fn sign_detached(message: &[u8], secret: &[u8; 64]) -> Option<Vec<u8>> {
    let mut out = vec![0; 64];
    let mut written = 0;
    // SAFETY: room for a signature.
    let status = unsafe {
        ffi::crypto_sign_detached(out.as_mut_ptr(), &mut written, message.as_ptr(), len(message), secret.as_ptr())
    };
    out.truncate(written as usize);
    when(status, out)
}

pub fn sign_verify_detached(signature: &[u8; 64], message: &[u8], public: &[u8; 32]) -> bool {
    // SAFETY: the sizes of the arrays.
    unsafe {
        ffi::crypto_sign_verify_detached(signature.as_ptr(), message.as_ptr(), len(message), public.as_ptr()) == 0
    }
}

/// Functions from fixed inputs to 32 bytes.
macro_rules! point {
    ($($name:ident = $raw:ident($($input:ident: $size:literal),+);)+) => { $(
        pub fn $name($($input: &[u8; $size]),+) -> Option<[u8; 32]> {
            init();
            let mut out = [0; 32];
            // SAFETY: the sizes of the arrays.
            let status = unsafe { ffi::$raw(out.as_mut_ptr(), $($input.as_ptr()),+) };
            when(status, out)
        }
    )+ };
}

point! {
    ed25519_secret_to_curve25519 = crypto_sign_ed25519_sk_to_curve25519(key: 64);
    ed25519_public_to_curve25519 = crypto_sign_ed25519_pk_to_curve25519(key: 32);
    scalarmult = crypto_scalarmult(scalar: 32, point: 32);
    scalarmult_base = crypto_scalarmult_base(scalar: 32);
    ristretto_scalarmult = crypto_scalarmult_ristretto255(scalar: 32, point: 32);
    ristretto_scalarmult_base = crypto_scalarmult_ristretto255_base(scalar: 32);
    ristretto_add = crypto_core_ristretto255_add(p: 32, q: 32);
    ristretto_sub = crypto_core_ristretto255_sub(p: 32, q: 32);
    ristretto_from_hash = crypto_core_ristretto255_from_hash(hash: 64);
    ristretto_scalar_invert = crypto_core_ristretto255_scalar_invert(scalar: 32);
}

/// Functions on scalars that cannot fail.
macro_rules! scalar {
    ($($name:ident = $raw:ident($($input:ident: $size:literal),*);)+) => { $(
        pub fn $name($($input: &[u8; $size]),*) -> [u8; 32] {
            init();
            let mut out = [0; 32];
            // SAFETY: the sizes of the arrays.
            unsafe { ffi::$raw(out.as_mut_ptr(), $($input.as_ptr()),*) };
            out
        }
    )+ };
}

scalar! {
    ristretto_random = crypto_core_ristretto255_random();
    ristretto_scalar_random = crypto_core_ristretto255_scalar_random();
    ristretto_scalar_add = crypto_core_ristretto255_scalar_add(x: 32, y: 32);
    ristretto_scalar_sub = crypto_core_ristretto255_scalar_sub(x: 32, y: 32);
    ristretto_scalar_mul = crypto_core_ristretto255_scalar_mul(x: 32, y: 32);
    ristretto_scalar_complement = crypto_core_ristretto255_scalar_complement(s: 32);
    ristretto_scalar_negate = crypto_core_ristretto255_scalar_negate(s: 32);
    ristretto_scalar_reduce = crypto_core_ristretto255_scalar_reduce(s: 64);
}

pub fn ristretto_is_valid_point(point: &[u8; 32]) -> bool {
    // SAFETY: the size of the array.
    unsafe { ffi::crypto_core_ristretto255_is_valid_point(point.as_ptr()) == 1 }
}

pub const ARGON2I: i64 = 1;
pub const ARGON2ID: i64 = 2;

/// `crypto_pwhash` with Argon2i or Argon2id; the limits are the library's to
/// refuse.
pub fn pwhash(length: usize, password: &[u8], salt: &[u8; 16], ops: u64, memory: usize, algorithm: i64) -> Option<Vec<u8>> {
    init();
    let mut out = zeroes(length)?;
    let raw = if algorithm == ARGON2ID { ffi::crypto_pwhash_argon2id } else { ffi::crypto_pwhash };
    // SAFETY: the sizes of the buffers.
    let status = unsafe {
        raw(out.as_mut_ptr(), length as u64, password.as_ptr(), len(password), salt.as_ptr(), ops, memory, algorithm as c_int)
    };
    when(status, out)
}

macro_rules! pwhash_string {
    ($make:ident, $verify:ident, $raw_make:ident, $raw_verify:ident, $size:literal) => {
        /// A password hash as text.
        pub fn $make(password: &[u8], ops: u64, memory: usize) -> Option<Vec<u8>> {
            init();
            let mut out = vec![0; $size];
            // SAFETY: the buffer has the library's size for these strings.
            let status = unsafe { ffi::$raw_make(out.as_mut_ptr(), password.as_ptr(), len(password), ops, memory) };
            let end = out.iter().position(|&byte| byte == 0).unwrap_or(out.len());
            out.truncate(end);
            when(status, out)
        }

        pub fn $verify(hash: &[u8], password: &[u8]) -> bool {
            init();
            // The library reads a terminated string of at most this size.
            let mut text = [0; $size];
            let used = hash.len().min($size - 1);
            text[..used].copy_from_slice(&hash[..used]);
            // SAFETY: `text` is terminated.
            unsafe { ffi::$raw_verify(text.as_ptr(), password.as_ptr(), len(password)) == 0 }
        }
    };
}

pwhash_string!(pwhash_str, pwhash_str_verify, crypto_pwhash_str, crypto_pwhash_str_verify, 128);
pwhash_string!(scrypt_str, scrypt_str_verify, crypto_pwhash_scryptsalsa208sha256_str, crypto_pwhash_scryptsalsa208sha256_str_verify, 102);

pub fn pwhash_str_needs_rehash(hash: &[u8], ops: u64, memory: usize) -> bool {
    init();
    let hash = terminated(hash);
    // SAFETY: a terminated string.
    unsafe { ffi::crypto_pwhash_str_needs_rehash(hash.as_ptr().cast(), ops, memory) != 0 }
}

pub fn scrypt(length: usize, password: &[u8], salt: &[u8; 32], ops: u64, memory: usize) -> Option<Vec<u8>> {
    init();
    let mut out = zeroes(length)?;
    // SAFETY: the sizes of the buffers.
    let status = unsafe {
        ffi::crypto_pwhash_scryptsalsa208sha256(out.as_mut_ptr(), length as u64, password.as_ptr(), len(password), salt.as_ptr(), ops, memory)
    };
    when(status, out)
}
