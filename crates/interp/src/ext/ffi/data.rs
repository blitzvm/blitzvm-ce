//! C data: the memory a `FFI\CData` stands for and how PHP values go into it
//! and come out of it.
//!
//! Follows php-src ext/ffi/ffi.c (BSD-3-Clause, The PHP Group and
//! Contributors; see THIRD_PARTY_NOTICES.md).

use super::calls;
use super::types::{self, Field, Integer, Kind, Type};
use crate::control::{Result, Unwind};
use crate::interp::Interp;
use blitz_ffi::memory;
use blitz_runtime::{Value, convert};
use blitz_syntax::ast::CastKind;
use std::cell::Cell;
use std::rc::Rc;

/// Memory made here, or a note that it has been freed.
pub struct Block {
    address: Cell<usize>,
    /// Whether it goes with its last `CData`.
    owned: bool,
}

impl Block {
    pub fn new(size: usize, owned: bool) -> Rc<Block> {
        Rc::new(Block { address: Cell::new(memory::allocate(size)), owned })
    }

    pub fn address(&self) -> usize {
        self.address.get()
    }

    pub fn release(&self) {
        memory::release(self.address.replace(0));
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        if self.owned {
            self.release();
        }
    }
}

/// What a `FFI\CData` object holds.
#[derive(Clone)]
pub struct Data {
    pub type_: Type,
    pub address: usize,
    /// The memory made here that `address` is in.
    pub block: Option<Rc<Block>>,
    /// Whether the memory goes with this object (`ZEND_FFI_FLAG_OWNED`).
    pub owned: bool,
    /// Copies of PHP strings that a pointer may point into.
    pub keep: Vec<Rc<Block>>,
}

impl Data {
    /// New zeroed memory for a value of the type.
    pub fn new(type_: Type, owned: bool) -> Data {
        let block = Block::new(type_.size(), owned);
        Data { type_, address: block.address(), block: Some(block), owned, keep: Vec::new() }
    }

    /// A pointer of its own holding `to`.
    pub fn pointer(type_: Type, to: usize) -> Data {
        let data = Data { owned: false, ..Data::new(type_, true) };
        memory::write(data.address, &to.to_ne_bytes());
        data
    }

    /// A part of this one.
    pub fn view(&self, type_: Type, address: usize) -> Data {
        Data { type_, address, block: self.block.clone(), owned: false, keep: self.keep.clone() }
    }

    /// The address, unless the memory has been freed.
    pub fn live(&self, interp: &Interp) -> Result<usize> {
        if self.address == 0 || self.block.as_ref().is_some_and(|b| b.address() == 0) {
            return Err(error(interp, "Use after free()"));
        }
        Ok(self.address)
    }
}

pub fn error(interp: &Interp, message: impl AsRef<[u8]>) -> Unwind {
    interp.throw_new("FFI\\Exception", message)
}

pub fn object(interp: &Interp, data: Data) -> Result<Value> {
    let object = interp.new_internal_object(b"FFI\\CData")?;
    object.set_internal(Rc::new(data));
    object.set_order(super::objects::order);
    Ok(Value::Object(object))
}

pub fn of(value: &Value) -> Option<Rc<Data>> {
    match value {
        Value::Object(object) => object.internal::<Data>(),
        _ => None,
    }
}

/// The address a pointer at `address` holds.
pub fn load_pointer(address: usize) -> usize {
    let mut bytes = [0; size_of::<usize>()];
    bytes.copy_from_slice(&memory::read(address, size_of::<usize>()));
    usize::from_ne_bytes(bytes)
}

fn load_integer(address: usize, integer: Integer) -> i64 {
    let mut bytes = [0u8; 8];
    let size = integer.size.min(8);
    bytes[..size].copy_from_slice(&memory::read(address, size));
    let value = i64::from_le_bytes(bytes);
    if integer.signed && size < 8 { (value << (64 - size * 8)) >> (64 - size * 8) } else { value }
}

