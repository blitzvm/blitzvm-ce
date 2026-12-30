//! `IntlBreakIterator`, its two subclasses and the iterators over their
//! boundaries.
//!
//! Ported from php-src `ext/intl/breakiterator/*.cpp` (PHP 8.6). Licence: Modified BSD License
//! (BSD-3-Clause), The PHP Group and Contributors; see THIRD_PARTY_NOTICES.md.

use super::error::{check, reset, set_code};
use super::iterator::{self, Source};
use super::object::{self, default_locale, error_code, error_message, target, wrap, Instance};
use super::timezone::{c_string, is_a, text};
use super::{add_methods, argument_value};
use crate::builtin::{Args, Builtin, Handler};
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::breakiter::{Breaker, Kind, Move, RuleError, Unit};
use blitz_intl::{utf16, Status};
use blitz_runtime::{Array, Object, Value};
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;

/// What `next` and its kin answer past the ends.
const DONE: i32 = -1;
/// `IntlPartsIterator::KEY_*`.
const KEY_SEQUENTIAL: i64 = 0;
const KEY_LEFT: i64 = 1;
const KEY_RIGHT: i64 = 2;

type Held = Rc<Instance<RefCell<Breaker>>>;

fn held(object: &Object) -> Option<Held> {
    object.internal::<Instance<RefCell<Breaker>>>()
}

fn class_of(breaker: &Breaker) -> &'static str {
    match breaker.kind() {
        Kind::RuleBased => "IntlRuleBasedBreakIterator",
        Kind::CodePoints => "IntlCodePointBreakIterator",
        Kind::Other => "IntlBreakIterator",
    }
}

fn make(interp: &Interp, breaker: Breaker) -> Result<Value> {
    wrap(interp, class_of(&breaker), RefCell::new(breaker), 0)
}

fn breaker(interp: &Interp, args: &Args) -> Result<Held> {
    if args.this.as_ref().is_some_and(|object| held(object).is_none()) {
        return Err(interp.error("Found unconstructed BreakIterator"));
    }
    Ok(target::<RefCell<Breaker>>(interp, args)?.0)
}

fn int32(interp: &Interp, args: &Args, index: usize) -> Result<i32> {
    i32::try_from(args.int(index)).map_err(|_| {
        let message = format!("must be between {} and {}", i32::MIN, i32::MAX);
        argument_value(interp, args, index, &message)
    })
}

/// Reports a status that is on no object; whether it was fine.
fn global(interp: &Interp, args: &Args, status: Status, message: &str) -> Result<bool> {
    set_code(interp, status);
    if status > 0 {
        super::error::fail(interp, args, None, status, message)?;
    }
    Ok(status <= 0)
}

fn factory(interp: &Interp, args: &Args, unit: Unit) -> Result<Value> {
    reset(interp);
    let locale = match args.non_null(0) {
        Some(_) => c_string(&args.str(0)),
        None => c_string(&default_locale(interp)),
    };
    match Breaker::of_locale(unit, &locale) {
        Ok(breaker) => make(interp, breaker),
        Err(status) => {
            global(interp, args, status, "error creating BreakIterator")?;
            Ok(Value::Null)
        }
    }
}

fn create_code_point_instance(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    match Breaker::code_points() {
        Ok(breaker) => make(interp, breaker),
        Err(status) => {
            global(interp, args, status, "error creating BreakIterator")?;
            Ok(Value::Null)
        }
    }
}

/// `parse error at offset 1, after "x", before or at "y"`
fn parse_error(error: &RuleError) -> String {
    let mut parts = Vec::new();
    if error.line > 0 {
        parts.push(format!("on line {}", error.line));
    }
    if error.offset >= 0 {
        let at = if parts.is_empty() { "at " } else { "" };
        parts.push(format!("{at}offset {}", error.offset));
    }
    for (words, context) in [("after", &error.before), ("before or at", &error.after)] {
        if !context.is_empty() {
            let shown = String::from_utf16(context)
                .unwrap_or_else(|_| "(could not convert parser error pre-context to UTF-8)".to_string());
            parts.push(format!("{words} \"{shown}\""));
        }
    }
    if parts.is_empty() {
        "no parse error".to_string()
    } else {
        format!("parse error {}", parts.join(", "))
    }
}

fn construct_rules(interp: &Interp, args: &mut Args) -> Result<Value> {
    reset(interp);
    let Some(object) = args.this.clone() else { return Ok(Value::Null) };
    if held(&object).is_some() {
        return Err(interp.error("IntlRuleBasedBreakIterator object is already constructed"));
    }
    let thrown = |status: Status, message: String| {
        set_code(interp, status);
        interp.throw_new("IntlException", format!("IntlRuleBasedBreakIterator::__construct(): {message}"))
    };
    let rules = args.str(0);
    let breaker = if args.len() > 1 && args.bool(1) {
        Breaker::of_binary_rules(Rc::new(rules.to_vec()))
            .map_err(|status| thrown(status, "unable to create instance from compiled rules".to_string()))?
    } else {
        let rules = utf16(&rules).map_err(|status| thrown(status, "rules were not a valid UTF-8 string".to_string()))?;
        Breaker::of_rules(&rules).map_err(|error| {
            let message = format!("unable to create RuleBasedBreakIterator from rules ({})", parse_error(&error));
            thrown(error.status, message)
        })?
    };
    object.set_internal(Rc::new(Instance { error: Default::default(), value: RefCell::new(breaker) }));
    Ok(Value::Null)
}

