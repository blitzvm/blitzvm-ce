//! A descriptor of the columns of a result or of the parameters of a
//! statement (`XSQLDA`), with the buffers it points into.

use crate::ffi::{Xsqlda, XsqlVar};
use std::mem::{offset_of, size_of};

#[derive(Default)]
struct Slot {
    data: Vec<u8>,
    indicator: Box<i16>,
}

pub struct Sqlda {
    /// The structure with its variables, aligned for its pointers.
    memory: Vec<u64>,
    slots: Vec<Slot>,
}

impl Sqlda {
    /// Room for `count` variables, at least one.
    pub(crate) fn new(count: usize) -> Sqlda {
        let count = count.clamp(1, i16::MAX as usize);
        let bytes = offset_of!(Xsqlda, sqlvar) + count * size_of::<XsqlVar>();
        let mut sqlda = Sqlda { memory: vec![0; bytes.div_ceil(8)], slots: Vec::new() };
        sqlda.slots.resize_with(count, Slot::default);
        let header = sqlda.pointer();
        // SAFETY: the memory is zeroed, aligned and holds the whole header.
        unsafe {
            (*header).version = 1;
            (*header).sqln = count as i16;
        }
        sqlda
    }

    pub(crate) fn pointer(&mut self) -> *mut Xsqlda {
        self.memory.as_mut_ptr().cast()
    }

    /// The number of variables the statement has, which may be more than
    /// there is room for.
    pub fn described(&self) -> usize {
        // SAFETY: the header lies at the start of the memory.
        unsafe { (*self.memory.as_ptr().cast::<Xsqlda>()).sqld.max(0) as usize }
    }

    /// The number of variables that can be used.
    pub fn len(&self) -> usize {
        self.described().min(self.slots.len())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn var(&self, index: usize) -> &XsqlVar {
        assert!(index < self.slots.len());
        // SAFETY: the memory has room for this many variables.
        unsafe {
            let first = self.memory.as_ptr().cast::<u8>().add(offset_of!(Xsqlda, sqlvar)).cast::<XsqlVar>();
            &*first.add(index)
        }
    }

    fn var_mut(&mut self, index: usize) -> &mut XsqlVar {
        assert!(index < self.slots.len());
        // SAFETY: the memory has room for this many variables.
        unsafe {
            let first = self.memory.as_mut_ptr().cast::<u8>().add(offset_of!(Xsqlda, sqlvar)).cast::<XsqlVar>();
            &mut *first.add(index)
        }
    }

    /// The type without the bit that says NULL is allowed.
    pub fn kind(&self, index: usize) -> i16 {
        self.var(index).sqltype & !1
    }

    pub fn nullable(&self, index: usize) -> bool {
        self.var(index).sqltype & 1 != 0
    }

    pub fn scale(&self, index: usize) -> i16 {
        self.var(index).sqlscale
    }

    pub fn length(&self, index: usize) -> i16 {
        self.var(index).sqllen
    }

    fn name(bytes: &[u8; 32], length: i16) -> &[u8] {
        &bytes[..(length.max(0) as usize).min(bytes.len())]
    }

    pub fn column_name(&self, index: usize) -> &[u8] {
        let var = self.var(index);
        Self::name(&var.sqlname, var.sqlname_length)
    }

    pub fn relation_name(&self, index: usize) -> &[u8] {
        let var = self.var(index);
        Self::name(&var.relname, var.relname_length)
    }

    pub fn alias_name(&self, index: usize) -> &[u8] {
        let var = self.var(index);
        Self::name(&var.aliasname, var.aliasname_length)
    }

    pub fn allow_null(&mut self, index: usize) {
        self.var_mut(index).sqltype |= 1;
    }

    /// Asks for the values of a column in another type.
    pub fn coerce(&mut self, index: usize, kind: i16, length: Option<i16>) {
        let var = self.var_mut(index);
        var.sqltype = kind | (var.sqltype & 1);
        if let Some(length) = length {
            var.sqllen = length;
        }
    }

    pub fn set_scale(&mut self, index: usize, scale: i16) {
        self.var_mut(index).sqlscale = scale;
    }

    fn attach(&mut self, index: usize) {
        let slot = &mut self.slots[index];
        let data = slot.data.as_mut_ptr();
        let indicator: *mut i16 = &mut *slot.indicator;
        let var = self.var_mut(index);
        var.sqldata = data;
        var.sqlind = indicator;
    }

    /// Gives each variable room for a value of the database's.
    pub fn allocate_output(&mut self) {
        for index in 0..self.len() {
            // Two bytes more for the length before a `VARCHAR`.
            let size = usize::from(self.var(index).sqllen as u16) + 4;
            self.slots[index] = Slot { data: vec![0; size], indicator: Box::new(0) };
            self.attach(index);
        }
    }

    /// The buffer of a variable, as the last fetch or execution left it.
    pub fn data(&self, index: usize) -> &[u8] {
        &self.slots[index].data
    }

    pub fn is_null(&self, index: usize) -> bool {
        self.nullable(index) && *self.slots[index].indicator == -1
    }

    /// Stores a value of the variable's own type and length.
    pub fn set_value(&mut self, index: usize, value: &[u8]) {
        let size = usize::from(self.var(index).sqllen as u16).max(value.len());
        let mut data = vec![0; size];
        data[..value.len()].copy_from_slice(value);
        self.slots[index] = Slot { data, indicator: Box::new(0) };
        self.attach(index);
    }

    /// Stores a value, changing the variable's type and length to suit it.
    pub fn set_typed(&mut self, index: usize, kind: i16, value: &[u8]) {
        let var = self.var_mut(index);
        var.sqltype = kind | (var.sqltype & 1);
        // The library takes the length as unsigned, so this never exceeds
        // what the buffer holds.
        var.sqllen = value.len() as u16 as i16;
        self.slots[index] = Slot { data: value.to_vec(), indicator: Box::new(0) };
        self.attach(index);
    }

    pub fn set_null(&mut self, index: usize) {
        let size = usize::from(self.var(index).sqllen as u16);
        self.slots[index] = Slot { data: vec![0; size], indicator: Box::new(-1) };
        self.attach(index);
    }
}
