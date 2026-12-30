//! The Mersenne Twister behind `mt_rand()`, with PHP's exact sequences.
//!
//! Ported from php-src `ext/random/engine_mt19937.c` and `random.c` (PHP 8.6).
//! Authors: Rasmus Lerdorf, Zeev Suraski, Pedro Melo, Sterling Hughes, Go Kudo,
//! Sammy Kaye Powers, Tim Düsterhus; based on code from Richard J. Wagner,
//! Makoto Matsumoto, Takuji Nishimura and Shawn Cokus.
//! Licence: Modified BSD License (BSD-3-Clause); the Mersenne Twister part is
//! Copyright (C) 1997 - 2002, Makoto Matsumoto and Takuji Nishimura,
//! Copyright (C) 2000 - 2003, Richard J. Wagner, under its own BSD licence.
//! See THIRD_PARTY_NOTICES.md.

/// The length of the state.
const N: usize = 624;
const M: usize = 397;

#[derive(Clone)]
pub struct Mt19937 {
    pub state: [u32; N],
    /// How many words of the state have been used.
    pub count: usize,
    /// `MT_RAND_PHP`: the variant of old PHP versions.
    pub legacy: bool,
}

impl Mt19937 {
    pub fn seeded(seed: u32, legacy: bool) -> Mt19937 {
        let mut state = [0u32; N];
        state[0] = seed;
        for i in 1..N {
            let previous = state[i - 1];
            state[i] = 1_812_433_253u32.wrapping_mul(previous ^ (previous >> 30)).wrapping_add(i as u32);
        }
        let mut engine = Mt19937 { state, count: N, legacy };
        engine.reload();
        engine
    }

    /// Makes the next `N` words.
    fn reload(&mut self) {
        for i in 0..N {
            let u = self.state[i];
            let v = self.state[(i + 1) % N];
            let mixed = (u & 0x8000_0000) | (v & 0x7fff_ffff);
            // The legacy variant looks at the wrong word's low bit.
            let low = if self.legacy { u & 1 } else { v & 1 };
            self.state[i] = self.state[(i + M) % N] ^ (mixed >> 1) ^ (low * 0x9908_b0df);
        }
        self.count = 0;
    }

    pub fn next_word(&mut self) -> u32 {
        if self.count >= N {
            self.reload();
        }
        let mut s = self.state[self.count];
        self.count += 1;
        s ^= s >> 11;
        s ^= (s << 7) & 0x9d2c_5680;
        s ^= (s << 15) & 0xefc6_0000;
        s ^ (s >> 18)
    }

}

pub const STATE_WORDS: usize = N;
