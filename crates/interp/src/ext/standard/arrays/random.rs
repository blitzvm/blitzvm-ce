//! `shuffle()` and `array_rand()`, which draw from the same Mt19937 as `mt_rand()`.
//!
//! Ported from php-src `ext/standard/array.c and ext/random/random.c` (PHP 8.6).
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene, Sammy Kaye Powers, Go Kudo, Tim Düsterhus.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::{array_variable, assign, take_entries};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::ext::random::functions::global_engine;
use crate::ext::random::sampling;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

pub fn register(table: &mut Table) {
    table.add("shuffle", shuffle);
    table.add("array_rand", array_rand);
}

/// The result is a list.
fn shuffle(interp: &Interp, args: &mut Args) -> Result<Value> {
    let cell = array_variable(interp, args, 0)?;
    let mut slots: Vec<_> = take_entries(&cell).into_iter().map(|(_, slot)| slot).collect();
    sampling::shuffle(interp, &*global_engine(interp)?, &mut slots)?;
    let mut shuffled = Array::new();
    for slot in slots {
        shuffled.push_slot(slot);
    }
    assign(&cell, shuffled);
    Ok(Value::Bool(true))
}

/// One random key, or a list of several different ones in array order.
fn array_rand(interp: &Interp, args: &mut Args) -> Result<Value> {
    let array = args.array(0);
    let wanted = args.int_or(1, 1);
    sampling::pick_keys(interp, &*global_engine(interp)?, &array, wanted, "array_rand")
}
