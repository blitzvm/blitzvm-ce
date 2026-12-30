//! PHP's pcre extension, on the PCRE2 library (`blitz-pcre2`).
//!
//! Behaviour follows php-src ext/pcre/php_pcre.c (BSD-3-Clause, Andrei
//! Zmievski).

mod error;
mod groups;
mod matching;
mod pattern;
#[cfg(feature = "zip")]
pub(crate) use pattern::{compile, Search};
mod replace;
mod split;

use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;
use error::PregError;
use pattern::State;

pub fn register(table: &mut Table) {
    matching::register(table);
    replace::register(table);
    split::register(table);
    table.add("preg_quote", preg_quote);
    table.add("preg_last_error", preg_last_error);
    table.add("preg_last_error_msg", preg_last_error_msg);
}

pub(crate) fn clear_last_error(interp: &Interp) {
    interp.state::<State>().last_error.set(PregError::None);
}

fn preg_quote(_interp: &Interp, args: &mut Args) -> Result<Value> {
    let text = args.str(0);
    let delimiter = args.non_null(1).and_then(|_| args.str(1).first().copied());
    let mut out = Vec::with_capacity(text.len());
    for &b in text.iter() {
        if b == 0 {
            out.extend_from_slice(b"\\000");
            continue;
        }
        if b".\\+*?[^]$(){}=!><|:-#".contains(&b) || Some(b) == delimiter {
            out.push(b'\\');
        }
        out.push(b);
    }
    Ok(Value::str(out))
}

fn preg_last_error(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::Int(interp.state::<State>().last_error.get() as i64))
}

fn preg_last_error_msg(interp: &Interp, _args: &mut Args) -> Result<Value> {
    Ok(Value::from(interp.state::<State>().last_error.get().message()))
}