fn get_text(interp: &Interp, args: &mut Args) -> Result<Value> {
    let it = breaker(interp, args)?;
    let text = it.value.borrow().text().map_or(Value::Null, |text| Value::str(text.as_slice()));
    Ok(text)
}

fn set_text(interp: &Interp, args: &mut Args) -> Result<Value> {
    let it = breaker(interp, args)?;
    let answer = it.value.borrow_mut().set_text(args.str(0));
    let (status, message) = match answer {
        Ok(()) => (0, ""),
        Err((false, status)) => (status, "error opening UText"),
        Err((true, status)) => (status, "error calling BreakIterator::setText()"),
    };
    Ok(Value::Bool(check(interp, args, &it.error, status, message)?))
}

fn go(interp: &Interp, args: &mut Args, way: Move) -> Result<Value> {
    let it = breaker(interp, args)?;
    let offset = match way {
        Move::Following | Move::Preceding | Move::By => int32(interp, args, 0)?,
        _ => 0,
    };
    let position = it.value.borrow().go(way, offset);
    Ok(Value::Int(position.into()))
}

fn next(interp: &Interp, args: &mut Args) -> Result<Value> {
    let way = if args.non_null(0).is_some() { Move::By } else { Move::Next };
    go(interp, args, way)
}

fn is_boundary(interp: &Interp, args: &mut Args) -> Result<Value> {
    let it = breaker(interp, args)?;
    let offset = int32(interp, args, 0)?;
    let answer = it.value.borrow().is_boundary(offset);
    Ok(Value::Bool(answer))
}

fn get_locale(interp: &Interp, args: &mut Args) -> Result<Value> {
    let it = breaker(interp, args)?;
    let kind = args.int(0);
    // The actual and the valid locale.
    if !(0..=1).contains(&kind) {
        let message = "must be either Locale::ACTUAL_LOCALE or Locale::VALID_LOCALE";
        return Err(argument_value(interp, args, 0, message));
    }
    let (name, status) = it.value.borrow().locale(kind as i32);
    let fine = check(interp, args, &it.error, status, "Call to ICU method has failed")?;
    Ok(if fine { Value::str(name) } else { Value::Bool(false) })
}

/// The pieces between one boundary and the next.
struct Parts {
    breaker: Held,
    key_type: i64,
    key: Cell<Option<i64>>,
}

impl Source for Parts {
    fn advance(&self, _: &Interp) -> Result<(Option<Value>, Status)> {
        let breaker = self.breaker.value.borrow();
        let start = breaker.go(Move::Current, 0);
        if start == DONE {
            return Ok((None, 0));
        }
        let end = breaker.go(Move::Next, 0);
        if end == DONE {
            return Ok((None, 0));
        }
        match self.key_type {
            KEY_LEFT => self.key.set(Some(start.into())),
            KEY_RIGHT => self.key.set(Some(end.into())),
            _ => {}
        }
        let part = breaker.text().and_then(|text| {
            let range = usize::try_from(start).ok()?..usize::try_from(end).ok()?;
            text.get(range).map(Value::str)
        });
        Ok((part, 0))
    }

    fn reset(&self) -> Status {
        self.breaker.value.borrow().go(Move::First, 0);
        0
    }

    fn key(&self) -> Option<i64> {
        self.key.get()
    }
}

/// The boundaries, which `foreach` walks.
struct Boundaries {
    breaker: Held,
    at_start: Cell<bool>,
}

impl Source for Boundaries {
    fn advance(&self, _: &Interp) -> Result<(Option<Value>, Status)> {
        let way = if self.at_start.replace(false) { Move::First } else { Move::Next };
        let position = self.breaker.value.borrow().go(way, 0);
        Ok(((position != DONE).then(|| Value::Int(position.into())), 0))
    }

    fn reset(&self) -> Status {
        self.at_start.set(true);
        0
    }
}

fn get_parts_iterator(interp: &Interp, args: &mut Args) -> Result<Value> {
    let it = breaker(interp, args)?;
    let key_type = args.int_or(0, KEY_SEQUENTIAL);
    if ![KEY_SEQUENTIAL, KEY_LEFT, KEY_RIGHT].contains(&key_type) {
        let message = "must be one of IntlPartsIterator::KEY_SEQUENTIAL, IntlPartsIterator::KEY_LEFT, or \
                       IntlPartsIterator::KEY_RIGHT";
        return Err(argument_value(interp, args, 0, message));
    }
    let Some(object) = args.this.clone() else { return Ok(Value::Null) };
    iterator::parts(interp, Parts { breaker: it, key_type, key: Cell::new(None) }, object)
}

