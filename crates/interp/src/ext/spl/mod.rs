//! The SPL extension. The classes are PHP source loaded before every script
//! (see the `.php` files here); the `iterator_*` functions are Rust.

pub(crate) mod array_object;
mod functions;
pub(crate) mod linked_list;
pub(crate) use functions::same_loader;

use crate::builtin::Table;
use blitz_runtime::object::unmangle;
use blitz_runtime::{Array, Key, Value};

pub fn functions(table: &mut Table) {
    functions::register(table);
    array_object::register(table);
    linked_list::register(table);
    // SplFileObject::fstat() works when fstat() is disabled.
    table.alias("__spl_fstat", "fstat");
}

/// Whether a property holds the state of an SPL class written in PHP, which
/// in PHP is no property at all.
pub(crate) fn is_state(key: &Key) -> bool {
    const CLASSES: [&[u8]; 7] = [
        b"ArrayObject",
        b"ArrayIterator",
        b"SplFixedArray",
        b"SplObjectStorage",
        b"SplHeap",
        b"SplPriorityQueue",
        b"SplDoublyLinkedList",
    ];
    const PROTECTED: &str = "cache callback children count csv ctor cur curs delim dflags encl entry ents esc escDefault \
        fflags file fileClass flags glob has hasCur hasKey hooks inIteration index infoClass it its key level line \
        lineNum maxDepth maxLine mode offset openMode path pos pregFlags ptr ready regex rflags states str stream subPath";
    let Key::Str(name) = key else { return false };
    match unmangle(name) {
        // What subclasses of the PHP source have to reach is declared protected.
        (Some(b"*"), name) => name.strip_prefix(b"__").is_some_and(|name| PROTECTED.split(' ').any(|p| p.as_bytes() == name)),
        (Some(class), _) => CLASSES.contains(&class),
        (None, _) => false,
    }
}

/// The properties of an object as PHP has them: without the state of an SPL
/// class, but if wanted with the elements of an `SplFixedArray`.
pub(crate) fn listed_properties(properties: Array, with_elements: bool) -> Array {
    if !properties.keys().any(is_state) {
        return properties;
    }
    let mut listed = Array::new();
    for (key, slot) in properties.iter() {
        match slot.get() {
            Value::Array(elements) if with_elements && matches!(key, Key::Str(k) if k.as_slice() == b"\0SplFixedArray\0data") => {
                for (index, element) in elements.iter() {
                    listed.set_slot(index.clone(), element.clone());
                }
            }
            _ if is_state(key) => {}
            _ => listed.set_slot(key.clone(), slot.clone()),
        }
    }
    listed
}

/// In the order in which the classes depend on each other.
pub fn preludes() -> Vec<&'static str> {
    vec![
        include_str!("debug.php"),
        include_str!("autoload.php"),
        include_str!("array.php"),
        include_str!("iterators.php"),
        include_str!("iterators_more.php"),
        include_str!("regex.php"),
        include_str!("lists.php"),
        include_str!("heap.php"),
        include_str!("fixed_array.php"),
        include_str!("object_storage.php"),
        include_str!("more.php"),
        include_str!("directory.php"),
        include_str!("file_object.php"),
    ]
}
