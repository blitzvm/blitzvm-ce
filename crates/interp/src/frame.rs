//! What a built-in that works on its caller's variables is given: a view of
//! the machine's frame.

use crate::call::Function;
use blitz_runtime::{Cell, Object, Slot, Str, Value};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::rc::Rc;

/// The variables of a scope, in the order they appeared.
pub type Vars = Rc<RefCell<IndexMap<Vec<u8>, Cell>>>;

pub struct Frame {
    pub vars: Vars,
    /// The function being run; `None` in the main script and included files.
    pub function: Option<Rc<Function>>,
    /// The class whose code is running (`self`), for visibility.
    pub class: Option<usize>,
    /// The class of the call (`static`).
    pub static_class: Option<usize>,
    pub this: Option<Object>,
    /// The arguments as passed, for `func_get_args()`.
    pub args: Vec<Slot>,
    /// The file the code is in.
    pub file: Str,
    /// `declare(strict_types=1)` of that file.
    pub strict: bool,
    /// The namespace of the code, without leading `\`.
    pub namespace: Str,
}

impl Frame {
    pub fn new(file: Str, strict: bool) -> Frame {
        Frame {
            vars: Vars::default(),
            function: None,
            class: None,
            static_class: None,
            this: None,
            args: Vec::new(),
            file,
            strict,
            namespace: Str::default(),
        }
    }

    /// The variable's storage, if the variable exists.
    pub fn lookup(&self, name: &[u8]) -> Option<Cell> {
        self.vars.borrow().get(name).cloned()
    }

    /// The variable's storage, created as null if needed.
    pub fn var(&self, name: &[u8]) -> Cell {
        if let Some(cell) = self.lookup(name) {
            return cell;
        }
        let cell = Value::Null.cell();
        self.vars.borrow_mut().insert(name.to_vec(), cell.clone());
        cell
    }

    /// Makes the name refer to `cell` (`$a = &...`, `global`, `static`).
    pub fn bind(&self, name: &[u8], cell: Cell) {
        let old = self.vars.borrow_mut().insert(name.to_vec(), cell);
        drop(old);
    }
}
