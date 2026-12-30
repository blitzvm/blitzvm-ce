//! C types: their sizes, layout and names.
//!
//! Follows php-src ext/ffi/ffi.c and ffi_parser.c (BSD-3-Clause, The PHP
//! Group and Contributors; see THIRD_PARTY_NOTICES.md).

use blitz_ffi::Layout;
use std::cell::RefCell;
use std::rc::Rc;

pub type Type = Rc<CType>;

#[derive(Debug)]
pub struct CType {
    pub kind: Kind,
    pub is_const: bool,
    /// The alignment a typedef asks for, if more than the kind's.
    pub asked: usize,
}

/// An integer's size in bytes and whether it has a sign.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Integer {
    pub size: usize,
    pub signed: bool,
}

#[derive(Debug)]
pub enum Kind {
    Void,
    Bool,
    Char,
    Int(Integer),
    Float,
    Double,
    LongDouble,
    Enum { tag: Option<String>, base: Integer },
    Pointer(Type),
    /// Without a length it is `[]`, or `[*]` when `variable`.
    Array { of: Type, length: Option<u64>, variable: bool },
    Record(Rc<Record>),
    Function(Rc<Function>),
}

/// A struct or union. It is incomplete until it is given a body.
#[derive(Debug)]
pub struct Record {
    pub tag: Option<String>,
    pub union: bool,
    pub body: RefCell<Option<Body>>,
}

#[derive(Debug)]
pub struct Body {
    pub fields: Vec<Field>,
    pub size: usize,
    pub align: usize,
    pub packed: bool,
}

#[derive(Debug, Clone)]
pub struct Field {
    pub name: String,
    pub type_: Type,
    pub offset: usize,
    /// For a bit field, its first bit after `offset` and its width.
    pub bits: Option<(usize, usize)>,
}

#[derive(Debug)]
pub struct Function {
    pub result: Type,
    pub params: Vec<Type>,
    pub variadic: bool,
}

pub fn of(kind: Kind) -> Type {
    Rc::new(CType { kind, is_const: false, asked: 0 })
}

/// The type with the alignment a declaration of it asked for.
pub fn aligned(type_: Type, asked: Option<usize>) -> Type {
    match asked {
        Some(asked) if asked > type_.align() => {
            Rc::new(CType { kind: copy(&type_.kind), is_const: type_.is_const, asked })
        }
        _ => type_,
    }
}

pub fn integer(size: usize, signed: bool) -> Type {
    of(Kind::Int(Integer { size, signed }))
}

pub fn pointer(to: Type) -> Type {
    of(Kind::Pointer(to))
}

pub fn constant(type_: &Type) -> Type {
    Rc::new(CType { kind: copy(&type_.kind), is_const: true, asked: type_.asked })
}

fn copy(kind: &Kind) -> Kind {
    match kind {
        Kind::Void => Kind::Void,
        Kind::Bool => Kind::Bool,
        Kind::Char => Kind::Char,
        Kind::Int(i) => Kind::Int(*i),
        Kind::Float => Kind::Float,
        Kind::Double => Kind::Double,
        Kind::LongDouble => Kind::LongDouble,
        Kind::Enum { tag, base } => Kind::Enum { tag: tag.clone(), base: *base },
        Kind::Pointer(to) => Kind::Pointer(to.clone()),
        Kind::Array { of, length, variable } => Kind::Array { of: of.clone(), length: *length, variable: *variable },
        Kind::Record(record) => Kind::Record(record.clone()),
        Kind::Function(function) => Kind::Function(function.clone()),
    }
}

impl CType {
    pub fn size(&self) -> usize {
        match &self.kind {
            Kind::Void => 1,
            Kind::Bool | Kind::Char => 1,
            Kind::Int(i) | Kind::Enum { base: i, .. } => i.size,
            Kind::Float => 4,
            Kind::Double => 8,
            Kind::LongDouble => 16,
            Kind::Pointer(_) => size_of::<usize>(),
            Kind::Array { of, length, .. } => of.size().saturating_mul(length.unwrap_or(0) as usize),
            Kind::Record(record) => record.body.borrow().as_ref().map_or(0, |b| b.size),
            Kind::Function(_) => 0,
        }
    }

