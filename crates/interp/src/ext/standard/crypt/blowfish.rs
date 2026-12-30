//! bcrypt, the `$2` schemes of `crypt()`, on the `blowfish` crate's cipher. The
//! variants differ in how the password becomes the key, which follows
//! `crypt_blowfish.c` by Solar Designer (public domain) as PHP ships it.

use blowfish::Blowfish;

/// The alphabet of bcrypt's base64.
const ALPHABET: &[u8; 64] = b"./ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

/// The 18 words of the key: the password with its closing NUL, again and
/// again. `$2x$` sign-extends bytes above 127, an old fault kept so that its
/// hashes still verify. The first element is for the first pass, which `$2a$`
/// changes in one bit where the fault would have made a collision; the second
/// is for every other.
fn key(password: &[u8], variant: u8) -> ([u8; 72], [u8; 72]) {
    let mut bytes = password.iter().copied().chain([0]).cycle();
    let mut expanded = [0; 72];
    let (mut difference, mut sign) = (0, 0);
    for word in expanded.chunks_mut(4) {
        let (mut correct, mut faulty) = (0u32, 0u32);
        for (index, byte) in bytes.by_ref().take(4).enumerate() {
            correct = correct << 8 | u32::from(byte);
            faulty = faulty << 8 | byte as i8 as u32;
            if index > 0 {
                sign |= faulty & 0x80;
            }
        }
        difference |= correct ^ faulty;
        word.copy_from_slice(&if variant == b'x' { faulty } else { correct }.to_be_bytes());
    }
    let mut first = expanded;
    if variant == b'a' && difference == 0 && sign != 0 {
        first[1] ^= 1;
    }
    (first, expanded)
}

/// The value of one character of a salt.
fn value(c: u8) -> Option<u32> {
    ALPHABET.iter().position(|&a| a == c).map(|n| n as u32)
}

fn encode(out: &mut Vec<u8>, bytes: &[u8]) {
    for group in bytes.chunks(3) {
        let bits = group.iter().enumerate().fold(0, |bits, (i, &b)| bits | u32::from(b) << (16 - 8 * i));
        for i in 0..=group.len() {
            out.push(ALPHABET[(bits >> (18 - 6 * i)) as usize & 63]);
        }
    }
}

/// `setting` is `$2?$`, two digits of cost, `$` and 22 characters of salt.
pub fn hash(password: &[u8], setting: &[u8]) -> Option<Vec<u8>> {
    let [b'$', b'2', variant @ (b'a' | b'b' | b'x' | b'y'), b'$', tens @ b'0'..=b'3', ones @ b'0'..=b'9', b'$', ..] =
        *setting
    else {
        return None;
    };
    let cost = u32::from(tens - b'0') * 10 + u32::from(ones - b'0');
    if !(4..=31).contains(&cost) {
        return None;
    }
    let mut salt = Vec::with_capacity(16);
    let (mut bits, mut count) = (0u32, 0);
    for &c in setting.get(7..29)? {
        bits = bits << 6 | value(c)?;
        count += 6;
        if count >= 8 {
            count -= 8;
            salt.push((bits >> count) as u8);
        }
    }
    salt.truncate(16);

    let (first, expanded) = key(password, variant);
    let mut state: Blowfish = Blowfish::bc_init_state();
    state.salted_expand_key(&salt, &first);
    for _ in 0..1u64 << cost {
        state.bc_expand_key(&expanded);
        state.bc_expand_key(&salt);
    }
    // "OrpheanBeholderScryDoubt" encrypted 64 times.
    let mut text = [0x4f72_7068u32, 0x6561_6e42, 0x6568_6f6c, 0x6465_7253, 0x6372_7944, 0x6f75_6274];
    for pair in text.chunks_mut(2) {
        for _ in 0..64 {
            pair.copy_from_slice(&state.bc_encrypt([pair[0], pair[1]]));
        }
    }
    let digest: Vec<u8> = text.iter().flat_map(|word| word.to_be_bytes()).collect();

    let mut out = setting[..7].to_vec();
    encode(&mut out, &salt);
    encode(&mut out, &digest[..23]);
    Some(out)
}