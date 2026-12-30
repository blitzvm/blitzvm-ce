//! The engines a random number can come from, and the even choice of a number
//! in a range from one of them.
//!
//! Ported from php-src `ext/random/random.c, engine_pcgoneseq128xslrr64.c, engine_xoshiro256starstar.c, engine_secure.c and engine_user.c` (PHP 8.6).
//! Authors: Go Kudo, Tim Düsterhus, Sammy Kaye Powers.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::mt19937::Mt19937;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Object, Value};
use std::cell::{Cell, RefCell};
use std::io::Read;

/// How often a draw is repeated before the engine is taken to be broken.
pub const ATTEMPTS: u32 = 50;

const PCG_MULTIPLIER: u128 = (2_549_297_995_355_413_924 << 64) | 4_865_540_595_714_422_341;
const PCG_INCREMENT: u128 = (6_364_136_223_846_793_005 << 64) | 1_442_695_040_888_963_407;

pub enum Engine {
    Mt19937(RefCell<Box<Mt19937>>),
    Pcg(Cell<u128>),
    Xoshiro(Cell<[u64; 4]>),
    Secure,
    /// A class of the script's own that implements `Random\Engine`.
    User(Object),
}

/// Bytes from the operating system's secure generator.
pub fn system_bytes(interp: &Interp, length: usize) -> Result<Vec<u8>> {
    interp.check_allocation(length)?;
    let mut bytes = vec![0; length];
    match std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut bytes)) {
        Ok(()) => Ok(bytes),
        Err(_) => Err(interp.throw_new("Random\\RandomException", "Cannot retrieve random bytes")),
    }
}

pub fn system_word(interp: &Interp) -> Result<u64> {
    let mut word = [0; 8];
    word.copy_from_slice(&system_bytes(interp, 8)?);
    Ok(u64::from_le_bytes(word))
}

impl Engine {
    pub fn mt19937(seed: u32, legacy: bool) -> Engine {
        Engine::Mt19937(RefCell::new(Box::new(Mt19937::seeded(seed, legacy))))
    }

    pub fn pcg(seed: u128) -> Engine {
        let state = pcg_step(0).wrapping_add(seed);
        Engine::Pcg(Cell::new(pcg_step(state)))
    }