    pub fn align(&self) -> usize {
        let natural = match &self.kind {
            Kind::Array { of, .. } => of.align(),
            Kind::Record(record) => record.body.borrow().as_ref().map_or(1, |b| b.align),
            Kind::Function(_) => 1,
            _ => self.size(),
        };
        natural.max(self.asked)
    }

    /// Whether the type's size is not known.
    pub fn incomplete(&self) -> bool {
        match &self.kind {
            Kind::Array { of, length, .. } => length.is_none() || of.incomplete(),
            Kind::Record(record) => record.body.borrow().is_none(),
            // Declared and not yet given its values.
            Kind::Enum { base, .. } => base.size == 0,
            _ => false,
        }
    }

    pub fn is_integer(&self) -> bool {
        matches!(self.kind, Kind::Int(_) | Kind::Enum { .. } | Kind::Bool | Kind::Char)
    }

    /// As `zend_ffi_ctype_name` writes it.
    pub fn name(&self) -> String {
        let mut text = String::new();
        let mut pointer = false;
        let mut type_ = self;
        let base = loop {
            match &type_.kind {
                Kind::Void => break "void".to_string(),
                Kind::Bool => break "bool".to_string(),
                Kind::Char => break "char".to_string(),
                Kind::Float => break "float".to_string(),
                Kind::Double => break "double".to_string(),
                Kind::LongDouble => break "long double".to_string(),
                Kind::Int(i) => break format!("{}int{}_t", if i.signed { "" } else { "u" }, i.size * 8),
                Kind::Enum { tag, .. } => break format!("enum {}", tag.as_deref().unwrap_or("<anonymous>")),
                Kind::Record(record) => {
                    let word = if record.union { "union" } else { "struct" };
                    break format!("{word} {}", record.tag.as_deref().unwrap_or("<anonymous>"));
                }
                Kind::Pointer(to) => {
                    text.insert(0, '*');
                    pointer = true;
                    type_ = to;
                }
                Kind::Function(function) => {
                    if pointer {
                        pointer = false;
                        text = format!("({text})");
                    }
                    text.push_str("()");
                    type_ = &function.result;
                }
                Kind::Array { of, length, variable } => {
                    if pointer {
                        pointer = false;
                        text = format!("({text})");
                    }
                    match length {
                        _ if *variable => text.push_str("[*]"),
                        Some(n) => text.push_str(&format!("[{n}]")),
                        None => text.push_str("[]"),
                    }
                    type_ = of;
                }
            }
        };
        base + &text
    }

    /// The `FFI\CType::TYPE_*` number.
    pub fn kind_number(&self) -> i64 {
        match &self.kind {
            Kind::Void => 0,
            Kind::Float => 1,
            Kind::Double => 2,
            Kind::LongDouble => 3,
            Kind::Int(i) => {
                let step = match i.size {
                    1 => 0,
                    2 => 2,
                    4 => 4,
                    _ => 6,
                };
                4 + step + i.signed as i64
            }
            Kind::Enum { .. } => 12,
            Kind::Bool => 13,
            Kind::Char => 14,
            Kind::Pointer(_) => 15,
            Kind::Function(_) => 16,
            Kind::Array { .. } => 17,
            Kind::Record(_) => 18,
        }
    }

    /// The `FFI\CType::ATTR_*` bits.
    pub fn attributes(&self) -> i64 {
        let mut bits = self.is_const as i64;
        match &self.kind {
            Kind::Function(function) if function.variadic => bits |= 4,
            Kind::Array { length: None, variable, .. } => bits |= if *variable { 16 } else { 8 },
            Kind::Record(record) => {
                if record.union {
                    bits |= 32;
                }
                match record.body.borrow().as_ref() {
                    None => bits |= 2,
                    Some(body) if body.packed => bits |= 64,
                    Some(_) => {}
                }
            }
            _ => {}
        }
        bits
    }

