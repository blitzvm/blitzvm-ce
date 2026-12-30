//! The HAVAL hashes: 3, 4 or 5 passes, 128 to 256 bits.
//!
//! Translated from php-src 8.6 ext/hash/hash_haval.c
//! (Copyright The PHP Group and Contributors; author Sara Golemon),
//! Modified BSD License (BSD-3-Clause).

use super::haval_tables::{CONSTANTS, ORDER, START};

/// The boolean function of a pass, of the seven words x6 down to x0.
fn boolean(pass: usize, [x6, x5, x4, x3, x2, x1, x0]: [u32; 7]) -> u32 {
    match pass {
        0 => (x1 & x4) ^ (x2 & x5) ^ (x3 & x6) ^ (x0 & x1) ^ x0,
        1 => (x1 & x2 & x3) ^ (x2 & x4 & x5) ^ (x1 & x2) ^ (x1 & x4) ^ (x2 & x6) ^ (x3 & x5) ^ (x4 & x5) ^ (x0 & x2) ^ x0,
        2 => (x1 & x2 & x3) ^ (x1 & x4) ^ (x2 & x5) ^ (x3 & x6) ^ (x0 & x3) ^ x0,
        3 => {
            (x1 & x2 & x3) ^ (x2 & x4 & x5) ^ (x3 & x4 & x6) ^ (x1 & x4) ^ (x2 & x6) ^ (x3 & x4) ^ (x3 & x5)
                ^ (x3 & x6) ^ (x4 & x5) ^ (x4 & x6) ^ (x0 & x4) ^ x0
        }
        _ => (x1 & x4) ^ (x2 & x5) ^ (x3 & x6) ^ (x0 & x1 & x2 & x3) ^ (x0 & x5) ^ x0,
    }
}

/// How the state words are handed to each pass's function; this differs with
/// the total number of passes.
fn permutations(passes: usize) -> &'static [[usize; 7]] {
    match passes {
        3 => &[[1, 0, 3, 5, 6, 2, 4], [4, 2, 1, 0, 5, 3, 6], [6, 1, 2, 3, 4, 5, 0]],
        4 => &[[2, 6, 1, 4, 5, 3, 0], [3, 5, 2, 0, 1, 6, 4], [1, 4, 3, 6, 0, 2, 5], [6, 4, 0, 5, 2, 1, 3]],
        _ => &[
            [3, 4, 1, 0, 5, 2, 6],
            [6, 2, 1, 0, 3, 4, 5],
            [2, 6, 0, 4, 3, 1, 5],
            [1, 5, 3, 2, 0, 4, 6],
            [2, 5, 0, 6, 4, 3, 1],
        ],
    }
}

fn transform(state: &mut [u32; 8], block: &[u8], passes: usize) {
    let mut x = [0u32; 32];
    for (word, bytes) in x.iter_mut().zip(block.chunks(4)) {
        *word = u32::from_le_bytes(bytes.try_into().unwrap_or_default());
    }
    let mut e = *state;
    for (pass, order) in permutations(passes).iter().enumerate() {
        for i in 0..32 {
            // Position of state word number `k` in this step.
            let at = |k: usize| (k + 8 - i % 8) % 8;
            let inputs = order.map(|k| e[at(k)]);
            e[at(7)] = boolean(pass, inputs)
                .rotate_right(7)
                .wrapping_add(e[at(7)].rotate_right(11))
                .wrapping_add(x[ORDER[pass][i]])
                .wrapping_add(CONSTANTS[pass][i]);
        }
    }
    for (word, new) in state.iter_mut().zip(e) {
        *word = word.wrapping_add(new);
    }
}

/// Folds the 256 bit state down to `bits`.
fn fold(s: &mut [u32; 8], bits: u32) {
    let [_, _, _, _, s4, s5, s6, s7] = *s;
    let add = |word: &mut u32, value: u32| *word = word.wrapping_add(value);
    match bits {
        128 => {
            add(&mut s[3], (s7 & 0xFF00_0000) | (s6 & 0x00FF_0000) | (s5 & 0x0000_FF00) | (s4 & 0x0000_00FF));
            add(&mut s[2], (((s7 & 0x00FF_0000) | (s6 & 0x0000_FF00) | (s5 & 0x0000_00FF)) << 8) | ((s4 & 0xFF00_0000) >> 24));
            add(&mut s[1], (((s7 & 0x0000_FF00) | (s6 & 0x0000_00FF)) << 16) | (((s5 & 0xFF00_0000) | (s4 & 0x00FF_0000)) >> 16));
            add(&mut s[0], ((s7 & 0x0000_00FF) << 24) | (((s6 & 0xFF00_0000) | (s5 & 0x00FF_0000) | (s4 & 0x0000_FF00)) >> 8));
        }
        160 => {
            add(&mut s[4], ((s7 & 0xFE00_0000) | (s6 & 0x01F8_0000) | (s5 & 0x0007_F000)) >> 12);
            add(&mut s[3], ((s7 & 0x01F8_0000) | (s6 & 0x0007_F000) | (s5 & 0x0000_0FC0)) >> 6);
            add(&mut s[2], (s7 & 0x0007_F000) | (s6 & 0x0000_0FC0) | (s5 & 0x0000_003F));
            add(&mut s[1], ((s7 & 0x0000_0FC0) | (s6 & 0x0000_003F) | (s5 & 0xFE00_0000)).rotate_right(25));
            add(&mut s[0], ((s7 & 0x0000_003F) | (s6 & 0xFE00_0000) | (s5 & 0x01F8_0000)).rotate_right(19));
        }
        192 => {
            add(&mut s[5], ((s7 & 0xFC00_0000) | (s6 & 0x03E0_0000)) >> 21);
            add(&mut s[4], ((s7 & 0x03E0_0000) | (s6 & 0x001F_0000)) >> 16);
            add(&mut s[3], ((s7 & 0x001F_0000) | (s6 & 0x0000_FC00)) >> 10);
            add(&mut s[2], ((s7 & 0x0000_FC00) | (s6 & 0x0000_03E0)) >> 5);
            add(&mut s[1], (s7 & 0x0000_03E0) | (s6 & 0x0000_001F));
            add(&mut s[0], ((s7 & 0x0000_001F) | (s6 & 0xFC00_0000)).rotate_right(26));
        }
        224 => {
            add(&mut s[6], s7 & 0x0F);
            add(&mut s[5], (s7 >> 4) & 0x1F);
            add(&mut s[4], (s7 >> 9) & 0x0F);
            add(&mut s[3], (s7 >> 13) & 0x1F);
            add(&mut s[2], (s7 >> 18) & 0x0F);
            add(&mut s[1], (s7 >> 22) & 0x1F);
            add(&mut s[0], (s7 >> 27) & 0x1F);
        }
        _ => {}
    }
}

pub fn haval(data: &[u8], passes: usize, bits: u32) -> Vec<u8> {
    // Padding: a one bit, zeros up to 118 of 128 bytes, then the version (1),
    // the passes, the digest length and the message length in bits.
    let mut message = data.to_vec();
    message.push(0x01);
    while message.len() % 128 != 118 {
        message.push(0);
    }
    message.push(1 | ((passes as u8 & 7) << 3) | ((bits as u8 & 3) << 6));
    message.push((bits >> 2) as u8);
    message.extend_from_slice(&(data.len() as u64 * 8).to_le_bytes());

    let mut state = START;
    for block in message.chunks(128) {
        transform(&mut state, block, passes);
    }
    fold(&mut state, bits);
    state.iter().flat_map(|word| word.to_le_bytes()).take(bits as usize / 8).collect()
}
