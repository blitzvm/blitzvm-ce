//! `rand`, `mt_rand`, `mt_srand`, `random_int`, `random_bytes`, `lcg_value`.
//!
//! Ported from php-src `ext/random/random.c` (PHP 8.6).
//! Authors: Rasmus Lerdorf, Zeev Suraski, Pedro Melo, Sterling Hughes, Go Kudo, Sammy Kaye Powers, Tim Düsterhus.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::engine::{system_bytes, system_word, Engine};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
use std::cell::RefCell;
use std::rc::Rc;

const MT_RAND_PHP: i64 = 1;
const MT_RAND_MAX: i64 = 0x7fff_ffff;

pub fn register(table: &mut Table) {
    table.add("mt_srand", mt_srand);
    table.add("srand", mt_srand);
    table.add("mt_rand", mt_rand);
    table.add("rand", rand);
    table.add("mt_getrandmax", getrandmax);
    table.add("getrandmax", getrandmax);
    table.add("random_int", random_int);
    table.add("random_bytes", random_bytes);
    table.add("lcg_value", lcg_value);
}

/// The generators of one run.
#[derive(Default)]
struct RandomState {
    /// Seeded from the system on first use unless the script seeds it.
    mt: RefCell<Option<Rc<Engine>>>,
    lcg: RefCell<Option<(i32, i32)>>,
}

/// Forgets what the script seeded: the next use seeds from the system.
pub(crate) fn unseed(interp: &Interp) {
    let state = interp.state::<RandomState>();
    drop(state.mt.take());
    state.lcg.take();
}

/// The Mt19937 that `mt_rand`, `shuffle` and friends share.
pub fn global_engine(interp: &Interp) -> Result<Rc<Engine>> {
    let state = interp.state::<RandomState>();
    if let Some(engine) = state.mt.borrow().as_ref() {
        return Ok(engine.clone());
    }
    let engine = Rc::new(Engine::mt19937(system_word(interp)? as u32, false));
    *state.mt.borrow_mut() = Some(engine.clone());
    Ok(engine)
}

fn mt_srand(interp: &Interp, args: &mut Args) -> Result<Value> {
    let legacy = args.int_or(1, 0) == MT_RAND_PHP;
    if legacy {
        interp.deprecated("The MT_RAND_PHP variant of Mt19937 is deprecated")?;
    }
    let seed = match args.non_null(0) {
        Some(seed) => blitz_runtime::convert::to_int(&seed) as u32,
        None => system_word(interp)? as u32,
    };
    let old = interp.state::<RandomState>().mt.borrow_mut().replace(Rc::new(Engine::mt19937(seed, legacy)));
    drop(old);
    Ok(Value::Null)
}

/// One word of the shared generator, without its lowest bit.
fn next_number(interp: &Interp) -> Result<i64> {
    let (word, _) = global_engine(interp)?.generate(interp)?;
    Ok((word >> 1) as i64)
}

/// The range of `rand()`, `mt_rand()` and `getInt()` of an Mt19937, which in
/// the legacy mode scales one word instead of picking evenly.
pub fn scaled_range(interp: &Interp, engine: &Engine, min: i64, max: i64) -> Result<i64> {
    if !engine.is_legacy() {
        return engine.range(interp, min, max);
    }
    let (word, _) = engine.generate(interp)?;
    let offset = (max as f64 - min as f64 + 1.0) * ((word >> 1) as f64 / (MT_RAND_MAX as f64 + 1.0));
    Ok((offset as u64 as i64).wrapping_add(min))
}

fn bounded(interp: &Interp, min: i64, max: i64) -> Result<Value> {
    let engine = global_engine(interp)?;
    Ok(Value::Int(scaled_range(interp, &engine, min, max)?))
}

/// Without arguments, a number from 0 to `mt_getrandmax()`; else both bounds
/// are needed.
fn arguments(interp: &Interp, args: &Args) -> Result<Option<(i64, i64)>> {
    match args.len() {
        0 => Ok(None),
        1 => Err(interp.argument_count_error(format!("{}() expects exactly 2 arguments, 1 given", args.function.name))),
        _ => Ok(Some((args.int(0), args.int(1)))),
    }
}

fn mt_rand(interp: &Interp, args: &mut Args) -> Result<Value> {
    match arguments(interp, args)? {
        None => Ok(Value::Int(next_number(interp)?)),
        Some((min, max)) if max < min => Err(interp.value_error(
            "mt_rand(): Argument #2 ($max) must be greater than or equal to argument #1 ($min)",
        )),
        Some((min, max)) => bounded(interp, min, max),
    }
}

/// Like `mt_rand`, but the bounds may come in either order.
fn rand(interp: &Interp, args: &mut Args) -> Result<Value> {
    match arguments(interp, args)? {
        None => Ok(Value::Int(next_number(interp)?)),
        Some((min, max)) => bounded(interp, min.min(max), min.max(max)),
    }
}

fn getrandmax(_interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(MT_RAND_MAX))
}

fn random_int(interp: &Interp, args: &mut Args) -> Result<Value> {
    let (min, max) = (args.int(0), args.int(1));
    if min > max {
        return Err(interp.value_error("random_int(): Argument #1 ($min) must be less than or equal to argument #2 ($max)"));
    }
    if min == max {
        return Ok(Value::Int(min));
    }
    Ok(Value::Int(Engine::Secure.range(interp, min, max)?))
}

fn random_bytes(interp: &Interp, args: &mut Args) -> Result<Value> {
    let length = args.int(0);
    if length < 1 {
        return Err(interp.value_error("random_bytes(): Argument #1 ($length) must be greater than 0"));
    }
    Ok(Value::str(system_bytes(interp, length as usize)?))
}

/// PHP's "combined LCG": two small generators, subtracted.
fn lcg_value(interp: &Interp, _args: &mut Args) -> Result<Value> {
    let state = interp.state::<RandomState>();
    let seeds = *state.lcg.borrow();
    let (mut first, mut second) = match seeds {
        Some(seeds) => seeds,
        None => {
            let seed = system_word(interp)?;
            (seed as u32 as i32, (seed >> 32) as u32 as i32)
        }
    };
    let step = |s: i32, a: i32, b: i32, c: i32, m: i32| {
        let q = s / a;
        let next = b.wrapping_mul(s.wrapping_sub(a.wrapping_mul(q))).wrapping_sub(c.wrapping_mul(q));
        if next < 0 { next.wrapping_add(m) } else { next }
    };
    first = step(first, 53668, 40014, 12211, 2_147_483_563);
    second = step(second, 52774, 40692, 3791, 2_147_483_399);
    *state.lcg.borrow_mut() = Some((first, second));
    let mut z = first.wrapping_sub(second);
    if z < 1 {
        z = z.wrapping_add(2_147_483_562);
    }
    Ok(Value::Float(f64::from(z) * 4.656613e-10))
}
