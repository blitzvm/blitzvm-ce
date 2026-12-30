//! `sprintf` and its family, and `number_format`.

mod number;
mod printf;

use crate::builtin::Table;

pub fn register(table: &mut Table) {
    printf::register(table);
    number::register(table);
}
