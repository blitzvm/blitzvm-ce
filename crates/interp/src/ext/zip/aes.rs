//! WinZip AES encryption of an entry (the AE-1 and AE-2 formats): a salt, two
//! bytes that check the password, the data in counter mode and the start of
//! its HMAC.

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::{Aes128, Aes192, Aes256};
use hmac::{Hmac, Mac};
use sha1::Sha1;

/// The strengths 1, 2 and 3 are AES with 128, 192 and 256 bits.
fn lengths(strength: u8) -> (usize, usize) {
    (4 + 4 * usize::from(strength), 8 + 8 * usize::from(strength))
}

const CHECK: usize = 2;
const CODE: usize = 10;

struct Keys {
    cipher: Vec<u8>,
    authentication: Vec<u8>,
    check: [u8; CHECK],
}

fn keys(password: &[u8], salt: &[u8], length: usize) -> Keys {
    let mut bytes = vec![0; 2 * length + CHECK];
    pbkdf2::pbkdf2_hmac::<Sha1>(password, salt, 1000, &mut bytes);
    Keys {
        cipher: bytes[..length].to_vec(),
        authentication: bytes[length..2 * length].to_vec(),
        check: [bytes[2 * length], bytes[2 * length + 1]],
    }
}

/// Counter mode with a little-endian counter that starts at one. Encrypting
/// and decrypting are the same.
fn apply(key: &[u8], data: &mut [u8]) {
    fn run(cipher: impl BlockEncrypt<BlockSize = aes::cipher::consts::U16>, data: &mut [u8]) {
        for (index, part) in data.chunks_mut(16).enumerate() {
            let mut block = GenericArray::from((index as u128 + 1).to_le_bytes());
            cipher.encrypt_block(&mut block);
            part.iter_mut().zip(block).for_each(|(byte, key)| *byte ^= key);
        }
    }
    match key.len() {
        16 => run(Aes128::new(GenericArray::from_slice(key)), data),
        24 => run(Aes192::new(GenericArray::from_slice(key)), data),
        _ => run(Aes256::new(GenericArray::from_slice(key)), data),
    }
}

fn code(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(data);
    mac.finalize().into_bytes()[..CODE].to_vec()
}

pub enum Failure {
    Password,
    /// Too short to hold what it must.
    Truncated,
}

/// The data, and whether its code is the right one.
pub fn decrypt(strength: u8, password: &[u8], stored: &[u8]) -> Result<(Vec<u8>, bool), Failure> {
    let (salt_length, key_length) = lengths(strength);
    let Some(length) = stored.len().checked_sub(salt_length + CHECK + CODE) else {
        return Err(Failure::Truncated);
    };
    let (salt, rest) = stored.split_at(salt_length);
    let keys = keys(password, salt, key_length);
    if rest[..CHECK] != keys.check {
        return Err(Failure::Password);
    }
    let (encrypted, sent) = rest[CHECK..].split_at(length);
    let sound = code(&keys.authentication, encrypted) == sent;
    let mut data = encrypted.to_vec();
    apply(&keys.cipher, &mut data);
    Ok((data, sound))
}

pub fn encrypt(strength: u8, password: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    let (salt_length, key_length) = lengths(strength);
    let mut out = vec![0; salt_length];
    getrandom::fill(&mut out).ok()?;
    let keys = keys(password, &out, key_length);
    out.extend(keys.check);
    let mut encrypted = data.to_vec();
    apply(&keys.cipher, &mut encrypted);
    let sent = code(&keys.authentication, &encrypted);
    out.extend(encrypted);
    out.extend(sent);
    Some(out)
}
