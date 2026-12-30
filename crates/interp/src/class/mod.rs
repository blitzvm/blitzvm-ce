//! Classes, interfaces, traits and enums as they exist at run time.

mod declare;
mod incomplete;
mod override_attribute;
pub use declare::namespace_of;
mod enums;
mod hooks;
mod inherit;
pub(crate) use inherit::Obligation;
pub mod lazy;
pub mod object;
pub mod property;
pub mod statics;
mod traits;

use crate::builtin::Builtin;
use crate::call::Function;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::{Cell, Str, Value};
use blitz_syntax::ast::{Attribute, ClassKind, Expr, Type, Visibility};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub struct Class {
    pub id: usize,
    pub name: Str,
    pub kind: ClassKind,
    pub is_abstract: bool,
    pub is_final: bool,
    pub is_readonly: bool,
    pub parent: Option<Rc<Class>>,
    /// Every interface the class implements, directly or not.
    pub interfaces: Vec<usize>,
    /// The traits named in the class body.
    pub traits: Vec<Str>,
    /// Methods of traits under other names: the alias and `Trait::method`.
    pub trait_aliases: Vec<(Str, Str)>,
    pub constants: IndexMap<Vec<u8>, Rc<ClassConstantInfo>>,
    /// Set once the first object has evaluated every constant.
    pub constants_evaluated: std::cell::Cell<bool>,
    /// The properties by name, static ones included.
    pub properties: IndexMap<Vec<u8>, Rc<PropertyInfo>>,
    /// The instance properties of a new object, in order. A parent's private
    /// property is here even when a property of the same name hides it.
    pub layout: Vec<Rc<PropertyInfo>>,
    pub statics: RefCell<HashMap<Vec<u8>, Cell>>,
    /// Keyed by lower-case name.
    pub methods: IndexMap<Vec<u8>, Rc<Method>>,
    pub attributes: Vec<Attribute>,
    pub file: Str,
    pub start_line: u32,
    pub end_line: u32,
    pub doc_comment: Option<Vec<u8>>,
    /// Declared by the interpreter itself.
    pub internal: bool,
    /// `stdClass` and `#[AllowDynamicProperties]`.
    pub allow_dynamic: bool,
    /// The scalar type of a backed enum's cases, "int" or "string".
    pub enum_backing: Option<&'static str>,
}

#[derive(Clone)]
pub enum ConstantState {
    /// Not evaluated yet: constants are evaluated when first used.
    Pending(Rc<Expr>),
    Evaluating,
    Done(Value),
}

pub struct ClassConstantInfo {
    pub name: Str,
    pub state: RefCell<ConstantState>,
    /// A constant expression is evaluating it.
    pub referenced: std::cell::Cell<bool>,
    pub visibility: Visibility,
    pub is_final: bool,
    pub is_case: bool,
    /// The declaring class.
    pub class_id: usize,
    pub type_: Option<Type>,
    pub attributes: Vec<Attribute>,
    pub doc_comment: Option<Vec<u8>>,
}

#[derive(Clone)]
pub struct PropertyInfo {
    pub name: Str,
    /// The key in an object's property table.
    pub key: Str,
    /// The declaring class.
    pub class_id: usize,
    pub visibility: Visibility,
    /// Who may write; differs from `visibility` for `private(set)` and friends.
    pub set_visibility: Visibility,
    pub is_static: bool,
    pub is_readonly: bool,
    pub is_final: bool,
    pub is_abstract: bool,
    pub type_: Option<Type>,
    /// Without a default, a typed property starts uninitialized and an
    /// untyped one as null.
    pub default: Option<Rc<Expr>>,
    pub get_hook: Option<Rc<Function>>,
    pub set_hook: Option<Rc<Function>>,
    /// A hooked property whose hooks never use a backing value.
    pub is_virtual: bool,
    pub attributes: Vec<Attribute>,
    pub doc_comment: Option<Vec<u8>>,
}

impl PropertyInfo {
    pub fn has_hooks(&self) -> bool {
        self.get_hook.is_some() || self.set_hook.is_some()
    }
}

#[derive(Clone)]
pub enum MethodBody {
    Code(Rc<Function>),
    /// Implemented in Rust; the receiver is the first argument's object.
    Native(Rc<Builtin>),
    Abstract(Rc<Function>),
}

#[derive(Clone)]
pub struct Method {
    pub name: Str,
    pub body: MethodBody,
    pub visibility: Visibility,
    pub is_static: bool,
    pub is_final: bool,
    /// The declaring class (the using class for a trait method).
    pub class_id: usize,
    /// What the prelude declares for a method implemented in Rust.
    pub declared: Option<Rc<Function>>,
}

impl Method {
    pub fn is_abstract(&self) -> bool {
        matches!(self.body, MethodBody::Abstract(_))
    }

