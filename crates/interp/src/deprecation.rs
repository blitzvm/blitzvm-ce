//! `#[\Deprecated]` and `#[\NoDiscard]` on what a script declares: the message
//! each use raises.

use crate::call::callable::Target;
use crate::call::closure::{ClosureCode, ClosureData};
use crate::call::{Function, Passed};
use crate::class::{Class, ClassConstantInfo};
use crate::control::Result;
use crate::errors::{E_USER_DEPRECATED, E_USER_WARNING};
use crate::interp::Interp;
use blitz_runtime::{Key, Value};
use blitz_syntax::ast::{ArgumentKind, Attribute};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

/// The constants whose message is being worked out: one that names itself
/// there is not reported again.
#[derive(Default)]
struct Reporting(RefCell<HashSet<Vec<u8>>>);

fn written<'a>(attributes: &'a [Attribute], name: &str) -> Option<&'a Attribute> {
    attributes.iter().find(|a| a.name.resolved.eq_ignore_ascii_case(name.as_bytes()))
}

impl Interp {
    /// The arguments of an attribute as a call passes them.
    pub(crate) fn attribute_passed(&self, attribute: &Attribute, class: Option<usize>) -> Result<Vec<Passed>> {
        let mut passed = Vec::new();
        for argument in attribute.arguments.iter().flatten() {
            let (name, expr) = match &argument.kind {
                ArgumentKind::Positional(value) => (None, value),
                ArgumentKind::Named { name, value } => (Some(Rc::new(name.name.clone())), value),
                _ => continue,
            };
            let value = self.evaluate_unframed(expr, class)?;
            passed.push(Passed { name, ..Passed::value(value) });
        }
        Ok(passed)
    }

    /// The `$message` and `$since` an attribute was given. Anything else
    /// than strings and nulls goes through the attribute's constructor, which
    /// converts it or throws (get_deprecation_suffix_from_attribute in
    /// zend_API.c).
    fn attribute_texts(&self, attribute: &Attribute, class: Option<usize>) -> Result<(Vec<u8>, Vec<u8>)> {
        let parameters: [&str; 2] = ["message", "since"];
        let passed = self.attribute_passed(attribute, class)?;
        let mut values = [Value::Null, Value::Null];
        for (position, argument) in passed.iter().enumerate() {
            let index = match &argument.name {
                Some(name) => parameters.iter().position(|p| p.as_bytes() == &name[..]),
                None => Some(position),
            };
            if let Some(slot) = index.and_then(|i| values.get_mut(i)) {
                *slot = argument.slot().get();
            }
        }
        let plain = values.iter().all(|v| matches!(v, Value::Null | Value::String(_)));
        if !plain && let Some(owner) = self.find_class(&attribute.name.resolved) {
            let object = self.construct_passing(&owner, passed)?;
            for (value, name) in values.iter_mut().zip(parameters) {
                *value = object.props.borrow().get(&Key::from(name)).unwrap_or_default();
            }
        }
        let [message, since] = values.map(|value| match value {
            Value::String(s) => s.to_vec(),
            _ => Vec::new(),
        });
        Ok((message, since))
    }

    /// Reports the use of something declared `#[\Deprecated]`.
    fn report_deprecated(&self, what: Vec<u8>, attributes: &[Attribute], class: Option<usize>) -> Result<()> {
        let Some(attribute) = written(attributes, "Deprecated") else {
            return Ok(());
        };
        if !self.state::<Reporting>().0.borrow_mut().insert(what.clone()) {
            return Ok(());
        }
        let texts = self.attribute_texts(attribute, class);
        self.state::<Reporting>().0.borrow_mut().remove(&what);
        let (message, since) = texts?;
        let mut text = what;
        text.extend_from_slice(b" is deprecated");
        for (separator, part) in [(" since ", since), (", ", message)] {
            if !part.is_empty() {
                text.extend_from_slice(separator.as_bytes());
                text.extend_from_slice(&part);
            }
        }
        self.diagnose(E_USER_DEPRECATED, &text)
    }

