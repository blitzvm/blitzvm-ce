//! The Tiger hash with 3 or 4 passes.
//!
//! Translated from php-src 8.6 ext/hash/hash_tiger.c
//! (Copyright The PHP Group and Contributors; author Michael Wallner),
//! Modified BSD License (BSD-3-Clause).

use super::tiger_tables::SBOXES;

fn round(a: &mut u64, b: &mut u64, c: &mut u64, x: u64, multiplier: u64) {
    *c ^= x;
    let byte = |n: u32| (*c >> (n * 8)) as usize & 0xFF;
    *a = a.wrapping_sub(SBOXES[0][byte(0)] ^ SBOXES[1][byte(2)] ^ SBOXES[2][byte(4)] ^ SBOXES[3][byte(6)]);
    *b = b.wrapping_add(SBOXES[3][byte(1)] ^ SBOXES[2][byte(3)] ^ SBOXES[1][byte(5)] ^ SBOXES[0][byte(7)]);
    *b = b.wrapping_mul(multiplier);
}

fn pass(a: &mut u64, b: &mut u64, c: &mut u64, x: &[u64; 8], multiplier: u64) {
    for (i, &word) in x.iter().enumerate() {
        match i % 3 {
            0 => round(a, b, c, word, multiplier),
            1 => round(b, c, a, word, multiplier),
            _ => round(c, a, b, word, multiplier),
        }
    }
}

fn key_schedule(x: &mut [u64; 8]) {
    x[0] = x[0].wrapping_sub(x[7] ^ 0xA5A5_A5A5_A5A5_A5A5);
    x[1] ^= x[0];
    x[2] = x[2].wrapping_add(x[1]);
    x[3] = x[3].wrapping_sub(x[2] ^ (!x[1] << 19));
    x[4] ^= x[3];
    x[5] = x[5].wrapping_add(x[4]);
    x[6] = x[6].wrapping_sub(x[5] ^ (!x[4] >> 23));
    x[7] ^= x[6];
    x[0] = x[0].wrapping_add(x[7]);
    x[1] = x[1].wrapping_sub(x[0] ^ (!x[7] << 19));
    x[2] ^= x[1];
    x[3] = x[3].wrapping_add(x[2]);
    x[4] = x[4].wrapping_sub(x[3] ^ (!x[2] >> 23));
    x[5] ^= x[4];
    x[6] = x[6].wrapping_add(x[5]);
    x[7] = x[7].wrapping_sub(x[6] ^ 0x0123_4567_89AB_CDEF);
}

fn compress(state: &mut [u64; 3], block: &[u8], passes: u32) {
    let mut x = [0u64; 8];
    for (word, bytes) in x.iter_mut().zip(block.chunks(8)) {
        *word = u64::from_le_bytes(bytes.try_into().unwrap_or_default());
    }
    let [mut a, mut b, mut c] = *state;
    pass(&mut a, &mut b, &mut c, &x, 5);
    key_schedule(&mut x);
    pass(&mut c, &mut a, &mut b, &x, 7);
    key_schedule(&mut x);
    pass(&mut b, &mut c, &mut a, &x, 9);
    for _ in 3..passes {
        key_schedule(&mut x);
        pass(&mut a, &mut b, &mut c, &x, 9);
        (a, b, c) = (c, a, b);
    }
    state[0] ^= a;
    state[1] = b.wrapping_sub(state[1]);
    state[2] = c.wrapping_add(state[2]);
}

/// `length` cuts the 24 byte state to the 128, 160 or 192 bit variant.
pub fn tiger(data: &[u8], passes: u32, length: usize) -> Vec<u8> {
    let mut message = data.to_vec();
    message.push(0x01);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&(data.len() as u64 * 8).to_le_bytes());

    let mut state = [0x0123_4567_89AB_CDEF, 0xFEDC_BA98_7654_3210, 0xF096_A5B4_C3B2_E187];
    for block in message.chunks(64) {
        compress(&mut state, block, passes);
    }
    state.iter().flat_map(|word| word.to_le_bytes()).take(length).collect()
}
