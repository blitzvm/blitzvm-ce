//! `IntlIterator`: ICU's lists, taken one element at a time.
//!
//! Ported from php-src `ext/intl/common/common_enum.cpp` (PHP 8.6). Licence: Modified BSD License
//! (BSD-3-Clause), The PHP Group and Contributors; see THIRD_PARTY_NOTICES.md.

use super::add_methods;
use super::error::{fail, set_code};
use super::object::{target, wrap, Instance};
use crate::builtin::{Args, Builtin};
use crate::control::Result;
use crate::interp::Interp;
use blitz_intl::calendar::Words;
use blitz_intl::Status;
use blitz_runtime::{Object, Value};
use indexmap::IndexMap;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// What an iterator walks over.
pub(super) trait Source {
    fn advance(&self, interp: &Interp) -> Result<(Option<Value>, Status)>;
    fn reset(&self) -> Status;

    /// The key of the current element, for a source that numbers them itself.
    fn key(&self) -> Option<i64> {
        None
    }
}

impl Source for Words {
    fn advance(&self, _: &Interp) -> Result<(Option<Value>, Status)> {
        let (word, status) = Words::advance(self);
        Ok((word.map(Value::str), status))
    }

    fn reset(&self) -> Status {
        Words::reset(self)
    }
}

struct Cursor {
    source: Box<dyn Source>,
    /// The break iterator an `IntlPartsIterator` walks.
    of: Option<Object>,
    current: RefCell<Option<Value>>,
    index: Cell<i64>,
}

fn make(interp: &Interp, class: &str, source: impl Source + 'static, of: Option<Object>) -> Result<Value> {
    let cursor = Cursor { source: Box::new(source), of, current: RefCell::new(None), index: Cell::new(0) };
    wrap(interp, class, cursor, 0)
}

/// An `IntlIterator` over `source`. It has no element before `rewind`.
pub(super) fn over(interp: &Interp, source: impl Source + 'static) -> Result<Value> {
    make(interp, "IntlIterator", source, None)
}

/// The `IntlPartsIterator` of the break iterator `of`.
pub(super) fn parts(interp: &Interp, source: impl Source + 'static, of: Object) -> Result<Value> {
    make(interp, "IntlPartsIterator", source, Some(of))
}

fn iterator(interp: &Interp, args: &Args) -> Result<Rc<Instance<Cursor>>> {
    Ok(target::<Cursor>(interp, args)?.0)
}

fn step(interp: &Interp, args: &Args, iterator: &Instance<Cursor>) -> Result<()> {
    let (element, status) = iterator.value.source.advance(interp)?;
    set_code(interp, status);
    if status > 0 {
        return fail(interp, args, Some(&iterator.error), status, "Error fetching next iteration element");
    }
    *iterator.value.current.borrow_mut() = element;
    Ok(())
}

fn current(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(iterator(interp, args)?.value.current.borrow().clone().unwrap_or(Value::Null))
}

fn key(interp: &Interp, args: &mut Args) -> Result<Value> {
    let iterator = iterator(interp, args)?;
    Ok(Value::Int(iterator.value.source.key().unwrap_or_else(|| iterator.value.index.get())))
}

fn next(interp: &Interp, args: &mut Args) -> Result<Value> {
    let iterator = iterator(interp, args)?;
    iterator.value.current.take();
    step(interp, args, &iterator)?;
    iterator.value.index.set(iterator.value.index.get() + 1);
    Ok(Value::Null)
}

fn rewind(interp: &Interp, args: &mut Args) -> Result<Value> {
    let iterator = iterator(interp, args)?;
    iterator.value.current.take();
    iterator.value.index.set(0);
    let status = iterator.value.source.reset();
    set_code(interp, status);
    if status > 0 {
        fail(interp, args, Some(&iterator.error), status, "Error resetting enumeration")?;
    } else {
        step(interp, args, &iterator)?;
    }
    Ok(Value::Null)
}

fn valid(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::Bool(iterator(interp, args)?.value.current.borrow().is_some()))
}

fn get_break_iterator(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(iterator(interp, args)?.value.of.clone().map_or(Value::Null, Value::Object))
}

fn get_rule_status(interp: &Interp, args: &mut Args) -> Result<Value> {
    match &iterator(interp, args)?.value.of {
        Some(of) => interp.call_named_method(of, "getRuleStatus", Vec::new()),
        None => Ok(Value::Null),
    }
}

pub(super) fn methods(table: &mut IndexMap<String, Rc<Builtin>>) {
    add_methods(
        table,
        "IntlIterator",
        &[("current", current), ("key", key), ("next", next), ("rewind", rewind), ("valid", valid)],
    );
    add_methods(table, "IntlPartsIterator", &[
        ("getBreakIterator", get_break_iterator),
        ("getRuleStatus", get_rule_status),
    ]);
}
