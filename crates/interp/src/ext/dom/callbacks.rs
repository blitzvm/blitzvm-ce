//! The PHP functions that XPath expressions may call, for `DOMXPath` and
//! `XSLTProcessor`.
//!
//! Follows `ext/dom/xpath_callbacks.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{wrap, NodeObject, NsObject};
use crate::builtin::Args;
use crate::control::Result;
use crate::interp::Interp;
use blitz_libxml::{valid_ncname, Call, Item, XPathValue};
use blitz_runtime::Value;
use std::cell::RefCell;
use std::rc::Rc;

/// Which functions `php:function` may name.
#[derive(Clone, Default)]
enum Allowed {
    #[default]
    None,
    All,
    /// By the name expressions use.
    Named(Vec<(Vec<u8>, Value)>),
}

#[derive(Clone, Default)]
pub struct Callbacks {
    allowed: RefCell<Allowed>,
    /// The functions of `registerPhpFunctionNS`: namespace, name, callable.
    custom: RefCell<Vec<(Vec<u8>, Vec<u8>, Value)>>,
}

impl Callbacks {
    /// `registerPHPFunctions`.
    pub fn register_functions(&self, interp: &Interp, args: &Args) -> Result<()> {
        let function = args.function.name.clone();
        let parameter = args.function.params.first().map_or_else(String::new, |p| p.name.clone());
        let invalid = |name: &[u8]| name.is_empty() || name.contains(&0);
        let check = |callable: &Value, what: &str| -> Result<()> {
            match interp.resolve_callable(callable)? {
                Ok(_) => Ok(()),
                Err(reason) => {
                    let reason = crate::builtin::callback_reason(callable, &reason);
                    Err(interp.type_error(format!("{function}(): Argument #1 (${parameter}) must be {what}, {reason}")))
                }
            }
        };
        let mut entries = Vec::new();
        match args.get(0) {
            Value::Null => {
                *self.allowed.borrow_mut() = Allowed::All;
                return Ok(());
            }
            Value::String(name) => {
                if invalid(&name) {
                    return Err(interp.value_error(format!("{function}(): Argument #1 (${parameter}) must be a valid callback name")));
                }
                let callable = Value::String(name.clone());
                check(&callable, "a callable")?;
                entries.push((name.to_vec(), callable));
            }
            _ => {
                for (key, value) in args.array(0).pairs() {
                    // `['name' => callable]` or a plain list of names.
                    let name = match &key {
                        blitz_runtime::Key::Str(name) => {
                            check(&value, "an array with valid callbacks as values")?;
                            name.to_vec()
                        }
                        blitz_runtime::Key::Int(_) => {
                            let name = interp.to_string(&value)?.to_vec();
                            check(&value, "an array with valid callbacks as values")?;
                            name
                        }
                    };
                    if invalid(&name) {
                        return Err(interp.value_error(format!(
                            "{function}(): Argument #1 (${parameter}) must be an array containing valid callback names"
                        )));
                    }
                    entries.push((name, value));
                }
            }
        }
        let mut allowed = self.allowed.borrow_mut();
        if let Allowed::Named(old) = &*allowed {
            let mut merged = old.clone();
            merged.retain(|(n, _)| !entries.iter().any(|(m, _)| m == n));
            merged.extend(entries);
            entries = merged;
        }
        *allowed = Allowed::Named(entries);
        Ok(())
    }

    /// `registerPHPFunctionNS`; `reserved` is the namespace of `php:function`.
    pub fn register_function(&self, interp: &Interp, args: &Args, reserved: &str) -> Result<()> {
        let function = args.function.name.clone();
        let (uri, name) = (args.str(0).to_vec(), args.str(1).to_vec());
        for (index, text, parameter) in [(1, &uri, "namespaceURI"), (2, &name, "name")] {
            if text.contains(&0) {
                return Err(interp.value_error(format!(
                    "{function}(): Argument #{index} (${parameter}) must not contain any null bytes"
                )));
            }
        }
        if uri == reserved.as_bytes() {
            return Err(interp.value_error(format!(
                "{function}(): Argument #1 ($namespaceURI) must not be \"{reserved}\" because it is reserved by PHP"
            )));
        }
        if !valid_ncname(&name) {
            return Err(interp.value_error(format!("{function}(): Argument #2 ($name) must be a valid callback name")));
        }
        let mut custom = self.custom.borrow_mut();
        custom.retain(|(u, n, _)| *u != uri || *n != name);
        custom.push((uri, name, args.get(2)));
        Ok(())
    }

