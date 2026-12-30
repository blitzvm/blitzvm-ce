//! Trimming, padding, wrapping and chunking.
//!
//! Follows `ext/standard/string.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::common::char_mask;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

mod wrap;

pub fn register(table: &mut Table) {
    table.add("trim", trim);
    table.add("ltrim", ltrim);
    table.add("rtrim", rtrim);
    table.alias("chop", "rtrim");
    table.add("str_pad", str_pad);
    wrap::register(table);
}

fn trim_sides(interp: &Interp, args: &Args, function: &str, left: bool, right: bool) -> Result<Value> {
    let text = args.str(0);
    // The default set includes NUL and, since PHP 8.6, the form feed.
    let mask = if args.len() > 1 {
        char_mask(interp, function, &args.str(1))?
    } else {
        let mut mask = [false; 256];
        for &byte in b" \n\r\t\x0b\x0c\0" {
            mask[byte as usize] = true;
        }
        mask
    };
    let mut kept = &text[..];
    if left {
        while let Some((&first, rest)) = kept.split_first()
            && mask[first as usize]
        {
            kept = rest;
        }
    }
    if right {
        while let Some((&last, rest)) = kept.split_last()
            && mask[last as usize]
        {
            kept = rest;
        }
    }
    Ok(Value::str(kept))
}

fn trim(interp: &Interp, args: &mut Args) -> Result<Value> {
    trim_sides(interp, args, "trim", true, true)
}

fn ltrim(interp: &Interp, args: &mut Args) -> Result<Value> {
    trim_sides(interp, args, "ltrim", true, false)
}

fn rtrim(interp: &Interp, args: &mut Args) -> Result<Value> {
    trim_sides(interp, args, "rtrim", false, true)
}

const PAD_LEFT: i64 = 0;
const PAD_BOTH: i64 = 2;

fn str_pad(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let length = args.int(1);
    let pad = if args.len() > 2 { args.str(2).to_vec() } else { b" ".to_vec() };
    let side = if args.len() > 3 { args.int(3) } else { 1 };
    if length < 0 || length as u64 <= text.len() as u64 {
        return Ok(Value::String(text));
    }
    if pad.is_empty() {
        return Err(interp.value_error("str_pad(): Argument #3 ($pad_string) must not be empty"));
    }
    if !(PAD_LEFT..=PAD_BOTH).contains(&side) {
        return Err(interp.value_error(
            "str_pad(): Argument #4 ($pad_type) must be STR_PAD_LEFT, STR_PAD_RIGHT, or STR_PAD_BOTH",
        ));
    }
    interp.check_allocation(length as usize)?;
    let total = length as usize - text.len();
    let left = match side {
        PAD_LEFT => total,
        PAD_BOTH => total / 2,
        _ => 0,
    };
    // Each side starts the pad string from its beginning.
    let fill = |count: usize| pad.iter().copied().cycle().take(count).collect::<Vec<u8>>();
    Ok(Value::str([fill(left), text.to_vec(), fill(total - left)].concat()))
}
