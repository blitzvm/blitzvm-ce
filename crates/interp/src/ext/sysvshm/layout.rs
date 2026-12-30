//! The bytes of a segment: a head (the mark `PHP_SM`, where the variables
//! start and end, the room left and the size) and then one chunk for each
//! variable (its key, the length of its data, the size of the chunk and the
//! data). All numbers are C's `long`.
//!
//! Behaviour follows php-src ext/sysvshm (`php_sysvshm.h` and `sysvshm.c`) (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

use blitz_sysvipc::shared::Segment;

const MARK: &[u8] = b"PHP_SM\0";
const START: usize = 8;
const END: usize = 16;
const FREE: usize = 24;
const TOTAL: usize = 32;
pub const HEAD: usize = 40;

/// Within a chunk.
const LENGTH: usize = 8;
const NEXT: usize = 16;
const DATA: usize = 24;
/// The size of PHP's chunk structure, which has one byte of data.
const CHUNK: usize = 32;

fn number(segment: &Segment, at: usize) -> usize {
    let bytes = segment.read(at, 8).and_then(|bytes| bytes.try_into().ok());
    bytes.map_or(0, usize::from_ne_bytes)
}

fn set_number(segment: &Segment, at: usize, value: usize) {
    segment.write(at, &value.to_ne_bytes());
}

/// Writes the head of a segment that has none.
pub fn initialize(segment: &Segment) {
    if segment.read(0, MARK.len()).is_some_and(|found| found == MARK) {
        return;
    }
    segment.write(0, MARK);
    set_number(segment, START, HEAD);
    set_number(segment, END, HEAD);
    set_number(segment, TOTAL, segment.size());
    set_number(segment, FREE, segment.size() - HEAD);
}

/// Where the chunk of the key starts.
pub fn find(segment: &Segment, key: i64) -> Option<usize> {
    let (start, end) = (number(segment, START), number(segment, END).min(segment.size()));
    let mut at = start;
    while at < end {
        if number(segment, at) == key as usize {
            return Some(at);
        }
        let next = number(segment, at + NEXT);
        if next == 0 || next > end {
            break;
        }
        at += next;
    }
    None
}

/// The data of the chunk at `at`, or `None` if its length is impossible.
pub fn data(segment: &Segment, at: usize) -> Option<Vec<u8>> {
    segment.read(at + DATA, number(segment, at + LENGTH))
}

pub fn remove(segment: &Segment, at: usize) {
    let size = number(segment, at + NEXT);
    let end = number(segment, END);
    let Some(rest) = end.checked_sub(at).and_then(|after| after.checked_sub(size)) else {
        return;
    };
    set_number(segment, FREE, number(segment, FREE) + size);
    set_number(segment, END, end - size);
    segment.copy_within(at + size, at, rest);
}

/// Stores the data under the key, in place of what was there. False if there
/// is no room, and then the key has no value.
pub fn put(segment: &Segment, key: i64, data: &[u8]) -> bool {
    let size = (data.len() + CHUNK - 1) / 8 * 8 + 8;
    if let Some(at) = find(segment, key) {
        remove(segment, at);
    }
    let end = number(segment, END);
    if number(segment, FREE) < size || end.checked_add(size).is_none_or(|new| new > segment.size()) {
        return false;
    }
    set_number(segment, end, key as usize);
    set_number(segment, end + LENGTH, data.len());
    set_number(segment, end + NEXT, size);
    segment.write(end + DATA, data);
    set_number(segment, END, end + size);
    set_number(segment, FREE, number(segment, FREE) - size);
    true
}
