use crate::array::Array;
use crate::object::Object;
use crate::resource::Resource;
use std::cell::RefCell;
use std::rc::Rc;

/// A PHP string: bytes, shared until written.
pub type Str = Rc<Vec<u8>>;

/// A storage location that several names can share: what a variable is, and
/// what `&` references point to.
pub type Cell = Rc<RefCell<Value>>;

#[derive(Clone, Default)]
pub enum Value {
    /// A typed property that has not been given a value yet. It never leaves
    /// the object that holds it.
    Uninit,
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(Str),
    Array(Rc<Array>),
    Object(Object),
    Resource(Rc<Resource>),
}

impl Value {
    pub fn str(bytes: impl Into<Vec<u8>>) -> Value {
        Value::String(Rc::new(bytes.into()))
    }

    pub fn array(array: Array) -> Value {
        Value::Array(Rc::new(array))
    }

    pub fn cell(self) -> Cell {
        Rc::new(RefCell::new(self))
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null | Value::Uninit)
    }

    /// The name used in messages such as "must be of type int, string given".
    /// Objects give their class name.
    pub fn type_name(&self) -> String {
        match self {
            Value::Uninit | Value::Null => "null".into(),
            Value::Bool(true) => "true".into(),
            Value::Bool(false) => "false".into(),
            Value::Int(_) => "int".into(),
            Value::Float(_) => "float".into(),
            Value::String(_) => "string".into(),
            Value::Array(_) => "array".into(),
            // Messages end an anonymous class's name at its NUL byte.
            Value::Object(object) => {
                let name = object.class_name();
                String::from_utf8_lossy(name.split(|&b| b == 0).next().unwrap_or_default()).into_owned()
            }
            Value::Resource(_) => "resource".into(),
        }
    }

    /// `gettype()`'s name.
    pub fn gettype_name(&self) -> &'static str {
        match self {
            Value::Uninit | Value::Null => "NULL",
            Value::Bool(_) => "boolean",
            Value::Int(_) => "integer",
            Value::Float(_) => "double",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
            Value::Resource(resource) if resource.is_closed() => "resource (closed)",
            Value::Resource(_) => "resource",
        }
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}

impl From<i64> for Value {
    fn from(i: i64) -> Value {
        Value::Int(i)
    }
}

impl From<f64> for Value {
    fn from(f: f64) -> Value {
        Value::Float(f)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::str(s.as_bytes())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::str(s.into_bytes())
    }
}

impl From<Vec<u8>> for Value {
    fn from(s: Vec<u8>) -> Value {
        Value::str(s)
    }
}

impl From<&[u8]> for Value {
    fn from(s: &[u8]) -> Value {
        Value::str(s)
    }
}

impl From<Array> for Value {
    fn from(a: Array) -> Value {
        Value::array(a)
    }
}

impl From<Object> for Value {
    fn from(o: Object) -> Value {
        Value::Object(o)
    }
}