    /// How a value of the type is passed, or `None` if it cannot be
    /// (`zend_ffi_get_type`).
    pub fn layout(&self) -> Option<Layout> {
        Some(match &self.kind {
            Kind::Void => Layout::Void,
            Kind::Bool => Layout::Unsigned(1),
            Kind::Char => Layout::Signed(1),
            Kind::Int(i) | Kind::Enum { base: i, .. } => {
                if i.signed {
                    Layout::Signed(i.size)
                } else {
                    Layout::Unsigned(i.size)
                }
            }
            Kind::Float => Layout::Float,
            Kind::Double => Layout::Double,
            Kind::LongDouble => Layout::LongDouble,
            Kind::Pointer(_) => Layout::Pointer,
            Kind::Array { .. } | Kind::Function(_) => return None,
            Kind::Record(record) => {
                let body = record.body.borrow();
                let body = body.as_ref()?;
                if record.union || body.packed || body.fields.iter().any(|f| f.bits.is_some()) {
                    return None;
                }
                let mut fields = Vec::new();
                for field in &body.fields {
                    flatten(&field.type_, &mut fields)?;
                }
                let layout = Layout::Struct(fields);
                // An alignment asked for beyond the fields' is not passed on.
                if blitz_ffi::size_of(&layout) != body.size {
                    return None;
                }
                layout
            }
        })
    }
}

/// An array inside a struct is passed as so many members.
fn flatten(type_: &CType, into: &mut Vec<Layout>) -> Option<()> {
    match &type_.kind {
        Kind::Array { of, length, .. } => {
            for _ in 0..(*length)?.min(4096) {
                flatten(of, into)?;
            }
        }
        _ => into.push(type_.layout()?),
    }
    Some(())
}

/// Whether a value of `from` may be stored where `to` is declared
/// (`zend_ffi_is_compatible_type`).
pub fn compatible(to: &Type, from: &Type) -> bool {
    let (mut to, mut from) = (to, from);
    loop {
        if Rc::ptr_eq(to, from) {
            return true;
        }
        match (&to.kind, &from.kind) {
            (Kind::Int(a), Kind::Int(b)) => return a == b,
            (Kind::Void, Kind::Void)
            | (Kind::Bool, Kind::Bool)
            | (Kind::Char, Kind::Char)
            | (Kind::Float, Kind::Float)
            | (Kind::Double, Kind::Double)
            | (Kind::LongDouble, Kind::LongDouble) => return true,
            (Kind::Enum { base: a, .. }, Kind::Enum { base: b, .. }) => return a == b,
            (Kind::Record(a), Kind::Record(b)) => return Rc::ptr_eq(a, b),
            (Kind::Pointer(a), Kind::Pointer(b)) => {
                if matches!(a.kind, Kind::Void) || matches!(b.kind, Kind::Void) {
                    return true;
                }
                (to, from) = (a, b);
            }
            (Kind::Pointer(a), Kind::Array { of: b, .. }) => {
                if matches!(a.kind, Kind::Void) {
                    return true;
                }
                (to, from) = (a, b);
            }
            (Kind::Array { of: a, length: n, .. }, Kind::Array { of: b, length: m, .. }) => {
                if n.is_some_and(|n| n != 0) && n != m {
                    return false;
                }
                (to, from) = (a, b);
            }
            (Kind::Function(a), Kind::Function(b)) => {
                return a.variadic == b.variadic
                    && a.params.len() == b.params.len()
                    && compatible(&a.result, &b.result)
                    && a.params.iter().zip(&b.params).all(|(x, y)| compatible(x, y));
            }
            _ => return false,
        }
    }
}
