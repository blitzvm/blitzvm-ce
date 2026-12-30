//! What may be done with an object of a class that was not there when it was
//! unserialized: nothing but to look at it as a whole. Follows php-src
//! ext/standard/incomplete_class.c.

use crate::control::Unwind;
use crate::interp::Interp;
use blitz_runtime::{Object, Value};

impl Interp {
    /// What PHP says about using `object`, if it is one of these.
    fn incomplete_message(&self, object: &Object, what: &str) -> Option<String> {
        if self.class_of(object).name.as_slice() != b"__PHP_Incomplete_Class" {
            return None;
        }
        let name = match object.props.borrow().get_str("__PHP_Incomplete_Class_Name") {
            Some(Value::String(name)) => String::from_utf8_lossy(&name).into_owned(),
            _ => "unknown".to_string(),
        };
        Some(format!(
            "The script tried to {what} on an incomplete object. Please ensure that the class definition \
             \"{name}\" of the object you are trying to operate on was loaded _before_ unserialize() gets \
             called or provide an autoloader to load the class definition"
        ))
    }

    /// Changing a property, or calling a method, is an Error.
    pub(crate) fn refuse_incomplete(&self, object: &Object, what: &str) -> Result<(), Unwind> {
        match self.incomplete_message(object, what) {
            Some(message) => Err(self.error(message)),
            None => Ok(()),
        }
    }

    /// Reading a property only warns, and finds nothing.
    pub(crate) fn warns_incomplete(&self, object: &Object) -> Result<bool, Unwind> {
        let Some(message) = self.incomplete_message(object, "access a property") else {
            return Ok(false);
        };
        let function = self.stack.borrow().last().map(|entry| entry.function.clone());
        let function = function.map_or_else(|| "main".to_string(), |f| String::from_utf8_lossy(&f).into_owned());
        self.warning(format!("{function}(): {message}"))?;
        Ok(true)
    }
}
