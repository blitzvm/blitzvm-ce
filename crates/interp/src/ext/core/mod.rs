//! The functions of the language itself (PHP's "Core" extension).

pub mod classes;
mod errors;
pub mod fibers;
mod functions;
pub(crate) use functions::{extensions, ini_owner};
mod objects;

use crate::builtin::Table;

pub fn functions(table: &mut Table) {
    errors::register(table);
    functions::register(table);
    objects::register(table);
}