fn get_iterator(interp: &Interp, args: &mut Args) -> Result<Value> {
    let it = breaker(interp, args)?;
    iterator::over(interp, Boundaries { breaker: it, at_start: Cell::new(true) })
}

fn get_rules(interp: &Interp, args: &mut Args) -> Result<Value> {
    let it = breaker(interp, args)?;
    let rules = it.value.borrow().rules();
    Ok(rules.map_or(Value::Bool(false), |rules| text(&rules)))
}

fn get_rule_status(interp: &Interp, args: &mut Args) -> Result<Value> {
    let it = breaker(interp, args)?;
    let status = it.value.borrow().rule_status();
    Ok(Value::Int(status.into()))
}

fn get_rule_status_vec(interp: &Interp, args: &mut Args) -> Result<Value> {
    let it = breaker(interp, args)?;
    let (values, status) = it.value.borrow().rule_statuses();
    if !check(interp, args, &it.error, status, "failed obtaining the status values")? {
        return Ok(Value::Bool(false));
    }
    Ok(Value::array(Array::from_values(values.into_iter().map(|v| Value::Int(v.into())))))
}

fn get_binary_rules(interp: &Interp, args: &mut Args) -> Result<Value> {
    let it = breaker(interp, args)?;
    let rules = it.value.borrow().binary_rules();
    Ok(rules.map_or(Value::Bool(false), Value::str))
}

fn get_last_code_point(interp: &Interp, args: &mut Args) -> Result<Value> {
    let it = breaker(interp, args)?;
    let code_point = it.value.borrow().last_code_point();
    Ok(Value::Int(code_point.into()))
}

fn clone(interp: &Interp, args: &mut Args) -> Result<Value> {
    object::clone::<RefCell<Breaker>>(interp, args, "BreakIterator", |it| it.borrow().duplicate().map(RefCell::new))
}

/// What `var_dump` shows of a break iterator object.
pub(super) fn debug_info(interp: &Interp, object: &Object) -> Option<Array> {
    let mut shown = Array::new();
    let Some(held) = held(object) else {
        return is_a(interp, object, b"IntlBreakIterator").then(|| {
            shown.set_str("valid", false);
            shown
        });
    };
    let breaker = held.value.borrow();
    shown.set_str("valid", true);
    shown.set_str("text", breaker.text().map_or(Value::Null, |text| Value::str(text.as_slice())));
    shown.set_str("type", Value::str(breaker.type_name()));
    Some(shown)
}

/// Two break iterators are equal when ICU says so.
pub(super) fn order(a: &Object, b: &Object) -> Option<Option<Ordering>> {
    let (a, b) = (held(a)?, held(b)?);
    let equal = Rc::ptr_eq(&a, &b) || *a.value.borrow() == *b.value.borrow();
    Some(Some(if equal { Ordering::Equal } else { Ordering::Greater }))
}

const METHODS: [(&str, Handler); 21] = [
    ("createWordInstance", |i, a| factory(i, a, Unit::Word)),
    ("createLineInstance", |i, a| factory(i, a, Unit::Line)),
    ("createCharacterInstance", |i, a| factory(i, a, Unit::Character)),
    ("createSentenceInstance", |i, a| factory(i, a, Unit::Sentence)),
    ("createTitleInstance", |i, a| factory(i, a, Unit::Title)),
    ("createCodePointInstance", create_code_point_instance),
    ("getText", get_text),
    ("setText", set_text),
    ("first", |i, a| go(i, a, Move::First)),
    ("last", |i, a| go(i, a, Move::Last)),
    ("previous", |i, a| go(i, a, Move::Previous)),
    ("next", next),
    ("current", |i, a| go(i, a, Move::Current)),
    ("following", |i, a| go(i, a, Move::Following)),
    ("preceding", |i, a| go(i, a, Move::Preceding)),
    ("isBoundary", is_boundary),
    ("getLocale", get_locale),
    ("getPartsIterator", get_parts_iterator),
    ("getErrorCode", error_code::<RefCell<Breaker>>),
    ("getErrorMessage", error_message::<RefCell<Breaker>>),
    ("getIterator", get_iterator),
];

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    let class = "IntlBreakIterator";
    add_methods(table, class, &METHODS);
    add_methods(table, class, &[("__clone", clone)]);
    add_methods(table, "IntlRuleBasedBreakIterator", &[
        ("__construct", construct_rules),
        ("getRules", get_rules),
        ("getRuleStatus", get_rule_status),
        ("getRuleStatusVec", get_rule_status_vec),
        ("getBinaryRules", get_binary_rules),
    ]);
    add_methods(table, "IntlCodePointBreakIterator", &[("getLastCodePoint", get_last_code_point)]);
}
