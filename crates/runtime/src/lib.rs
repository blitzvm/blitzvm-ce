//! PHP's values: what a variable can hold and the rules for comparing and
//! converting them that need no running program.
//!
//! A value is a plain enum. Strings are bytes, arrays are ordered maps, and
//! both are shared by reference counting and copied when written (PHP's copy
//! on write). Objects and resources are handles.

pub mod array;
pub mod compare;
pub mod convert;
pub mod float;
pub mod lazy;
pub mod numeric;
pub mod object;
pub mod resource;
pub mod value;

pub use array::{Array, Followers, Key, Position, Slot};
pub use lazy::{Lazy, LazyState};
pub use object::Object;
pub use resource::Resource;
pub use value::{Cell, Str, Value};