    /// The state a 64 bit seed stands for (splitmix64).
    pub fn xoshiro_words(mut seed: u64) -> [u64; 4] {
        std::array::from_fn(|_| {
            seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut r = seed;
            r = (r ^ (r >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            r = (r ^ (r >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            r ^ (r >> 31)
        })
    }

    /// A copy that goes on from the same state.
    pub fn duplicate(&self) -> Engine {
        match self {
            Engine::Mt19937(mt) => Engine::Mt19937(mt.clone()),
            Engine::Pcg(state) => Engine::Pcg(state.clone()),
            Engine::Xoshiro(state) => Engine::Xoshiro(state.clone()),
            Engine::Secure => Engine::Secure,
            Engine::User(object) => Engine::User(object.clone()),
        }
    }

    /// Whether this is the variant `MT_RAND_PHP`.
    pub fn is_legacy(&self) -> bool {
        matches!(self, Engine::Mt19937(mt) if mt.borrow().legacy)
    }

    /// The next output and how many bytes of it count.
    pub fn generate(&self, interp: &Interp) -> Result<(u64, usize)> {
        Ok(match self {
            Engine::Mt19937(mt) => (u64::from(mt.borrow_mut().next_word()), 4),
            Engine::Pcg(state) => {
                let next = pcg_step(state.get());
                state.set(next);
                let value = (next >> 64) as u64 ^ next as u64;
                (value.rotate_right((next >> 122) as u32), 8)
            }
            Engine::Xoshiro(state) => {
                let mut words = state.get();
                let value = xoshiro_step(&mut words);
                state.set(words);
                (value, 8)
            }
            Engine::Secure => (system_word(interp)?, 8),
            Engine::User(object) => {
                let result = interp.call_named_method(object, "generate", Vec::new())?;
                let text = match result {
                    Value::String(text) => text,
                    _ => Default::default(),
                };
                if text.is_empty() {
                    return Err(interp
                        .throw_new("Random\\BrokenRandomEngineError", "A random engine must return a non-empty string"));
                }
                let size = text.len().min(8);
                let value = text.iter().take(size).rev().fold(0, |value, &byte| (value << 8) | u64::from(byte));
                (value, size)
            }
        })
    }

    /// At least `bytes` bytes of output in one number.
    pub fn draw(&self, interp: &Interp, bytes: usize) -> Result<u64> {
        let mut result = 0;
        let mut total = 0;
        while total < bytes {
            let (value, size) = self.generate(interp)?;
            result |= value << (total * 8);
            total += size;
        }
        Ok(result)
    }

    /// An even choice from `0..=width` using `bytes` bytes per draw, rejecting
    /// the top values that would make some results more likely than others.
    fn below(&self, interp: &Interp, width: u64, bytes: usize) -> Result<u64> {
        let all = u64::MAX >> (64 - bytes * 8);
        let mut result = self.draw(interp, bytes)? & all;
        if width == all {
            return Ok(result);
        }
        let choices = width + 1;
        if choices.is_power_of_two() {
            return Ok(result & (choices - 1));
        }
        let limit = all - (all % choices) - 1;
        let mut attempts = 0;
        while result > limit {
            attempts += 1;
            if attempts > ATTEMPTS {
                return Err(broken(interp));
            }
            result = self.draw(interp, bytes)? & all;
        }
        Ok(result % choices)
    }

    /// An even choice from `0..=width` with 64 bit draws.
    pub fn below64(&self, interp: &Interp, width: u64) -> Result<u64> {
        self.below(interp, width, 8)
    }

    /// An even choice from `min..=max`: narrow ranges take 32 bit draws, but
    /// the secure engine always takes 64.
    pub fn range(&self, interp: &Interp, min: i64, max: i64) -> Result<i64> {
        let width = (max as u64).wrapping_sub(min as u64);
        let bytes = if matches!(self, Engine::Secure) || width > u64::from(u32::MAX) { 8 } else { 4 };
        Ok((self.below(interp, width, bytes)? as i64).wrapping_add(min))
    }

    /// `PcgOneseq128XslRr64::jump()`: as if `advance` numbers had been drawn.
    pub fn advance(&self, mut advance: u64) {
        let Engine::Pcg(state) = self else { return };
        let (mut multiplier, mut plus) = (PCG_MULTIPLIER, PCG_INCREMENT);
        let (mut total_multiplier, mut total_plus) = (1u128, 0u128);
        while advance > 0 {
            if advance & 1 != 0 {
                total_multiplier = total_multiplier.wrapping_mul(multiplier);
                total_plus = total_plus.wrapping_mul(multiplier).wrapping_add(plus);
            }
            plus = multiplier.wrapping_add(1).wrapping_mul(plus);
            multiplier = multiplier.wrapping_mul(multiplier);
            advance /= 2;
        }
        state.set(total_multiplier.wrapping_mul(state.get()).wrapping_add(total_plus));
    }

    /// `Xoshiro256StarStar::jump()` and `jumpLong()`.
    pub fn jump(&self, long: bool) {
        const SHORT: [u64; 4] = [0x180e_c6d3_3cfd_0aba, 0xd5a6_1266_f0c9_392c, 0xa958_2618_e03f_c9aa, 0x39ab_dc45_29b1_661c];
        const LONG: [u64; 4] = [0x76e1_5d3e_fefd_cbbf, 0xc500_4e44_1c52_2fb3, 0x7771_0069_854e_e241, 0x3910_9bb0_2acb_e635];
        let Engine::Xoshiro(state) = self else { return };
        let mut words = state.get();
        let mut jumped = [0; 4];
        for part in if long { LONG } else { SHORT } {
            for bit in 0..64 {
                if part & (1 << bit) != 0 {
                    for (into, word) in jumped.iter_mut().zip(words) {
                        *into ^= word;
                    }
                }
                xoshiro_step(&mut words);
            }
        }
        state.set(jumped);
    }
}

pub fn broken(interp: &Interp) -> crate::control::Unwind {
    interp.throw_new(
        "Random\\BrokenRandomEngineError",
        format!("Failed to generate an acceptable random number in {ATTEMPTS} attempts"),
    )
}

fn pcg_step(state: u128) -> u128 {
    state.wrapping_mul(PCG_MULTIPLIER).wrapping_add(PCG_INCREMENT)
}

fn xoshiro_step(s: &mut [u64; 4]) -> u64 {
    let result = s[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
    let t = s[1] << 17;
    s[2] ^= s[0];
    s[3] ^= s[1];
    s[1] ^= s[2];
    s[0] ^= s[3];
    s[2] ^= t;
    s[3] = s[3].rotate_left(45);
    result
}
