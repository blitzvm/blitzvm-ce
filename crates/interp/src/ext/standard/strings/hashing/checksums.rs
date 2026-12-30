//! The non-cryptographic hashes. MurmurHash3 is Austin Appleby's public
//! domain algorithm; the others are the textbook definitions, with the byte
//! order PHP prints them in.

pub fn adler32(data: &[u8]) -> Vec<u8> {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16 | a).to_be_bytes().to_vec()
}

/// A CRC that takes the low bit first, with the polynomial written reversed.
fn crc_reflected(data: &[u8], polynomial: u32) -> u32 {
    let mut state = !0u32;
    for &byte in data {
        state ^= u32::from(byte);
        for _ in 0..8 {
            state = if state & 1 != 0 { state >> 1 ^ polynomial } else { state >> 1 };
        }
    }
    !state
}

/// The CRC of `crc32()`, ethernet and zip.
pub fn crc32_value(data: &[u8]) -> u32 {
    crc_reflected(data, 0xEDB8_8320)
}

pub fn crc32b(data: &[u8]) -> Vec<u8> {
    crc32_value(data).to_be_bytes().to_vec()
}

pub fn crc32c(data: &[u8]) -> Vec<u8> {
    crc_reflected(data, 0x82F6_3B78).to_be_bytes().to_vec()
}

/// PHP's "crc32" is the variant of bzip2 (high bit first), printed with the
/// lowest byte first.
pub fn crc32(data: &[u8]) -> Vec<u8> {
    let mut state = !0u32;
    for &byte in data {
        state ^= u32::from(byte) << 24;
        for _ in 0..8 {
            state = if state & 0x8000_0000 != 0 { state << 1 ^ 0x04C1_1DB7 } else { state << 1 };
        }
    }
    (!state).to_le_bytes().to_vec()
}

/// FNV-1 multiplies and then xors; FNV-1a does it the other way round.
pub fn fnv32(data: &[u8], xor_first: bool) -> Vec<u8> {
    let mut hash = 0x811C_9DC5u32;
    for &byte in data {
        if xor_first {
            hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
        } else {
            hash = hash.wrapping_mul(0x0100_0193) ^ u32::from(byte);
        }
    }
    hash.to_be_bytes().to_vec()
}

pub fn fnv64(data: &[u8], xor_first: bool) -> Vec<u8> {
    let mut hash = 0xCBF2_9CE4_8422_2325u64;
    for &byte in data {
        if xor_first {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3);
        } else {
            hash = hash.wrapping_mul(0x0100_0000_01B3) ^ u64::from(byte);
        }
    }
    hash.to_be_bytes().to_vec()
}

/// Bob Jenkins's one-at-a-time hash.
pub fn joaat(data: &[u8]) -> Vec<u8> {
    let mut hash = 0u32;
    for &byte in data {
        hash = hash.wrapping_add(u32::from(byte));
        hash = hash.wrapping_add(hash << 10);
        hash ^= hash >> 6;
    }
    hash = hash.wrapping_add(hash << 3);
    hash ^= hash >> 11;
    hash = hash.wrapping_add(hash << 15);
    hash.to_be_bytes().to_vec()
}

/// Up to four bytes as a little-endian number.
fn word(bytes: &[u8]) -> u32 {
    bytes.iter().rev().fold(0, |value, &b| value << 8 | u32::from(b))
}

fn long_word(bytes: &[u8]) -> u64 {
    bytes.iter().rev().fold(0, |value, &b| value << 8 | u64::from(b))
}

fn mix32(mut h: u32) -> u32 {
    h ^= h >> 16;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^ h >> 16
}

fn mix64(mut k: u64) -> u64 {
    k ^= k >> 33;
    k = k.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    k ^= k >> 33;
    k = k.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
    k ^ k >> 33
}

/// MurmurHash3 x86 32-bit.
pub fn murmur3a(data: &[u8], seed: u32) -> Vec<u8> {
    let (c1, c2) = (0xCC9E_2D51u32, 0x1B87_3593u32);
    let mut h = seed;
    for block in data.chunks(4) {
        let k = word(block).wrapping_mul(c1).rotate_left(15).wrapping_mul(c2);
        h ^= k;
        if block.len() == 4 {
            h = h.rotate_left(13).wrapping_mul(5).wrapping_add(0xE654_6B64);
        }
    }
    mix32(h ^ data.len() as u32).to_be_bytes().to_vec()
}

/// MurmurHash3 x86 128-bit: four lanes of 32 bits.
pub fn murmur3c(data: &[u8], seed: u32) -> Vec<u8> {
    const C: [u32; 4] = [0x239B_961B, 0xAB0E_9789, 0x38B3_4AE5, 0xA1E3_8B93];
    const KEY_ROTATE: [u32; 4] = [15, 16, 17, 18];
    const HASH_ROTATE: [u32; 4] = [19, 17, 15, 13];
    const ADD: [u32; 4] = [0x561C_CD1B, 0x0BCA_A747, 0x96CD_1C35, 0x32AC_3B17];
    let mut h = [seed; 4];
    for block in data.chunks(16) {
        for (lane, piece) in block.chunks(4).enumerate() {
            let k = word(piece).wrapping_mul(C[lane]).rotate_left(KEY_ROTATE[lane]).wrapping_mul(C[(lane + 1) % 4]);
            h[lane] ^= k;
            if block.len() == 16 {
                h[lane] = h[lane].rotate_left(HASH_ROTATE[lane]).wrapping_add(h[(lane + 1) % 4]);
                h[lane] = h[lane].wrapping_mul(5).wrapping_add(ADD[lane]);
            }
        }
    }
    for lane in &mut h {
        *lane ^= data.len() as u32;
    }
    let spread = |h: &mut [u32; 4]| {
        h[0] = h[0].wrapping_add(h[1]).wrapping_add(h[2]).wrapping_add(h[3]);
        for lane in 1..4 {
            h[lane] = h[lane].wrapping_add(h[0]);
        }
    };
    spread(&mut h);
    h = h.map(mix32);
    spread(&mut h);
    h.iter().flat_map(|lane| lane.to_be_bytes()).collect()
}

/// MurmurHash3 x64 128-bit: two lanes of 64 bits.
pub fn murmur3f(data: &[u8], seed: u64) -> Vec<u8> {
    let (c1, c2) = (0x87C3_7B91_1142_53D5u64, 0x4CF5_AD43_2745_937Fu64);
    let (mut h1, mut h2) = (seed, seed);
    for block in data.chunks(16) {
        let (first, second) = block.split_at(block.len().min(8));
        let k1 = long_word(first).wrapping_mul(c1).rotate_left(31).wrapping_mul(c2);
        let k2 = long_word(second).wrapping_mul(c2).rotate_left(33).wrapping_mul(c1);
        h1 ^= k1;
        if block.len() == 16 {
            h1 = h1.rotate_left(27).wrapping_add(h2).wrapping_mul(5).wrapping_add(0x52DC_E729);
        }
        h2 ^= k2;
        if block.len() == 16 {
            h2 = h2.rotate_left(31).wrapping_add(h1).wrapping_mul(5).wrapping_add(0x3849_5AB5);
        }
    }
    h1 ^= data.len() as u64;
    h2 ^= data.len() as u64;
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    h1 = mix64(h1);
    h2 = mix64(h2);
    h1 = h1.wrapping_add(h2);
    h2 = h2.wrapping_add(h1);
    [h1.to_be_bytes(), h2.to_be_bytes()].concat()
}
