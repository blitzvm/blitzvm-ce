//! PHP's array: a map from integers and strings to values that keeps the
//! order in which keys were first inserted.

use crate::value::{Cell, Str, Value};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum Key {
    Int(i64),
    Str(Str),
}

impl Key {
    /// A string key that looks exactly like a decimal integer is that
    /// integer: `"5"` is `5`, but `"05"` and `"-0"` stay strings.
    pub fn from_bytes(bytes: &[u8]) -> Key {
        match canonical_int(bytes) {
            Some(i) => Key::Int(i),
            None => Key::Str(Rc::new(bytes.to_vec())),
        }
    }

    pub fn from_str_value(s: &Str) -> Key {
        match canonical_int(s) {
            Some(i) => Key::Int(i),
            None => Key::Str(s.clone()),
        }
    }

    pub fn to_value(&self) -> Value {
        match self {
            Key::Int(i) => Value::Int(*i),
            Key::Str(s) => Value::String(s.clone()),
        }
    }
}

impl From<i64> for Key {
    fn from(i: i64) -> Key {
        Key::Int(i)
    }
}

impl From<&str> for Key {
    fn from(s: &str) -> Key {
        Key::from_bytes(s.as_bytes())
    }
}

fn canonical_int(bytes: &[u8]) -> Option<i64> {
    let digits = bytes.strip_prefix(b"-").unwrap_or(bytes);
    let ok = match digits {
        [] => false,
        [b'0'] => bytes.len() == 1,
        [b'0', ..] => false,
        _ => digits.len() <= 19 && digits.iter().all(u8::is_ascii_digit),
    };
    if !ok {
        return None;
    }
    std::str::from_utf8(bytes).ok()?.parse().ok()
}

/// What an array element holds: a value of its own, or a reference shared
/// with other places.
pub enum Slot {
    Value(Value),
    Ref(Cell),
}

impl Slot {
    pub fn get(&self) -> Value {
        match self {
            Slot::Value(v) => v.clone(),
            Slot::Ref(cell) => cell.borrow().clone(),
        }
    }

    pub fn set(&mut self, value: Value) {
        match self {
            Slot::Value(v) => *v = value,
            Slot::Ref(cell) => {
                // The old value is dropped after the borrow ends: dropping it
                // can run code that looks at this reference again.
                let old = cell.replace(value);
                drop(old);
            }
        }
    }

    /// The reference in this element, if something else refers to it too. A
    /// reference nobody else holds is to PHP a plain value.
    pub fn shared_cell(&self) -> Option<&Cell> {
        match self {
            Slot::Ref(cell) if Rc::strong_count(cell) > 1 => Some(cell),
            _ => None,
        }
    }

    /// Turns a reference nobody else holds back into a plain value.
    pub fn unref(&mut self) {
        if matches!(self, Slot::Ref(_)) && self.shared_cell().is_none() {
            *self = Slot::Value(self.get());
        }
    }

    /// Turns the element into a reference (if it is not one yet) and returns it.
    pub fn make_ref(&mut self) -> Cell {
        match self {
            Slot::Ref(cell) => cell.clone(),
            Slot::Value(v) => {
                let cell = std::mem::take(v).cell();
                *self = Slot::Ref(cell.clone());
                cell
            }
        }
    }
}

impl Clone for Slot {
    /// PHP copies an element that is a reference nobody else holds as a plain
    /// value; a shared reference stays shared.
    fn clone(&self) -> Slot {
        match self {
            Slot::Value(v) => Slot::Value(v.clone()),
            Slot::Ref(cell) if Rc::strong_count(cell) == 1 => Slot::Value(cell.borrow().clone()),
            Slot::Ref(cell) => Slot::Ref(cell.clone()),
        }
    }
}

/// An ordered map. Removed elements leave a hole in `entries` until the
/// holes outnumber the elements.
#[derive(Default)]
pub struct Array {
    entries: Vec<Option<(Key, Slot)>>,
    index: HashMap<Key, usize>,
    /// One more than the largest integer key ever used; `None` before the
    /// first integer key.
    next_free: Option<i64>,
    /// The position `current()`, `next()` and friends look at.
    cursor: usize,
    /// The positions of the loops by reference over this array, which follow
    /// it as elements move (`HashTableIterator`).
    followers: Vec<Weak<Position>>,
}

/// Where a loop by reference goes on.
pub type Position = std::cell::Cell<usize>;

/// The loops over an array that is being built anew, each with the number of
/// elements it has passed.
pub struct Followers(Vec<(Rc<Position>, usize)>);

impl Clone for Array {
    fn clone(&self) -> Array {
        // A copy of an array whose pointer is past the end starts over.
        let past_end = self.entry_from(self.cursor).is_none();
        Array {
            entries: self.entries.iter().map(|entry| entry.as_ref().map(|(k, s)| (k.clone(), self.copy_slot(s)))).collect(),
            index: self.index.clone(),
            next_free: self.next_free,
            cursor: if past_end { 0 } else { self.cursor },
            followers: self.followers.clone(),
        }
    }
}

