//! The 256 bit Snefru hash.
//!
//! Translated from php-src 8.6 ext/hash/hash_snefru.c
//! (Copyright The PHP Group and Contributors; authors Michael Wallner and Sara Golemon),
//! Modified BSD License (BSD-3-Clause).

use super::snefru_tables::SBOXES;

fn mix(state: &mut [u32; 16]) {
    const SHIFTS: [u32; 4] = [16, 8, 16, 24];
    let mut b = *state;
    for index in 0..8 {
        for shift in SHIFTS {
            for i in 0..16 {
                // Each word's low byte changes its two neighbours; the table
                // alternates every two words.
                let entry = SBOXES[2 * index + (i / 2) % 2][(b[i] & 0xFF) as usize];
                b[(i + 15) % 16] ^= entry;
                b[(i + 1) % 16] ^= entry;
            }
            for word in &mut b {
                *word = word.rotate_right(shift);
            }
        }
    }
    for i in 0..8 {
        state[i] ^= b[15 - i];
    }
}

pub fn snefru(data: &[u8]) -> Vec<u8> {
    // The first half of the state is the hash so far, the second the block.
    let mut state = [0u32; 16];
    for chunk in data.chunks(32) {
        let mut block = [0u8; 32];
        block[..chunk.len()].copy_from_slice(chunk);
        for (i, bytes) in block.chunks(4).enumerate() {
            state[8 + i] = u32::from_be_bytes(bytes.try_into().unwrap_or_default());
        }
        mix(&mut state);
        state[8..].fill(0);
    }
    let bits = data.len() as u64 * 8;
    state[14] = (bits >> 32) as u32;
    state[15] = bits as u32;
    mix(&mut state);
    state[..8].iter().flat_map(|word| word.to_be_bytes()).collect()
}
