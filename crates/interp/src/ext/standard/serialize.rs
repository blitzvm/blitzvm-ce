//! `serialize` and `unserialize`.
//!
//! Close translation of PHP 8.6's `ext/standard/var.c` (serialize, the
//! options of unserialize) and `ext/standard/var_unserializer.re` (the
//! format). Source: php-src; authors: The PHP Group and Contributors, Sascha
//! Schumann and others; licence: Modified BSD (BSD-3-Clause), see
//! THIRD_PARTY_NOTICES.md.

mod read;
mod read_object;
mod shared;
mod write;
mod write_object;

pub use read::{unserialize_stored, with_one_numbering, Sequence};
pub use read::unserialize as unserialize_value;
pub use read::unserialize_as;
pub use write::{serialize as serialize_value, serialize_kept, serialize_members, with_one_written_numbering};

use crate::builtin::{Args, Table};
use crate::class::Class;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::Value;

/// The class of an object whose own class could not be used.
const INCOMPLETE_CLASS: &[u8] = b"__PHP_Incomplete_Class";
/// The property of such an object that keeps the original class name.
const INCOMPLETE_NAME: &[u8] = b"__PHP_Incomplete_Class_Name";
/// The members that keep the payload of `C:` and the case of `E:` when no
/// class is looked up.
const INCOMPLETE_SERIALIZED: &[u8] = b"__PHP_Incomplete_Class_Serialized";
const INCOMPLETE_ENUM_CASE: &[u8] = b"__PHP_Incomplete_Enum_Case";

/// Built-in classes whose state can be neither written nor read back.
fn not_serializable(interp: &Interp, class: &Class) -> bool {
    const FINAL: [&[u8]; 12] = [
        b"Closure",
        b"Directory",
        b"Generator",
        b"WeakReference",
        b"WeakMap",
        b"SensitiveParameterValue",
        b"Random\\Engine\\Secure",
        b"GdImage",
        b"GdFont",
        b"Io\\Poll\\Context",
        b"Io\\Poll\\Watcher",
        b"StreamPollHandle",
    ];
    (class.internal && FINAL.contains(&class.name.as_slice()))
        || interp.is_reflector(class)
        || interp.instance_of_name(class.id, b"PDO")
        || interp.instance_of_name(class.id, b"PDOStatement")
        || interp.instance_of_name(class.id, b"PDORow")
        || interp.instance_of_name(class.id, b"CURLFile")
        || interp.instance_of_name(class.id, b"XMLParser")
        // User classes that extend the file classes are refused too.
        || interp.instance_of_name(class.id, b"SplFileInfo")
        || interp.instance_of_name(class.id, b"XMLWriter")
        // Those of intl hold ICU's objects.
        || interp.instance_of_name(class.id, b"Collator")
        || interp.instance_of_name(class.id, b"NumberFormatter")
        || interp.instance_of_name(class.id, b"IntlDateFormatter")
        || interp.instance_of_name(class.id, b"MessageFormatter")
        || interp.instance_of_name(class.id, b"Transliterator")
        || interp.instance_of_name(class.id, b"Spoofchecker")
        || interp.instance_of_name(class.id, b"ResourceBundle")
        || interp.instance_of_name(class.id, b"UConverter")
        || interp.instance_of_name(class.id, b"IntlTimeZone")
        || interp.instance_of_name(class.id, b"IntlIterator")
        || interp.instance_of_name(class.id, b"IntlCalendar")
        || interp.instance_of_name(class.id, b"IntlBreakIterator")
        || ["IntlListFormatter", "IntlNumberRangeFormatter", "IntlDatePatternGenerator"]
            .iter()
            .any(|name| interp.instance_of_name(class.id, name.as_bytes()))
}

/// The stand-in class, declared before every script.
pub const PRELUDE: &str = "<?php #[AllowDynamicProperties] final class __PHP_Incomplete_Class {}";

pub fn register(table: &mut Table) {
    table.add("serialize", serialize);
    table.add("unserialize", unserialize);
}

fn serialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    Ok(Value::str(write::serialize(interp, &args.get(0))?))
}

fn unserialize(interp: &Interp, args: &mut Args) -> Result<Value> {
    let data = args.str(0);
    read::unserialize(interp, &data, &args.array(1))
}