impl Array {
    /// A reference that nothing else holds is copied by value, except the one
    /// by which an array holds itself.
    fn copy_slot(&self, slot: &Slot) -> Slot {
        match slot {
            // A cell that is being written through is the way to this array.
            Slot::Ref(cell)
                if cell.try_borrow().map_or(true, |value| matches!(&*value, Value::Array(inner) if std::ptr::eq(&**inner, self))) =>
            {
                Slot::Ref(cell.clone())
            }
            _ => slot.clone(),
        }
    }

    pub fn new() -> Array {
        Array::default()
    }

    /// A list with keys 0, 1, 2, ...
    pub fn from_values(values: impl IntoIterator<Item = Value>) -> Array {
        let mut array = Array::new();
        for value in values {
            array.push(value);
        }
        array
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn get_slot(&self, key: &Key) -> Option<&Slot> {
        let &position = self.index.get(key)?;
        self.entries[position].as_ref().map(|(_, slot)| slot)
    }

    /// A number that tells which reference an element is, or none when it is
    /// not one, or only this array still holds it.
    pub fn reference_id(&self, key: &Key) -> Option<usize> {
        self.get_slot(key)?.shared_cell().map(|cell| Rc::as_ptr(cell) as usize)
    }

    pub fn get_slot_mut(&mut self, key: &Key) -> Option<&mut Slot> {
        let &position = self.index.get(key)?;
        self.entries[position].as_mut().map(|(_, slot)| slot)
    }

    pub fn get(&self, key: &Key) -> Option<Value> {
        self.get_slot(key).map(Slot::get)
    }

    /// Looks up a string key, applying the integer-string rule.
    pub fn get_str(&self, key: &str) -> Option<Value> {
        self.get(&Key::from(key))
    }

    pub fn contains_key(&self, key: &Key) -> bool {
        self.index.contains_key(key)
    }

    /// Writes a value; an existing reference element keeps being a reference.
    pub fn set(&mut self, key: Key, value: Value) {
        match self.get_slot_mut(&key) {
            Some(slot) => slot.set(value),
            None => self.append(key, Slot::Value(value)),
        }
    }

    pub fn set_str(&mut self, key: &str, value: impl Into<Value>) {
        self.set(Key::from(key), value.into());
    }

    /// Replaces the element itself, reference or not.
    pub fn set_slot(&mut self, key: Key, slot: Slot) {
        match self.get_slot_mut(&key) {
            Some(old) => *old = slot,
            None => self.append(key, slot),
        }
    }

    /// The element for `key`, created as null when missing.
    pub fn slot_or_insert(&mut self, key: Key) -> &mut Slot {
        if !self.index.contains_key(&key) {
            self.append(key.clone(), Slot::Value(Value::Null));
        }
        let position = self.index[&key];
        &mut self.entries[position].as_mut().expect("indexed entry").1
    }

    /// The key `$a[] = ...` would use, or `None` when the largest integer
    /// is taken.
    pub fn next_key(&self) -> Option<i64> {
        let next = self.next_free.unwrap_or(0);
        (!self.index.contains_key(&Key::Int(next))).then_some(next)
    }

    /// `$a[] = $value`. Returns false when there is no next key.
    pub fn push(&mut self, value: Value) -> bool {
        self.push_slot(Slot::Value(value))
    }

    pub fn push_slot(&mut self, slot: Slot) -> bool {
        match self.next_key() {
            Some(key) => {
                self.append(Key::Int(key), slot);
                true
            }
            None => false,
        }
    }

    pub fn remove(&mut self, key: &Key) -> Option<Slot> {
        let position = self.index.remove(key)?;
        let (_, slot) = self.entries[position].take().expect("indexed entry");
        while matches!(self.entries.last(), Some(None)) {
            self.entries.pop();
        }
        for follower in self.followers.iter().filter_map(Weak::upgrade) {
            follower.set(follower.get().min(self.entries.len()));
        }
        // A pointer past the end then reaches what is appended next.
        self.cursor = self.cursor.min(self.entries.len());
        Some(slot)
    }

    /// Removes the last element, as `array_pop` does: the next free integer
    /// key moves back.
    pub fn pop(&mut self) -> Option<(Key, Slot)> {
        let key = self.entries.iter().rev().find_map(|e| e.as_ref().map(|(k, _)| k.clone()))?;
        let slot = self.remove(&key)?;
        if let (Key::Int(i), Some(next)) = (&key, self.next_free)
            && next > 0
            && *i == next - 1
        {
            self.next_free = Some(next - 1);
        }
        self.cursor = 0;
        Some((key, slot))
    }

    pub fn set_next_free(&mut self, next: Option<i64>) {
        self.next_free = next;
    }

    fn append(&mut self, key: Key, slot: Slot) {
        if let Key::Int(i) = key
            && self.next_free.is_none_or(|next| i >= next)
        {
            self.next_free = Some(i.saturating_add(1));
        }
        if self.entries.len() > 2 * self.index.len() + 32 {
            self.compact();
        }
        self.index.insert(key.clone(), self.entries.len());
        self.entries.push(Some((key, slot)));
    }

    /// Gives back the room of removed entries once most of it is unused.
    pub fn release_room(&mut self) {
        if self.entries.capacity() > 4 * self.len().max(8) {
            self.compact();
            self.entries.shrink_to_fit();
            self.index.shrink_to_fit();
        }
    }

    fn compact(&mut self) {
        let cursor_key = self.entry_from(self.cursor).map(|(_, k, _)| k.clone());
        let followers = self.followers();
        self.entries.retain(Option::is_some);
        for (follower, passed) in followers.0 {
            follower.set(passed);
        }
        for (position, entry) in self.entries.iter().enumerate() {
            let (key, _) = entry.as_ref().expect("holes removed");
            self.index.insert(key.clone(), position);
        }
        self.cursor = cursor_key.map_or(self.entries.len(), |k| self.index[&k]);
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&Key, &Slot)> {
        self.entries.iter().filter_map(|e| e.as_ref().map(|(k, s)| (k, s)))
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&Key, &mut Slot)> {
        self.entries.iter_mut().filter_map(|e| e.as_mut().map(|(k, s)| (&*k, s)))
    }

    pub fn keys(&self) -> impl DoubleEndedIterator<Item = &Key> {
        self.iter().map(|(k, _)| k)
    }

    pub fn values(&self) -> impl DoubleEndedIterator<Item = Value> {
        self.iter().map(|(_, s)| s.get())
    }

    /// Key and value pairs, copied out.
    pub fn pairs(&self) -> Vec<(Key, Value)> {
        self.iter().map(|(k, s)| (k.clone(), s.get())).collect()
    }

    pub fn first(&self) -> Option<(&Key, &Slot)> {
        self.iter().next()
    }

    pub fn last(&self) -> Option<(&Key, &Slot)> {
        self.iter().next_back()
    }

    pub fn is_list(&self) -> bool {
        self.keys().enumerate().all(|(i, k)| *k == Key::Int(i as i64))
    }

    /// The first element at or after `position`, with its position.
    pub fn entry_from(&self, position: usize) -> Option<(usize, &Key, &Slot)> {
        self.entries
            .iter()
            .enumerate()
            .skip(position)
            .find_map(|(i, e)| e.as_ref().map(|(k, s)| (i, k, s)))
    }

    /// Registers the position of a loop; false when this array did not have it
    /// yet.
    pub fn follow(&mut self, position: &Rc<Position>) -> bool {
        self.followers.retain(|follower| follower.strong_count() > 0);
        if self.followers.iter().any(|follower| std::ptr::eq(follower.as_ptr(), Rc::as_ptr(position))) {
            return true;
        }
        self.followers.push(Rc::downgrade(position));
        false
    }

    /// The loops over this array, to hand over to the one that replaces it.
    pub fn followers(&self) -> Followers {
        let passed = |to: usize| to - self.entries.iter().take(to).filter(|entry| entry.is_none()).count();
        let live = self.followers.iter().filter_map(Weak::upgrade);
        Followers(live.map(|follower| (follower.clone(), passed(follower.get()))).collect())
    }

    /// Moves all elements out, in order; the loops stay for the array that
    /// takes this one's place.
    pub fn drain_entries(&mut self) -> Vec<(Key, Slot)> {
        self.compact();
        self.index.clear();
        self.cursor = 0;
        std::mem::take(&mut self.entries).into_iter().flatten().collect()
    }

    /// Takes over the loops of the array this one was built from: `moved`
    /// gives the new position for the number of elements passed.
    pub fn take_over(&mut self, followers: Followers, moved: impl Fn(usize) -> usize) {
        for (follower, passed) in followers.0 {
            follower.set(moved(passed).min(self.entries.len()));
            self.followers.push(Rc::downgrade(&follower));
        }
    }

    /// The position of the internal pointer.
    pub fn pointer(&self) -> usize {
        self.cursor
    }

    /// How many positions the table has, removed elements included.
    pub fn slot_count(&self) -> usize {
        self.entries.len()
    }

    pub fn key_in_slot(&self, position: usize) -> Option<&Key> {
        self.entries.get(position)?.as_ref().map(|(key, _)| key)
    }

    pub fn position_of(&self, key: &Key) -> Option<usize> {
        self.index.get(key).copied()
    }

    // The internal pointer behind current(), key(), next(), prev(), reset(), end().

    pub fn current(&self) -> Option<(&Key, &Slot)> {
        self.entry_from(self.cursor).map(|(_, k, s)| (k, s))
    }

    pub fn reset(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.entries.len().saturating_sub(1);
    }

    pub fn move_next(&mut self) {
        if let Some((position, _, _)) = self.entry_from(self.cursor) {
            self.cursor = position + 1;
        }
    }

    pub fn move_prev(&mut self) {
        let Some((position, _, _)) = self.entry_from(self.cursor) else {
            return;
        };
        self.cursor = self.entries[..position]
            .iter()
            .rposition(Option::is_some)
            .unwrap_or(self.entries.len());
    }
}

impl FromIterator<(Key, Value)> for Array {
    fn from_iter<T: IntoIterator<Item = (Key, Value)>>(iter: T) -> Array {
        let mut array = Array::new();
        for (key, value) in iter {
            array.set(key, value);
        }
        array
    }
}