    /// The namespaces and names of the functions of `register_function`.
    pub fn custom_names(&self) -> Vec<(Vec<u8>, Vec<u8>)> {
        self.custom.borrow().iter().map(|(uri, name, _)| (uri.clone(), name.clone())).collect()
    }

    /// Runs what an expression called.
    pub fn dispatch(&self, interp: &Interp, which: Call<'_>, values: Vec<XPathValue>) -> Result<Option<XPathValue>> {
        match which {
            Call::Php { .. } => self.call_php(interp, values),
            Call::Custom { uri, name } => {
                let found = self.custom.borrow().iter().find(|(u, n, _)| u == uri && n == name).map(|f| f.2.clone());
                match found {
                    Some(callable) => invoke(interp, &callable, values).map(Some),
                    None => Ok(None),
                }
            }
        }
    }

    /// Runs the PHP function an expression named.
    fn call_php(&self, interp: &Interp, mut values: Vec<XPathValue>) -> Result<Option<XPathValue>> {
        let allowed = self.allowed.borrow().clone();
        if matches!(allowed, Allowed::None) {
            return Err(interp.error("No callbacks were registered"));
        }
        if values.is_empty() {
            return Err(interp.error("Function name must be passed as the first argument"));
        }
        let XPathValue::String(name) = values.remove(0) else {
            return Err(interp.type_error("Handler name must be a string"));
        };
        let shown = String::from_utf8_lossy(&name).into_owned();
        let callable = match &allowed {
            Allowed::Named(list) => match list.iter().find(|(n, _)| *n == name) {
                Some((_, callable)) => callable.clone(),
                None => return Err(interp.error(format!("No callback handler \"{shown}\" registered"))),
            },
            _ => {
                let callable = Value::str(name);
                if let Err(reason) = interp.resolve_callable(&callable)? {
                    let reason = crate::builtin::callback_reason(&callable, &reason);
                    return Err(interp.error(format!("Invalid callback {shown}, {reason}")));
                }
                callable
            }
        };
        invoke(interp, &callable, values).map(Some)
    }
}

/// A value an expression gave, as PHP sees it.
pub(super) fn member(interp: &Interp, item: Item) -> Result<Value> {
    match item {
        Item::Node(node) => wrap(interp, &node),
        Item::Ns { ns, parent: Some(parent) } => {
            let object = interp.new_internal_object(b"DOMNameSpaceNode")?;
            object.set_internal(Rc::new(NsObject { ns, parent }));
            Ok(Value::Object(object))
        }
        Item::Ns { .. } => Ok(Value::Null),
    }
}

/// Calls a PHP function with the values of an expression.
fn invoke(interp: &Interp, callable: &Value, values: Vec<XPathValue>) -> Result<XPathValue> {
    let mut arguments = Vec::new();
    for value in values {
        arguments.push(match value {
            XPathValue::Bool(b) => Value::Bool(b),
            XPathValue::Number(n) => Value::Float(n),
            XPathValue::String(s) => Value::str(s),
            XPathValue::Nodes(items) => {
                let mut list = blitz_runtime::Array::new();
                for item in items {
                    list.push(member(interp, item)?);
                }
                Value::array(list)
            }
        });
    }
    Ok(match interp.call_value(callable, arguments)? {
        Value::Object(object) => match object.internal::<NodeObject>() {
            Some(node) => XPathValue::Nodes(vec![Item::Node(node.0.borrow().clone())]),
            None => return Err(interp.type_error("Only objects that are instances of DOM nodes can be converted to an XPath expression")),
        },
        Value::Bool(b) => XPathValue::Bool(b),
        other => XPathValue::String(interp.to_string(&other)?.to_vec()),
    })
}
