//! The arrays `xml_parse_into_struct` builds: a list of tags, and for each tag
//! name the positions it has in the list.
//!
//! Follows `ext/xml/xml.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::array::Key;
use blitz_runtime::{Array, Value};
use indexmap::IndexMap;

/// Deeper elements are left out.
const MAX_LEVEL: usize = 255;

#[derive(Default)]
pub struct Structure {
    entries: Vec<Array>,
    index: IndexMap<Vec<u8>, Vec<i64>>,
    /// The names of the open elements, as decoded.
    open: Vec<Vec<u8>>,
    /// The entry of the element that was just opened, while nothing but its
    /// text has followed.
    just_opened: Option<usize>,
}

impl Structure {
    /// The list of entries, and the positions by tag name.
    pub fn into_arrays(self) -> (Array, Array) {
        let values = Array::from_values(self.entries.into_iter().map(Value::array));
        let mut index = Array::new();
        for (tag, positions) in self.index {
            let positions = Array::from_values(positions.into_iter().map(Value::Int));
            index.set(Key::from_bytes(&tag), Value::array(positions));
        }
        (values, index)
    }

    /// Notes that the next entry of the list is one of `tag`.
    fn note(&mut self, tag: &[u8], counter: &mut i64) {
        self.index.entry(tag.to_vec()).or_default().push(*counter);
        *counter += 1;
    }

    /// An element starts, `level` deep; `skip` bytes of its name are left out.
    pub fn start(
        &mut self,
        interp: &Interp,
        name: Vec<u8>,
        attributes: Array,
        level: usize,
        skip: usize,
        counter: &mut i64,
    ) -> Result<()> {
        if level > MAX_LEVEL {
            return too_deep(interp, level);
        }
        let tag = name.get(skip..).unwrap_or_default().to_vec();
        self.note(&tag, counter);
        let mut entry = Array::new();
        entry.set_str("tag", Value::str(tag));
        entry.set_str("type", Value::str("open"));
        entry.set_str("level", Value::Int(level as i64));
        if !attributes.is_empty() {
            entry.set_str("attributes", Value::array(attributes));
        }
        self.open.truncate(level - 1);
        self.open.resize(level - 1, Vec::new());
        self.open.push(name);
        self.just_opened = Some(self.entries.len());
        self.entries.push(entry);
        Ok(())
    }

    pub fn end(&mut self, name: &[u8], level: usize, skip: usize, counter: &mut i64) {
        match self.just_opened.take() {
            Some(position) => self.entries[position].set_str("type", Value::str("complete")),
            None => {
                let tag = name.get(skip..).unwrap_or_default().to_vec();
                self.note(&tag, counter);
                let mut entry = Array::new();
                entry.set_str("tag", Value::str(tag));
                entry.set_str("type", Value::str("close"));
                entry.set_str("level", Value::Int(level as i64));
                self.entries.push(entry);
            }
        }
    }

    /// Character data. With `skip_white`, text of only blanks starts nothing.
    pub fn text(
        &mut self,
        interp: &Interp,
        text: Vec<u8>,
        level: usize,
        skip: usize,
        skip_white: bool,
        counter: &mut i64,
    ) -> Result<()> {
        let wanted = !skip_white || text.iter().any(|b| !matches!(b, b' ' | b'\t' | b'\n'));
        // Text goes on where text already is: in the open element, or in the
        // last entry if that is character data.
        let target = self.just_opened.or_else(|| {
            let last = self.entries.len().checked_sub(1)?;
            let kind = self.entries[last].get_str("type");
            matches!(kind, Some(Value::String(kind)) if kind.as_slice() == b"cdata").then_some(last)
        });
        if let Some(position) = target {
            let entry = &mut self.entries[position];
            if let Some(Value::String(old)) = entry.get_str("value") {
                let mut joined = old.to_vec();
                joined.extend_from_slice(&text);
                entry.set_str("value", Value::str(joined));
                return Ok(());
            }
            if self.just_opened.is_some() {
                if wanted {
                    entry.set_str("value", Value::str(text));
                }
                return Ok(());
            }
        }
        if level > MAX_LEVEL {
            return too_deep(interp, level);
        }
        let Some(name) = level.checked_sub(1).and_then(|i| self.open.get(i)) else { return Ok(()) };
        if wanted {
            let tag = name.get(skip..).unwrap_or_default().to_vec();
            self.note(&tag, counter);
            let mut entry = Array::new();
            entry.set_str("tag", Value::str(tag));
            entry.set_str("value", Value::str(text));
            entry.set_str("type", Value::str("cdata"));
            entry.set_str("level", Value::Int(level as i64));
            self.entries.push(entry);
        }
        Ok(())
    }
}

/// Warns once, at the first level that is left out.
fn too_deep(interp: &Interp, level: usize) -> Result<()> {
    if level == MAX_LEVEL + 1 {
        interp.warning("xml_parse_into_struct(): Maximum depth exceeded - Results truncated")?;
    }
    Ok(())
}
