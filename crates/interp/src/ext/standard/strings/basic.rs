//! Length, comparison, case, characters, repetition and other small
//! functions.
//!
//! Follows `ext/standard/string.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

mod compare;
mod escape;
mod hebrew;
pub(crate) mod locale;
mod natural;
pub mod tags;
mod words;

use crate::ext::random::functions::global_engine;
use crate::ext::random::sampling;
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

pub fn register(table: &mut Table) {
    table.add("strlen", strlen);
    table.add("strtolower", strtolower);
    table.add("strtoupper", strtoupper);
    table.add("ucfirst", ucfirst);
    table.add("lcfirst", lcfirst);
    table.add("ord", ord);
    table.add("chr", chr);
    table.add("strrev", strrev);
    table.add("str_repeat", str_repeat);
    table.add("str_rot13", str_rot13);
    table.add("str_shuffle", str_shuffle);
    table.add("str_increment", str_increment);
    table.add("str_decrement", str_decrement);
    compare::register(table);
    escape::register(table);
    hebrew::register(table);
    locale::register(table);
    natural::register(table);
    tags::register(table);
    words::register(table);
}

fn strlen(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Int(args.str(0).len() as i64))
}

/// Case conversion changes ASCII letters only, whatever the locale.
fn strtolower(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(args.str(0).to_ascii_lowercase()))
}

fn strtoupper(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(args.str(0).to_ascii_uppercase()))
}

fn ucfirst(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut text = args.str(0).to_vec();
    if let Some(first) = text.first_mut() {
        first.make_ascii_uppercase();
    }
    Ok(Value::str(text))
}

fn lcfirst(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut text = args.str(0).to_vec();
    if let Some(first) = text.first_mut() {
        first.make_ascii_lowercase();
    }
    Ok(Value::str(text))
}

fn ord(interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    if text.is_empty() {
        interp.deprecated("ord(): Providing an empty string is deprecated")?;
    } else if text.len() > 1 {
        interp.deprecated("ord(): Providing a string that is not one byte long is deprecated. Use ord($str[0]) instead")?;
    }
    Ok(Value::Int(text.first().copied().unwrap_or(0).into()))
}

fn chr(interp: &Interp, args: &mut Args) -> Result<Value> {
    let number = args.int(0);
    if !(0..=255).contains(&number) {
        interp.deprecated(
            "chr(): Providing a value not in-between 0 and 255 is deprecated, this is because a byte value \
             must be in the [0, 255] interval. The value used will be constrained using % 256",
        )?;
    }
    Ok(Value::str(vec![number as u8]))
}

fn strrev(_interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(args.str(0).iter().rev().copied().collect::<Vec<_>>()))
}

fn str_repeat(interp: &Interp, args: &mut Args) -> Result<Value> {
    let times = args.int(1);
    if times < 0 {
        return Err(interp.value_error("str_repeat(): Argument #2 ($times) must be greater than or equal to 0"));
    }
    let text = args.str(0);
    if text.is_empty() {
        return Ok(Value::from(""));
    }
    interp.check_allocation(text.len().saturating_mul(times as usize))?;
    Ok(Value::str(text.repeat(times as usize)))
}

fn str_rot13(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let rotate = |b: u8| match b {
        b'a'..=b'z' => (b - b'a' + 13) % 26 + b'a',
        b'A'..=b'Z' => (b - b'A' + 13) % 26 + b'A',
        other => other,
    };
    Ok(Value::str(args.str(0).iter().map(|&b| rotate(b)).collect::<Vec<_>>()))
}

fn str_shuffle(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut text = args.str(0).to_vec();
    sampling::shuffle(interp, &*global_engine(interp)?, &mut text)?;
    Ok(Value::str(text))
}

fn check_alphanumeric(interp: &Interp, function: &str, text: &[u8]) -> Result<()> {
    if text.is_empty() {
        return Err(interp.value_error(format!("{function}(): Argument #1 ($string) must not be empty")));
    }
    if !text.iter().all(u8::is_ascii_alphanumeric) {
        return Err(interp.value_error(format!(
            "{function}(): Argument #1 ($string) must be composed only of alphanumeric ASCII characters"
        )));
    }
    Ok(())
}

/// Perl-style increment: "Az" becomes "Ba", "zz" becomes "aaa".
fn str_increment(interp: &Interp, args: &mut Args) -> Result<Value> {
    let mut text = args.str(0).to_vec();
    check_alphanumeric(interp, "str_increment", &text)?;
    for position in (0..text.len()).rev() {
        match text[position] {
            b'z' => text[position] = b'a',
            b'Z' => text[position] = b'A',
            b'9' => text[position] = b'0',
            _ => {
                text[position] += 1;
                return Ok(Value::str(text));
            }
        }
    }
    let lead = if text[0] == b'0' { b'1' } else { text[0] };
    text.insert(0, lead);
    Ok(Value::str(text))
}

fn str_decrement(interp: &Interp, args: &mut Args) -> Result<Value> {
    let original = args.str(0);
    check_alphanumeric(interp, "str_decrement", &original)?;
    let out_of_range = || {
        let mut message = b"str_decrement(): Argument #1 ($string) \"".to_vec();
        message.extend_from_slice(&original);
        message.extend_from_slice(b"\" is out of decrement range");
        interp.value_error(message)
    };
    if original[0] == b'0' {
        return Err(out_of_range());
    }
    let mut text = original.to_vec();
    let mut borrow = false;
    for position in (0..text.len()).rev() {
        borrow = true;
        match text[position] {
            b'a' => text[position] = b'z',
            b'A' => text[position] = b'Z',
            b'0' => text[position] = b'9',
            _ => {
                text[position] -= 1;
                borrow = false;
                break;
            }
        }
    }
    if borrow || (text[0] == b'0' && text.len() > 1) {
        if text.len() == 1 {
            return Err(out_of_range());
        }
        text.remove(0);
    }
    Ok(Value::str(text))
}
