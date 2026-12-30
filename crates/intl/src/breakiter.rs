//! `icu::BreakIterator`, through `breakiterator.cpp`. The methods of rule
//! based iterators and of the one over code points answer nothing on the
//! others.

use crate::{ffi, with_status, Status, ZERO_ERROR};
use std::ffi::{c_char, c_int, c_void, CStr};
use std::rc::Rc;

type P = *mut c_void;

#[rustfmt::skip]
unsafe extern "C" {
    fn blitz_brk_create(kind: i32, locale: *const c_char, status: *mut c_int) -> P;
    fn blitz_brk_code_points() -> P;
    fn blitz_brk_of_rules(rules: *const u16, length: i32, error: *mut ffi::ParseError, status: *mut c_int) -> P;
    fn blitz_brk_of_binary(rules: *const u8, length: u32, status: *mut c_int) -> P;
    fn blitz_brk_clone(iterator: P) -> P;
    fn blitz_brk_delete(iterator: P);
    fn blitz_brk_equals(a: P, b: P) -> bool;
    fn blitz_brk_set_text(iterator: P, text: *const u8, length: i64, status: *mut c_int) -> bool;
    fn blitz_brk_move(iterator: P, way: i32, offset: i32) -> i32;
    fn blitz_brk_is_boundary(iterator: P, offset: i32) -> bool;
    fn blitz_brk_locale(iterator: P, kind: i32, buffer: *mut u8, capacity: i32, status: *mut c_int) -> i32;
    fn blitz_brk_class(iterator: P) -> i32;
    fn blitz_brk_type_name(iterator: P) -> *const c_char;
    fn blitz_brk_rules(iterator: P, buffer: *mut u16, capacity: i32) -> i32;
    fn blitz_brk_rule_status(iterator: P) -> i32;
    fn blitz_brk_rule_statuses(iterator: P, values: *mut i32, capacity: i32, status: *mut c_int) -> i32;
    fn blitz_brk_binary_rules(iterator: P, length: *mut u32) -> *const u8;
    fn blitz_brk_last_code_point(iterator: P) -> i32;
}

/// What the factories make, in ICU's order of their names.
#[derive(Clone, Copy)]
pub enum Unit {
    Word = 0,
    Line = 1,
    Character = 2,
    Sentence = 3,
    Title = 4,
}

#[derive(Clone, Copy)]
pub enum Move {
    First = 0,
    Last = 1,
    Next = 2,
    Previous = 3,
    /// By a number of boundaries.
    By = 4,
    Following = 5,
    Preceding = 6,
    Current = 7,
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Other,
    RuleBased,
    CodePoints,
}

/// Where rules went wrong. A line or an offset below zero is unknown.
pub struct RuleError {
    pub status: Status,
    pub line: i32,
    pub offset: i32,
    pub before: Vec<u16>,
    pub after: Vec<u16>,
}

/// An iterator with what it reads: the text and the compiled rules stay as long
/// as it does.
pub struct Breaker {
    iterator: P,
    text: Option<Rc<Vec<u8>>>,
    compiled: Option<Rc<Vec<u8>>>,
}

impl Drop for Breaker {
    fn drop(&mut self) {
        // SAFETY: owned by this value alone, and dropped before what it reads.
        unsafe { blitz_brk_delete(self.iterator) };
    }
}

fn made((iterator, status): (P, Status), compiled: Option<Rc<Vec<u8>>>) -> Result<Breaker, Status> {
    // One made in spite of a failure is deleted.
    let breaker = (!iterator.is_null()).then(|| Breaker { iterator, text: None, compiled });
    breaker.filter(|_| status <= ZERO_ERROR).ok_or(status)
}

// SAFETY of the methods: a live iterator, and lengths and capacities that are
// those of the buffers.
impl Breaker {
    pub fn of_locale(unit: Unit, locale: &CStr) -> Result<Breaker, Status> {
        made(with_status(|status| unsafe { blitz_brk_create(unit as i32, locale.as_ptr(), status) }), None)
    }

    pub fn code_points() -> Result<Breaker, Status> {
        made((unsafe { blitz_brk_code_points() }, ZERO_ERROR), None)
    }

    pub fn of_rules(rules: &[u16]) -> Result<Breaker, RuleError> {
        let mut error = ffi::ParseError { line: 0, offset: 0, pre_context: [0; 16], post_context: [0; 16] };
        let length = rules.len() as i32;
        let answer = with_status(|status| unsafe { blitz_brk_of_rules(rules.as_ptr(), length, &mut error, status) });
        made(answer, None).map_err(|status| {
            let context = |units: &[u16; 16]| units.iter().copied().take_while(|&u| u != 0).collect();
            let (before, after) = (context(&error.pre_context), context(&error.post_context));
            RuleError { status, line: error.line, offset: error.offset, before, after }
        })
    }

