use std::any::Any;
use std::cell::RefCell;

/// A resource such as an open stream.
pub struct Resource {
    pub id: i64,
    /// What `get_resource_type()` answers, e.g. "stream".
    pub kind: &'static str,
    /// `None` once closed.
    pub data: RefCell<Option<Box<dyn Any>>>,
}

impl Resource {
    pub fn is_closed(&self) -> bool {
        self.data.try_borrow().is_ok_and(|d| d.is_none())
    }
}
