//! Floats spread evenly over an interval: the γ-section algorithm of Frédéric
//! Goualard, "Drawing Random Floating-Point Numbers from an Interval".
//!
//! Ported from php-src `ext/random/gammasection.c` (PHP 8.6).
//! Authors: Tim Düsterhus, after code by Frédéric Goualard.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::engine::Engine;
use crate::control::Result;
use crate::interp::Interp;

/// Which ends of the interval can be drawn.
#[derive(Clone, Copy, PartialEq)]
pub enum Bounds {
    ClosedOpen,
    ClosedClosed,
    OpenClosed,
    OpenOpen,
}

/// The distance between the floats of the interval, at its wider end.
fn gamma_max(x: f64, y: f64) -> f64 {
    if x.abs() > y.abs() {
        x.next_up().min(f64::MAX) - x
    } else {
        y - y.next_down().max(f64::MIN)
    }
}

/// How many steps of `g` there are from `a` to `b`, rounded up.
fn steps(a: f64, b: f64, g: f64) -> u64 {
    let s = b / g - a / g;
    let e = if a.abs() <= b.abs() { -a / g - (s - b / g) } else { b / g - (s + a / g) };
    let whole = s.ceil();
    if s != whole { whole as u64 } else { whole as u64 + u64::from(e > 0.0) }
}

/// `end - k * g` or `end + k * g`, without losing bits of a large `k`.
fn step_from(end: f64, k: u64, g: f64) -> f64 {
    let (high, low) = ((k >> 2) as f64, (k & 3) as f64);
    4.0 * (end * 0.25 + high * g) + low * g
}

/// A number of the interval; NaN when an open one holds no float.
pub fn draw(interp: &Interp, engine: &Engine, min: f64, max: f64, bounds: Bounds) -> Result<f64> {
    let g = gamma_max(min, max);
    let hi = steps(min, max, g);
    let from_max = min.abs() <= max.abs();
    Ok(match bounds {
        Bounds::ClosedOpen => {
            if hi < 1 {
                return Ok(f64::NAN);
            }
            let k = 1 + engine.below64(interp, hi - 1)?;
            match from_max {
                true if k == hi => min,
                true => step_from(max, k, -g),
                false => step_from(min, k - 1, g),
            }
        }
        Bounds::ClosedClosed => {
            let k = engine.below64(interp, hi)?;
            match from_max {
                true if k == hi => min,
                true => step_from(max, k, -g),
                false if k == hi => max,
                false => step_from(min, k, g),
            }
        }
        Bounds::OpenClosed => {
            if hi < 1 {
                return Ok(f64::NAN);
            }
            let k = engine.below64(interp, hi - 1)?;
            match from_max {
                true => step_from(max, k, -g),
                false if k == hi - 1 => max,
                false => step_from(min, k + 1, g),
            }
        }
        Bounds::OpenOpen => {
            if hi < 2 {
                return Ok(f64::NAN);
            }
            let k = 1 + engine.below64(interp, hi - 2)?;
            match from_max {
                true => step_from(max, k, -g),
                false => step_from(min, k, g),
            }
        }
    })
}
