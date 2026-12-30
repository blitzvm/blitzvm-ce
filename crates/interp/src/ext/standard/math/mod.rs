//! The math functions of the "standard" extension, split by topic.

mod base;
mod basic;
mod minmax;
mod round;
mod sum;

use crate::builtin::Table;

pub fn register(table: &mut Table) {
    base::register(table);
    basic::register(table);
    minmax::register(table);
    round::register(table);
    sum::register(table);
}

/// The parts written in PHP.
pub fn prelude() -> &'static str {
    include_str!("rounding_mode.php")
}