    pub fn of_binary_rules(rules: Rc<Vec<u8>>) -> Result<Breaker, Status> {
        let length = u32::try_from(rules.len()).map_err(|_| crate::ILLEGAL_ARGUMENT_ERROR)?;
        let answer = with_status(|status| unsafe { blitz_brk_of_binary(rules.as_ptr(), length, status) });
        made(answer, Some(rules))
    }

    pub fn duplicate(&self) -> Option<Breaker> {
        // The copy reads the same text and rules.
        let iterator = unsafe { blitz_brk_clone(self.iterator) };
        (!iterator.is_null()).then(|| Breaker { iterator, text: self.text.clone(), compiled: self.compiled.clone() })
    }

    pub fn text(&self) -> Option<&Rc<Vec<u8>>> {
        self.text.as_ref()
    }

    /// `Err` tells whether the text could be opened.
    pub fn set_text(&mut self, text: Rc<Vec<u8>>) -> Result<(), (bool, Status)> {
        let (opened, status) = with_status(|status| unsafe {
            blitz_brk_set_text(self.iterator, text.as_ptr(), text.len() as i64, status)
        });
        // The iterator may read the text after a failure too.
        if opened {
            self.text = Some(text);
        }
        if status > ZERO_ERROR { Err((opened, status)) } else { Ok(()) }
    }

    pub fn go(&self, way: Move, offset: i32) -> i32 {
        unsafe { blitz_brk_move(self.iterator, way as i32, offset) }
    }

    pub fn is_boundary(&self, offset: i32) -> bool {
        unsafe { blitz_brk_is_boundary(self.iterator, offset) }
    }

    /// The actual or the valid locale.
    pub fn locale(&self, kind: i32) -> (Vec<u8>, Status) {
        let mut name = [0u8; 157];
        let (length, status) = with_status(|status| unsafe {
            blitz_brk_locale(self.iterator, kind, name.as_mut_ptr(), name.len() as i32, status)
        });
        let length = usize::try_from(length).unwrap_or(0).min(name.len());
        (name[..length].to_vec(), status)
    }

    pub fn kind(&self) -> Kind {
        match unsafe { blitz_brk_class(self.iterator) } {
            1 => Kind::RuleBased,
            2 => Kind::CodePoints,
            _ => Kind::Other,
        }
    }

    /// The name C++ knows the class by.
    pub fn type_name(&self) -> Vec<u8> {
        // SAFETY: a string of the program's.
        unsafe { CStr::from_ptr(blitz_brk_type_name(self.iterator)) }.to_bytes().to_vec()
    }

    pub fn rules(&self) -> Option<Vec<u16>> {
        if self.kind() != Kind::RuleBased {
            return None;
        }
        let length = unsafe { blitz_brk_rules(self.iterator, std::ptr::null_mut(), 0) };
        let mut rules = vec![0; usize::try_from(length).unwrap_or(0)];
        unsafe { blitz_brk_rules(self.iterator, rules.as_mut_ptr(), length) };
        Some(rules)
    }

    pub fn rule_status(&self) -> i32 {
        if self.kind() != Kind::RuleBased {
            return 0;
        }
        unsafe { blitz_brk_rule_status(self.iterator) }
    }

    pub fn rule_statuses(&self) -> (Vec<i32>, Status) {
        if self.kind() != Kind::RuleBased {
            return (Vec::new(), crate::ILLEGAL_ARGUMENT_ERROR);
        }
        let (length, _) =
            with_status(|status| unsafe { blitz_brk_rule_statuses(self.iterator, std::ptr::null_mut(), 0, status) });
        let mut values = vec![0; usize::try_from(length).unwrap_or(0)];
        let (_, status) = with_status(|status| unsafe {
            blitz_brk_rule_statuses(self.iterator, values.as_mut_ptr(), length, status)
        });
        (values, status)
    }

    pub fn binary_rules(&self) -> Option<Vec<u8>> {
        if self.kind() != Kind::RuleBased {
            return None;
        }
        let mut length = 0;
        let rules = unsafe { blitz_brk_binary_rules(self.iterator, &mut length) };
        // SAFETY: `length` bytes the iterator keeps.
        (!rules.is_null()).then(|| unsafe { std::slice::from_raw_parts(rules, length as usize) }.to_vec())
    }

    pub fn last_code_point(&self) -> i32 {
        if self.kind() != Kind::CodePoints {
            return -1;
        }
        unsafe { blitz_brk_last_code_point(self.iterator) }
    }
}

impl PartialEq for Breaker {
    fn eq(&self, other: &Breaker) -> bool {
        unsafe { blitz_brk_equals(self.iterator, other.iterator) }
    }
}
