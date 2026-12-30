//! Names PHP reserves or deprecates.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::context::{Check, Checker, text};

/// `reserved_class_names` in zend_compile.c.
const RESERVED: &[&str] = &[
    "bool", "false", "float", "int", "null", "parent", "self", "static", "string", "true", "void", "never",
    "iterable", "object", "mixed", "array", "callable",
];

/// The part after the last `\\`.
pub fn unqualified(name: &[u8]) -> &[u8] {
    name.rsplit(|&b| b == b'\\').next().unwrap_or(name)
}

pub fn is_reserved_class_name(name: &[u8]) -> bool {
    let name = unqualified(name);
    RESERVED.iter().any(|r| name.eq_ignore_ascii_case(r.as_bytes()))
}

impl Checker {
    /// `self`, `parent` and `static` need a class around them, where that can
    /// be known at compile time.
    pub fn valid_class_reference(&self, word: &str) -> Check {
        if !self.scope_known() {
            return Ok(());
        }
        match &self.class {
            None => self.fail(format!("Cannot use \"{word}\" when no class scope is active")),
            Some(class) if word == "parent" && class.parent.is_none() => {
                self.fail("Cannot use \"parent\" when current class scope has no parent")
            }
            Some(_) => Ok(()),
        }
    }

    /// `zend_assert_valid_class_name`: `kind` is "a class name" and so on.
    pub fn valid_class_name(&mut self, name: &[u8], kind: &str) -> Check {
        if is_reserved_class_name(name) {
            return self.fail(format!("Cannot use \"{}\" as {kind} as it is reserved", text(name)));
        }
        if let Some((word, since)) = crate::constants::retiring_word(name) {
            self.deprecated(format!("Using \"{word}\" as {kind} is deprecated since {since}"));
        }
        Ok(())
    }
}