/// The nearest `double` to the 80-bit value of x86.
fn long_double(bytes: &[u8]) -> f64 {
    if cfg!(not(target_arch = "x86_64")) {
        return 0.0;
    }
    let mut low = [0; 8];
    low.copy_from_slice(&bytes[..8]);
    let mantissa = u64::from_le_bytes(low);
    let high = u16::from_le_bytes([bytes[8], bytes[9]]);
    let exponent = (high & 0x7fff) as i32;
    let value = if exponent == 0x7fff {
        if mantissa << 1 == 0 { f64::INFINITY } else { f64::NAN }
    } else {
        libm::ldexp(mantissa as f64, exponent - 16383 - 63)
    };
    if high & 0x8000 != 0 { -value } else { value }
}

fn long_double_bytes(value: f64) -> [u8; 16] {
    let mut bytes = [0; 16];
    if cfg!(not(target_arch = "x86_64")) {
        return bytes;
    }
    let bits = value.to_bits();
    let exponent = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1 << 52) - 1);
    let (exponent, mantissa) = match exponent {
        0x7ff => (0x7fff, (1u64 << 63) | (fraction << 11)),
        0 if fraction == 0 => (0, 0),
        0 => {
            let shift = fraction.leading_zeros();
            (16383 - 1022 - (shift as i32 - 11), fraction << shift)
        }
        e => (e - 1023 + 16383, (1u64 << 63) | (fraction << 11)),
    };
    let high = exponent as u16 | (((bits >> 63) as u16) << 15);
    bytes[..8].copy_from_slice(&mantissa.to_le_bytes());
    bytes[8..10].copy_from_slice(&high.to_le_bytes());
    bytes
}

/// The PHP value of a number, a boolean or a character.
pub fn scalar(type_: &Type, address: usize) -> Option<Value> {
    Some(match &type_.kind {
        Kind::Bool => Value::Bool(memory::read(address, 1)[0] != 0),
        Kind::Char => Value::str(memory::read(address, 1)),
        Kind::Int(i) | Kind::Enum { base: i, .. } => Value::Int(load_integer(address, *i)),
        Kind::Float => {
            let mut bytes = [0; 4];
            bytes.copy_from_slice(&memory::read(address, 4));
            Value::Float(f32::from_le_bytes(bytes) as f64)
        }
        Kind::Double => {
            let mut bytes = [0; 8];
            bytes.copy_from_slice(&memory::read(address, 8));
            Value::Float(f64::from_le_bytes(bytes))
        }
        Kind::LongDouble => Value::Float(long_double(&memory::read(address, 16))),
        _ => return None,
    })
}

/// What reading a value of `type_` at `address` gives
/// (`zend_ffi_cdata_to_zval`): a PHP value for scalars, else a `CData`.
pub fn read(interp: &Interp, data: &Data, type_: &Type, address: usize) -> Result<Value> {
    if let Some(value) = scalar(type_, address) {
        return Ok(value);
    }
    if let Kind::Pointer(to) = &type_.kind {
        let target = load_pointer(address);
        if target == 0 {
            return Ok(Value::Null);
        }
        if (type_.is_const || to.is_const) && matches!(to.kind, Kind::Char) {
            return Ok(Value::str(memory::c_string(target)));
        }
        let mut copy = Data::pointer(type_.clone(), target);
        copy.keep = data.keep.clone();
        return object(interp, copy);
    }
    object(interp, data.view(type_.clone(), address))
}

pub fn read_bit_field(data_address: usize, field: &Field, first: usize, width: usize) -> Value {
    let length = (first + width).div_ceil(8);
    let mut bytes = [0u8; 16];
    bytes[..length].copy_from_slice(&memory::read(data_address + field.offset, length));
    let mut value = (u128::from_le_bytes(bytes) >> first) as u64;
    if width < 64 {
        value &= (1 << width) - 1;
        let signed = matches!(field.type_.kind, Kind::Int(Integer { signed: true, .. }) | Kind::Char);
        if signed && value >> (width - 1) != 0 {
            value |= !0 << width;
        }
    }
    Value::Int(value as i64)
}

