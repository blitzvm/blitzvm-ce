//! Places: everything that can be written to or referred to — variables,
//! array elements, object properties and static properties, in any nesting.
//!
//! A place is a variable-like storage cell and the steps from there down.
//! Writing walks the steps, separating shared arrays on the way (copy on
//! write).

mod walk;

use crate::interp::Interp;
use blitz_runtime::{Cell, Str, Value};

#[derive(Clone)]
pub enum Step {
    /// `[key]`
    Index(Value),
    /// `[]`
    Append,
    /// `->name`
    Property(Str),
}

pub struct Place {
    pub root: Cell,
    pub steps: Vec<Step>,
    /// The name when the root is a global variable reached through
    /// `$GLOBALS`, which a reference assignment binds anew.
    pub global: Option<Str>,
    /// That global had no value when the place was made.
    pub undefined_global: bool,
    /// The class and name when the root is a static property, whose type
    /// the values written to it must have.
    pub static_property: Option<(usize, Str)>,
    /// An error handler let go of the array this place was in while it was
    /// being found: nothing is written, and the assignment gives null.
    pub abandoned: bool,
}

impl Place {
    pub fn of(root: Cell) -> Place {
        Place { root, steps: Vec::new(), global: None, undefined_global: false, static_property: None, abandoned: false }
    }
}

impl Interp {
    /// A global variable, created if needed.
    pub fn global(&self, name: &[u8]) -> Cell {
        if let Some(cell) = self.globals.borrow().get(name) {
            return cell.clone();
        }
        let cell = Value::Null.cell();
        self.globals.borrow_mut().insert(name.to_vec(), cell.clone());
        cell
    }
}