    /// How messages name a function: `function f()` or `method C::m()`.
    fn function_words(&self, function: &Function, method: &str, plain: &str) -> Vec<u8> {
        let mut words = Vec::new();
        match function.class {
            Some(class) => {
                words.extend_from_slice(method.as_bytes());
                words.push(b' ');
                words.extend_from_slice(&self.class(class).name);
                words.extend_from_slice(b"::");
            }
            None => {
                words.extend_from_slice(plain.as_bytes());
                words.push(b' ');
            }
        }
        words.extend_from_slice(&function.name);
        words.extend_from_slice(b"()");
        words
    }

    pub(crate) fn check_deprecated_function(&self, function: &Function) -> Result<()> {
        self.check_deprecated_call(function, None)
    }

    /// `called` is the name written where a magic method answers for it.
    pub(crate) fn check_deprecated_call(&self, function: &Function, called: Option<&[u8]>) -> Result<()> {
        if function.decl.attributes.is_empty() {
            return Ok(());
        }
        let mut what = self.function_words(function, "Method", "Function");
        if let Some(called) = called {
            what.truncate(what.len() - function.name.len() - 2);
            what.extend_from_slice(called);
            what.extend_from_slice(b"()");
        }
        self.report_deprecated(what, &function.decl.attributes, function.class)
    }

    /// For a call whose result is thrown away.
    /// `called` is the name written where a magic method answers for it.
    pub(crate) fn check_discarded(&self, function: &Function, called: Option<&[u8]>) -> Result<()> {
        let Some(attribute) = written(&function.decl.attributes, "NoDiscard") else {
            return Ok(());
        };
        let (message, _) = self.attribute_texts(attribute, function.class)?;
        let mut text = b"The return value of ".to_vec();
        let mut words = self.function_words(function, "method", "function");
        if let Some(called) = called {
            words.truncate(words.len() - function.name.len() - 2);
            words.extend_from_slice(called);
            words.extend_from_slice(b"()");
        }
        text.extend(words);
        text.extend_from_slice(b" should either be used or intentionally ignored by casting it as (void)");
        if !message.is_empty() {
            text.extend_from_slice(b", ");
            text.extend_from_slice(&message);
        }
        self.diagnose(E_USER_WARNING, &text)
    }

    /// The same for whatever is called, when its code is not at hand: a
    /// closure made of a callable, a magic method, a built-in method.
    pub(crate) fn check_discarded_target(&self, target: &Target) -> Result<()> {
        match target {
            Target::Function(function) => self.check_discarded(function, None),
            Target::Method { method, .. } => match method.declaration() {
                Some(function) => self.check_discarded(function, None),
                None => Ok(()),
            },
            Target::Magic { method, name, .. } => match method.function() {
                Some(function) => self.check_discarded(function, Some(name)),
                None => Ok(()),
            },
            Target::Closure(object) => match object.internal::<ClosureData>().map(|c| c.code.clone()) {
                Some(ClosureCode::Code(function)) => self.check_discarded(&function, None),
                Some(ClosureCode::Target(target)) => self.check_discarded_target(&target),
                None => Ok(()),
            },
            Target::Builtin(_) => Ok(()),
        }
    }

    pub(crate) fn check_deprecated_class_constant(&self, info: &ClassConstantInfo) -> Result<()> {
        if info.attributes.is_empty() {
            return Ok(());
        }
        let mut what = if info.is_case { b"Enum case ".to_vec() } else { b"Constant ".to_vec() };
        // The class that declares it, however it was reached.
        what.extend_from_slice(&self.class(info.class_id).name);
        what.extend_from_slice(b"::");
        what.extend_from_slice(&info.name);
        self.report_deprecated(what, &info.attributes, Some(info.class_id))
    }

    pub(crate) fn check_deprecated_constant(&self, name: &[u8], attributes: &[Attribute]) -> Result<()> {
        let mut what = b"Constant ".to_vec();
        what.extend_from_slice(name);
        self.report_deprecated(what, attributes, None)
    }

    pub(crate) fn check_deprecated_trait(&self, used: &Class, by: &Class) -> Result<()> {
        if used.attributes.is_empty() {
            return Ok(());
        }
        let mut what = b"Trait ".to_vec();
        what.extend_from_slice(&used.name);
        what.extend_from_slice(b" used by ");
        what.extend_from_slice(&by.name);
        self.report_deprecated(what, &used.attributes, Some(used.id))
    }
}