pub fn write_bit_field(data_address: usize, field: &Field, first: usize, width: usize, value: &Value) {
    let length = (first + width).div_ceil(8);
    let address = data_address + field.offset;
    let mut bytes = [0u8; 16];
    bytes[..length].copy_from_slice(&memory::read(address, length));
    let mask = (if width < 64 { (1u128 << width) - 1 } else { u64::MAX as u128 }) << first;
    let new = ((convert::to_int(value) as u64 as u128) << first) & mask;
    let joined = (u128::from_le_bytes(bytes) & !mask) | new;
    memory::write(address, &joined.to_le_bytes()[..length]);
}

/// PHP's name for what was given where C data was wanted.
pub fn given(value: &Value) -> String {
    match of(value) {
        Some(data) => format!("type '{}'", data.type_.name()),
        None => format!("PHP '{}'", value.type_name()),
    }
}

fn incompatible(interp: &Interp, type_: &Type, value: &Value) -> Unwind {
    error(interp, format!("Incompatible types when assigning to type '{}' from {}", type_.name(), given(value)))
}

/// Stores a PHP value as a value of `type_` (`zend_ffi_zval_to_cdata`).
pub fn write(interp: &Interp, type_: &Type, address: usize, value: &Value) -> Result<()> {
    let data = of(value);
    if !matches!(type_.kind, Kind::Pointer(_))
        && let Some(data) = &data
        && types::compatible(type_, &data.type_)
        && type_.size() == data.type_.size()
    {
        memory::copy(address, data.live(interp)?, type_.size());
        return Ok(());
    }
    match &type_.kind {
        Kind::Bool => memory::write(address, &[interp.truthy(value)? as u8]),
        Kind::Char => {
            let text = interp.to_string(value)?;
            if text.len() != 1 {
                return Err(incompatible(interp, type_, value));
            }
            memory::write(address, &text[..1]);
        }
        Kind::Int(i) | Kind::Enum { base: i, .. } => {
            // As `zval_get_long`, which warns about an object.
            let number = interp.cast(CastKind::Int, value.clone())?;
            memory::write(address, &convert::to_int(&number).to_le_bytes()[..i.size.min(8)]);
        }
        Kind::Float => memory::write(address, &(convert::to_float(value) as f32).to_le_bytes()),
        Kind::Double => memory::write(address, &convert::to_float(value).to_le_bytes()),
        Kind::LongDouble => memory::write(address, &long_double_bytes(convert::to_float(value))),
        Kind::Pointer(to) => {
            let target = match &data {
                None if value.is_null() => 0,
                None if matches!(to.kind, Kind::Function(_)) => calls::callback(interp, to, value)?,
                None => return Err(incompatible(interp, type_, value)),
                Some(data) if types::compatible(type_, &data.type_) => match data.type_.kind {
                    Kind::Pointer(_) => load_pointer(data.live(interp)?),
                    // A function is the address itself.
                    _ if data.owned => return Err(error(interp, "Attempt to perform assign of owned C pointer")),
                    _ => data.live(interp)?,
                },
                Some(data) if !matches!(data.type_.kind, Kind::Pointer(_)) && types::compatible(to, &data.type_) => {
                    if data.owned {
                        return Err(error(interp, "Attempt to perform assign pointer to owned C data"));
                    }
                    data.live(interp)?
                }
                Some(_) => return Err(incompatible(interp, type_, value)),
            };
            memory::write(address, &target.to_ne_bytes());
        }
        Kind::Void | Kind::Array { .. } | Kind::Record(_) | Kind::Function(_) => {
            return Err(incompatible(interp, type_, value));
        }
    }
    Ok(())
}
