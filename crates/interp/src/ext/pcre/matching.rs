//! `preg_match` and `preg_match_all`.
//!
//! Follows `ext/pcre/php_pcre.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::groups::{group_value, match_array};
use super::pattern::{self, Search};
use super::{PregError, State};
use crate::builtin::{Args, Table};
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Value};

const PATTERN_ORDER: i64 = 1;
const SET_ORDER: i64 = 2;

pub fn register(table: &mut Table) {
    table.add("preg_match", preg_match);
    table.add("preg_match_all", preg_match_all);
}

fn preg_match(interp: &Interp, args: &mut Args) -> Result<Value> {
    run(interp, args, false)
}

fn preg_match_all(interp: &Interp, args: &mut Args) -> Result<Value> {
    run(interp, args, true)
}

fn store(args: &mut Args, value: Array) {
    if args.len() > 2 {
        let old = args.cell(2).replace(Value::array(value));
        drop(old);
    }
}

/// What the matches are collected in.
enum Collected {
    /// `preg_match`: the groups of the one match.
    One(Array),
    /// PREG_SET_ORDER: an array of groups for each match.
    Sets(Array),
    /// PREG_PATTERN_ORDER: for each group its value in every match, and the
    /// (*MARK) names by match.
    Groups(Vec<Array>, Array),
}

fn run(interp: &Interp, args: &mut Args, global: bool) -> Result<Value> {
    let function = args.function.name.clone();
    let source = args.str(0);
    let subject = args.str(1);
    let flags = args.int_or(3, 0);
    let offset = args.int_or(4, 0);
    let Some(compiled) = pattern::compile(interp, &function, &source)? else {
        return Ok(Value::Bool(false));
    };
    if offset == i64::MIN {
        return Err(interp.value_error(format!("{function}(): Argument #5 ($offset) must be greater than {}", i64::MIN)));
    }
    store(args, Array::new());

    let mut order = if global { PATTERN_ORDER } else { 0 };
    if flags & 0xff != 0 {
        order = flags & 0xff;
        if !global || !(PATTERN_ORDER..=SET_ORDER).contains(&order) {
            return Err(interp.value_error(format!("{function}(): Argument #4 ($flags) must be a PREG_* constant")));
        }
    }
    let start = if offset < 0 {
        subject.len().saturating_sub(offset.unsigned_abs() as usize)
    } else {
        offset as usize
    };
    let state = interp.state::<State>();
    if start > subject.len() {
        state.last_error.set(PregError::Internal);
        return Ok(Value::Bool(false));
    }
    state.last_error.set(PregError::None);

    let groups = compiled.groups();
    let mut collected = match order {
        PATTERN_ORDER => Collected::Groups(vec![Array::new(); groups], Array::new()),
        SET_ORDER => Collected::Sets(Array::new()),
        _ => Collected::One(Array::new()),
    };
    let mut search = Search::new(compiled.clone(), &subject, start);
    let known = compiled.utf && state.known_valid(&subject, start);
    if known {
        search.skip_utf_check();
    }
    let mut matched = 0;
    let mut error = None;
    loop {
        let count = match search.next(interp) {
            Ok(Some(count)) => count,
            Ok(None) => break,
            Err(e) => {
                error = Some(e);
                break;
            }
        };
        matched += 1;
        if args.len() > 2 {
            // \K in a lookaround can end a match before it starts.
            let (match_start, match_end) = search.pair(0);
            if match_end < match_start {
                interp.warning(format!("{function}(): Get subpatterns list failed"))?;
                return Ok(Value::Bool(false));
            }
            match &mut collected {
                Collected::One(array) => *array = match_array(&search, count, flags),
                Collected::Sets(sets) => {
                    sets.push(Value::array(match_array(&search, count, flags)));
                }
                Collected::Groups(columns, marks) => {
                    for (index, column) in columns.iter_mut().enumerate() {
                        let range = if index < count { search.range(index) } else { None };
                        column.push(group_value(&subject, range, flags));
                    }
                    if let Some(mark) = search.mark() {
                        marks.set((matched - 1).into(), Value::str(mark));
                    }
                }
            }
        }
        if !global {
            break;
        }
    }

    let result = match collected {
        Collected::One(array) | Collected::Sets(array) => array,
        Collected::Groups(columns, marks) => {
            let mut array = Array::new();
            for (name, column) in compiled.names.iter().zip(columns) {
                let column = Value::array(column);
                if let Some(name) = name {
                    array.set(blitz_runtime::Key::Str(name.clone()), column.clone());
                }
                array.push(column);
            }
            if !marks.is_empty() {
                array.set_str("MARK", Value::array(marks));
            }
            array
        }
    };
    store(args, result);
    // A search from the start has checked the whole subject.
    if compiled.utf && start == 0 && error.is_none() {
        state.remember_valid(&subject);
    }
    if let Some(error) = error {
        state.last_error.set(error);
        return Ok(Value::Bool(false));
    }
    Ok(Value::Int(matched))
}
