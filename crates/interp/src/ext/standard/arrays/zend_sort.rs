//! The sorting algorithm of PHP: insertion sort for up to 16 elements, else a
//! quicksort. It is written out, rather than using Rust's sort, because PHP's
//! comparisons need not be consistent (mixed types, user callbacks): the
//! result then depends on which pairs are compared, and Rust's sort may panic.
//! A comparison may also throw.
//!
//! Ported from php-src `Zend/zend_sort.c` (PHP 8.6).
//! Authors: Xinchen Hui, Sterling Hughes; the quicksort is derived from
//! LLVM's libc++ `std::sort` (Copyright (c) 2009-2012 the libc++ contributors).
//! Licence: Modified BSD License (BSD-3-Clause) and, for the libc++ part, MIT;
//! see THIRD_PARTY_NOTICES.md.

use crate::control::Result;
use std::cmp::Ordering;

pub type Compare<'a, T> = dyn FnMut(&T, &T) -> Result<Ordering> + 'a;

pub fn zend_sort<T>(items: &mut [T], compare: &mut Compare<T>) -> Result<()> {
    sort_range(items, 0, items.len(), compare)
}

/// Is `items[a]` to come after `items[b]`?
fn greater<T>(items: &[T], a: usize, b: usize, compare: &mut Compare<T>) -> Result<bool> {
    Ok(compare(&items[a], &items[b])? == Ordering::Greater)
}

/// Swaps the two if they are out of order, and says whether it did.
fn order_pair<T>(items: &mut [T], a: usize, b: usize, compare: &mut Compare<T>) -> Result<bool> {
    let swap = greater(items, a, b, compare)?;
    if swap {
        items.swap(a, b);
    }
    Ok(swap)
}

fn sort_3<T>(items: &mut [T], a: usize, b: usize, c: usize, compare: &mut Compare<T>) -> Result<()> {
    if !greater(items, a, b, compare)? {
        if order_pair(items, b, c, compare)? {
            order_pair(items, a, b, compare)?;
        }
        return Ok(());
    }
    if !greater(items, c, b, compare)? {
        items.swap(a, c);
        return Ok(());
    }
    items.swap(a, b);
    order_pair(items, b, c, compare)?;
    Ok(())
}

/// Moves the element at the last of `positions` down while it is smaller than
/// the one before it.
fn sink<T>(items: &mut [T], positions: &[usize], compare: &mut Compare<T>) -> Result<()> {
    for pair in positions.windows(2).rev() {
        if !order_pair(items, pair[0], pair[1], compare)? {
            break;
        }
    }
    Ok(())
}

fn insert_sort<T>(items: &mut [T], start: usize, count: usize, compare: &mut Compare<T>) -> Result<()> {
    let s = start;
    match count {
        0 | 1 => Ok(()),
        2 => order_pair(items, s, s + 1, compare).map(|_| ()),
        3 => sort_3(items, s, s + 1, s + 2, compare),
        4 => {
            sort_3(items, s, s + 1, s + 2, compare)?;
            sink(items, &[s, s + 1, s + 2, s + 3], compare)
        }
        5 => {
            sort_3(items, s, s + 1, s + 2, compare)?;
            sink(items, &[s, s + 1, s + 2, s + 3], compare)?;
            sink(items, &[s, s + 1, s + 2, s + 3, s + 4], compare)
        }
        _ => long_insert_sort(items, start, count, compare),
    }
}

/// Insertion sort: the first six one step at a time, the rest two at a time.
fn long_insert_sort<T>(items: &mut [T], start: usize, count: usize, compare: &mut Compare<T>) -> Result<()> {
    let end = start + count;
    let sentry = start + 6;
    for i in start + 1..sentry {
        let mut j = i - 1;
        if !greater(items, j, i, compare)? {
            continue;
        }
        while j != start {
            j -= 1;
            if !greater(items, j, i, compare)? {
                j += 1;
                break;
            }
        }
        items[j..=i].rotate_right(1);
    }
    for i in sentry..end {
        let mut j = i - 1;
        if !greater(items, j, i, compare)? {
            continue;
        }
        loop {
            j -= 2;
            if !greater(items, j, i, compare)? {
                j += 1;
                if !greater(items, j, i, compare)? {
                    j += 1;
                }
                break;
            }
            if j == start {
                break;
            }
            if j == start + 1 {
                j -= 1;
                if greater(items, i, j, compare)? {
                    j += 1;
                }
                break;
            }
        }
        items[j..=i].rotate_right(1);
    }
    Ok(())
}

/// Sorts `count` elements from `start`.
fn sort_range<T>(items: &mut [T], mut start: usize, mut count: usize, compare: &mut Compare<T>) -> Result<()> {
    loop {
        if count <= 16 {
            return insert_sort(items, start, count, compare);
        }
        let end = start + count;
        let offset = count >> 1;
        let middle = start + offset;
        if count >> 10 != 0 {
            let delta = offset >> 1;
            let five = [start, start + delta, middle, middle + delta, end - 1];
            sort_3(items, five[0], five[1], five[2], compare)?;
            sink(items, &five[..4], compare)?;
            sink(items, &five, compare)?;
        } else {
            sort_3(items, start, middle, end - 1, compare)?;
        }
        items.swap(start + 1, middle);
        let pivot = start + 1;
        let mut i = pivot + 1;
        let mut j = end - 1;
        'partition: loop {
            while greater(items, pivot, i, compare)? {
                i += 1;
                if i == j {
                    break 'partition;
                }
            }
            j -= 1;
            if j == i {
                break;
            }
            while greater(items, j, pivot, compare)? {
                j -= 1;
                if j == i {
                    break 'partition;
                }
            }
            items.swap(i, j);
            i += 1;
            if i == j {
                break;
            }
        }
        items.swap(pivot, i - 1);
        // Recurse into the smaller part, loop on the other.
        if (i - 1) - start < end - i {
            sort_range(items, start, i - start - 1, compare)?;
            start = i;
            count = end - i;
        } else {
            sort_range(items, i, end - i, compare)?;
            count = i - start - 1;
        }
    }
}
