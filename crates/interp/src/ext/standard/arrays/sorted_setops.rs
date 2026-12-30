//! The set operations that call a function of the script: they sort every
//! array and walk the sorted lists side by side, so the script sees the calls
//! PHP makes.
//!
//! Ported from php-src `ext/standard/array.c` (PHP 8.6), `php_array_diff` and
//! `php_array_intersect`.
//! Authors: Andi Gutmans, Zeev Suraski, Rasmus Lerdorf, Andrei Zmievski, Stig Venaas, Jason Greene.
//! Licence: Modified BSD License (BSD-3-Clause), see THIRD_PARTY_NOTICES.md.

use super::sort::UserCompare;
use super::zend_sort::zend_sort;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Array, Key, Value};
use std::cmp::Ordering;
use std::rc::Rc;

type Element = (Key, Value);

/// What is compared, and by whom: a callback, or else as strings.
pub(super) struct Comparison<'a> {
    pub interp: &'a Interp,
    /// The elements are matched by key, not by value.
    pub by_key: bool,
    /// With matching by key, the values have to match too.
    pub values_too: bool,
    pub keys: Option<UserCompare<'a>>,
    pub values: Option<UserCompare<'a>>,
    /// PHP has one place for the function being called: after values proved
    /// equal, keys are compared with the values' function until it moves on.
    pub values_in_place: bool,
}

impl Comparison<'_> {
    fn values(&mut self, a: &Element, b: &Element) -> Result<Ordering> {
        match &mut self.values {
            Some(user) => user.compare(a.1.clone(), b.1.clone()),
            None => Ok(self.interp.to_string(&a.1)?.cmp(&self.interp.to_string(&b.1)?)),
        }
    }

    fn keys(&mut self, a: &Element, b: &Element) -> Result<Ordering> {
        let user = match self.values_in_place && self.keys.is_some() && self.values.is_some() {
            true => &mut self.values,
            false => &mut self.keys,
        };
        match user {
            Some(user) => user.compare(a.0.to_value(), b.0.to_value()),
            None => {
                let text = |key: &Key| match key {
                    Key::Int(i) => i.to_string().into_bytes(),
                    Key::Str(s) => s.to_vec(),
                };
                Ok(text(&a.0).cmp(&text(&b.0)))
            }
        }
    }

    /// The order the lists are sorted in.
    fn order(&mut self, a: &Element, b: &Element) -> Result<Ordering> {
        if self.by_key {
            self.keys(a, b)
        } else {
            self.values(a, b)
        }
    }

    fn sorted(&mut self, array: &Rc<Array>) -> Result<Vec<Element>> {
        let mut list: Vec<Element> = array.iter().map(|(key, slot)| (key.clone(), slot.get())).collect();
        zend_sort(&mut list, &mut |a, b| self.order(a, b))?;
        Ok(list)
    }

    fn sorted_all(&mut self, arrays: &[Rc<Array>]) -> Result<Vec<Vec<Element>>> {
        arrays.iter().map(|array| self.sorted(array)).collect()
    }

    /// The first array without what any other has.
    pub fn diff(&mut self, arrays: &[Rc<Array>]) -> Result<Array> {
        let lists = self.sorted_all(arrays)?;
        let mut out = (*arrays[0]).clone();
        let first = &lists[0];
        let mut at = vec![0; lists.len()];
        while at[0] < first.len() {
            self.values_in_place = false;
            let element = &first[at[0]];
            let mut c = Ordering::Greater;
            for (i, list) in lists.iter().enumerate().skip(1) {
                if !self.by_key {
                    while at[i] < list.len() {
                        c = self.values(element, &list[at[i]])?;
                        if c != Ordering::Greater {
                            break;
                        }
                        at[i] += 1;
                    }
                    if c == Ordering::Equal {
                        if at[i] < list.len() {
                            at[i] += 1;
                        }
                        break;
                    }
                } else {
                    let mut other = at[i];
                    while other < list.len() {
                        c = self.keys(element, &list[other])?;
                        if c == Ordering::Equal {
                            break;
                        }
                        other += 1;
                    }
                    if c == Ordering::Equal {
                        if self.values_too && other < list.len() {
                            self.values_in_place = self.values(element, &list[other])? == Ordering::Equal;
                            if !self.values_in_place {
                                c = Ordering::Less;
                                continue;
                            }
                        }
                        break;
                    }
                }
            }
            // Found: it goes, with those equal to it. Else those stay.
            let found = c == Ordering::Equal;
            loop {
                if found {
                    out.remove(&first[at[0]].0);
                }
                at[0] += 1;
                if at[0] >= first.len() || self.by_key || self.values(&first[at[0] - 1], &first[at[0]])? != Ordering::Equal {
                    break;
                }
            }
        }
        Ok(out)
    }

    /// The first array with only what all the others have.
    pub fn intersect(&mut self, arrays: &[Rc<Array>]) -> Result<Array> {
        let lists = self.sorted_all(arrays)?;
        let mut out = (*arrays[0]).clone();
        let first = &lists[0];
        let mut at = vec![0; lists.len()];
        let mut c = Ordering::Equal;
        while at[0] < first.len() {
            self.values_in_place = false;
            // The list that last failed to have the element.
            let mut missing = 0;
            for (i, list) in lists.iter().enumerate().skip(1) {
                let element = &first[at[0]];
                while at[i] < list.len() {
                    c = self.order(element, &list[at[i]])?;
                    if c != Ordering::Greater {
                        break;
                    }
                    at[i] += 1;
                }
                if self.by_key && self.values_too && c == Ordering::Equal && at[i] < list.len() {
                    self.values_in_place = self.values(element, &list[at[i]])? == Ordering::Equal;
                    if !self.values_in_place {
                        c = Ordering::Greater;
                    }
                }
                // Nothing is left there for this one and those after it.
                if at[i] >= list.len() {
                    for (key, _) in &first[at[0]..] {
                        out.remove(key);
                    }
                    return Ok(out);
                }
                if c != Ordering::Equal {
                    missing = i;
                    break;
                }
                at[i] += 1;
            }
            let found = c == Ordering::Equal;
            loop {
                if !found {
                    out.remove(&first[at[0]].0);
                }
                at[0] += 1;
                if at[0] >= first.len() || self.by_key {
                    break;
                }
                let next = if found {
                    self.values(&first[at[0] - 1], &first[at[0]])? != Ordering::Equal
                } else {
                    self.values(&first[at[0]], &lists[missing][at[missing]])? != Ordering::Less
                };
                if next {
                    break;
                }
            }
        }
        Ok(out)
    }
}