    /// A static built-in method that, called on an object, acts on it.
    pub fn takes_object(&self) -> bool {
        matches!(&self.body, MethodBody::Native(b) if matches!(b.name.as_str(), "XMLReader::open" | "XMLReader::XML"))
    }

    pub fn function(&self) -> Option<&Rc<Function>> {
        match &self.body {
            MethodBody::Code(f) | MethodBody::Abstract(f) => Some(f),
            MethodBody::Native(_) => None,
        }
    }

    /// The signature and attributes the method is declared with, also where
    /// its body is in Rust.
    pub fn declaration(&self) -> Option<&Rc<Function>> {
        self.function().or(self.declared.as_ref())
    }
}

impl Class {
    pub fn lower_name(&self) -> Vec<u8> {
        self.name.to_ascii_lowercase()
    }

    pub fn name_str(&self) -> String {
        String::from_utf8_lossy(&self.name).into_owned()
    }

    /// `instanceof`: the class itself, an ancestor or an implemented interface.
    pub fn is_a(&self, other: usize) -> bool {
        self.id == other
            || self.interfaces.contains(&other)
            || self.parent.as_ref().is_some_and(|p| p.is_a(other))
    }

    pub fn method(&self, name: &[u8]) -> Option<&Rc<Method>> {
        self.methods.get(&name.to_ascii_lowercase())
    }

    pub fn is_interface(&self) -> bool {
        self.kind == ClassKind::Interface
    }

    pub fn is_enum(&self) -> bool {
        self.kind == ClassKind::Enum
    }

    pub fn kind_title(&self) -> &'static str {
        match self.kind {
            ClassKind::Class => "Class",
            ClassKind::Interface => "Interface",
            ClassKind::Trait => "Trait",
            ClassKind::Enum => "Enum",
        }
    }

    pub fn kind_word(&self) -> &'static str {
        match self.kind {
            ClassKind::Class => "class",
            ClassKind::Interface => "interface",
            ClassKind::Trait => "trait",
            ClassKind::Enum => "enum",
        }
    }
}

impl Interp {
    pub fn class(&self, id: usize) -> Rc<Class> {
        self.classes.borrow()[id].clone()
    }

    pub fn class_of(&self, object: &blitz_runtime::Object) -> Rc<Class> {
        self.class(object.class_id())
    }

    /// A class that is already declared.
    pub fn find_class(&self, name: &[u8]) -> Option<Rc<Class>> {
        let name = name.strip_prefix(b"\\").unwrap_or(name);
        let id = *self.class_names.borrow().get(&name.to_ascii_lowercase())?;
        Some(self.class(id))
    }

    /// A class by name, calling the autoloaders if it is missing.
    pub fn autoload_class(&self, name: &[u8]) -> Result<Option<Rc<Class>>> {
        let name = name.strip_prefix(b"\\").unwrap_or(name);
        if let Some(class) = self.find_class(name) {
            return Ok(Some(class));
        }
        let lower = name.to_ascii_lowercase();
        if self.autoloaders.borrow().is_empty() || !valid_class_name(name) || self.autoloading.borrow().contains(&lower) {
            return Ok(None);
        }
        self.autoloading.borrow_mut().push(lower.clone());
        let mut result = Ok(None);
        // A loader registered or removed by an earlier one counts already.
        let mut next = 0;
        loop {
            let Some((loader, _)) = self.autoloaders.borrow().get(next).cloned() else { break };
            next += 1;
            let argument = vec![crate::call::Passed::value(Value::str(name))];
            if let Err(e) = self.call_target(&loader, argument) {
                result = Err(e);
                break;
            }
            if let Some(class) = self.find_class(name) {
                result = Ok(Some(class));
                break;
            }
        }
        self.autoloading.borrow_mut().retain(|n| *n != lower);
        result
    }

    /// A class that must exist: `Class "X" not found`.
    pub fn require_class(&self, name: &[u8]) -> Result<Rc<Class>> {
        match self.autoload_class(name)? {
            Some(class) => Ok(class),
            None => Err(self.error(format!("Class \"{}\" not found", String::from_utf8_lossy(name)))),
        }
    }

    /// Adds a finished class under its name.
    pub fn register_class(&self, class: Class) -> Rc<Class> {
        let class = Rc::new(class);
        self.classes.borrow_mut()[class.id] = class.clone();
        self.class_names.borrow_mut().insert(class.lower_name(), class.id);
        class
    }
}

fn valid_class_name(name: &[u8]) -> bool {
    !name.is_empty()
        && !name[0].is_ascii_digit()
        && name.iter().all(|&b| b.is_ascii_alphanumeric() || b == b'_' || b == b'\\' || b >= 0x80)
}
