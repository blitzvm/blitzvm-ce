//! Building one function: appending instructions, temporaries, constants and
//! jumps.
//!
//! Follows `Zend/zend_compile.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use crate::bytecode::{Function, Instruction, Register, TryRange};
use blitz_runtime::Value;
use blitz_syntax::ast::{Attribute, FunctionDecl, Name};
use std::collections::HashMap;
use std::rc::Rc;

/// The jumps of a loop or `switch` still waiting for their targets.
#[derive(Default)]
pub struct Loop {
    /// Tells loops apart, for `goto`.
    pub id: u32,
    pub breaks: Vec<usize>,
    pub continues: Vec<usize>,
    /// The subject of a `switch` or the iterator of a `foreach`, freed by a
    /// jump that leaves it.
    pub held: Option<Register>,
    /// Where the loop begins: inside the `try` blocks around it and outside
    /// those within it.
    pub start: u32,
}

/// A `finally` block that code inside its `try` has to pass through.
pub struct PendingFinally {
    pub id: u32,
    pub state: Register,
    /// How many loops were open around the `try`.
    pub loops: usize,
    /// The `CallFinally` instructions waiting for the block's position.
    pub calls: Vec<usize>,
}

/// A label: where it is and what is open around it.
struct Label {
    position: u32,
    finallies: Vec<u32>,
    loops: Vec<u32>,
}

/// A `goto` waiting for the end of the function, where its label is known.
struct Goto {
    jump: usize,
    label: Vec<u8>,
    line: u32,
    /// What is open around it, outer ones first.
    finallies: Vec<(u32, Register)>,
    loops: Vec<(u32, Option<Register>, u32)>,
}

#[derive(Default)]
pub struct Builder {
    labels: HashMap<Vec<u8>, Label>,
    gotos: Vec<Goto>,
    /// Where each `finally` block starts.
    pub finally_targets: HashMap<u32, u32>,
    ids: u32,
    pub attribute_lists: Vec<Rc<Vec<Attribute>>>,
    pub finallies: Vec<PendingFinally>,
    pub try_ranges: Vec<TryRange>,
    instructions: Vec<Instruction>,
    lines: Vec<u32>,
    variables: Vec<Vec<u8>>,
    constants: Vec<Value>,
    names: Vec<Name>,
    next_temporary: u32,
    temporaries: u32,
    pub loops: Vec<Loop>,
}

impl Builder {
    /// The one place an instruction is added.
    pub fn emit(&mut self, instruction: Instruction, line: u32) -> usize {
        self.instructions.push(instruction);
        self.lines.push(line);
        self.instructions.len() - 1
    }

    /// Makes a call that ends the code, its result in `value`, keep none.
    pub fn discard_result(&mut self, value: Register) {
        if let Some(Instruction::Call { dst }) = self.instructions.last_mut()
            && *dst == Some(value)
        {
            *dst = None;
        }
    }

    /// The position of the next instruction.
    pub fn here(&self) -> u32 {
        self.instructions.len() as u32
    }

    /// Makes the jump at `jump` go to the next instruction.
    pub fn land(&mut self, jump: usize) {
        let here = self.here();
        self.land_at(jump, here);
    }

    pub fn land_at(&mut self, jump: usize, position: u32) {
        if let Some(to) = self.instructions[jump].target() {
            *to = position;
        }
    }

    /// A number not given before in this function.
    pub fn next_id(&mut self) -> u32 {
        self.ids += 1;
        self.ids
    }

    pub fn label(&mut self, name: &[u8]) {
        let label = Label {
            position: self.here(),
            finallies: self.finallies.iter().map(|f| f.id).collect(),
            loops: self.loops.iter().map(|l| l.id).collect(),
        };
        self.labels.insert(name.to_vec(), label);
    }

    pub fn goto(&mut self, label: &[u8], line: u32) {
        let finallies = self.finallies.iter().map(|f| (f.id, f.state)).collect();
        let loops = self.loops.iter().map(|l| (l.id, l.held, l.start)).collect();
        let jump = self.emit(Instruction::Jump { to: 0 }, line);
        self.gotos.push(Goto { jump, label: label.to_vec(), line, finallies, loops });
    }

    /// Fills in the jumps of the `goto`s. One that leaves loops or `finally`
    /// blocks goes by way of instructions that close them.
    fn resolve_gotos(&mut self) {
        for goto in std::mem::take(&mut self.gotos) {
            // The checks made before compiling know every label.
            let Some(label) = self.labels.get(&goto.label) else { continue };
            let position = label.position;
            let held: Vec<(Register, u32)> = goto
                .loops
                .iter()
                .rev()
                .filter(|(id, ..)| !label.loops.contains(id))
                .filter_map(|(_, held, start)| Some(((*held)?, *start)))
                .collect();
            let left: Vec<(u32, Register)> =
                goto.finallies.iter().rev().filter(|(id, _)| !label.finallies.contains(id)).copied().collect();
            if held.is_empty() && left.is_empty() {
                self.land_at(goto.jump, position);
                continue;
            }
            self.land(goto.jump);
            for (register, loop_start) in held {
                self.emit(Instruction::FreeLeft { register, loop_start }, goto.line);
            }
            for (id, state) in left {
                let to = self.finally_targets.get(&id).copied().unwrap_or_default();
                self.emit(Instruction::CallFinally { state, to }, goto.line);
            }
            self.emit(Instruction::Jump { to: position }, goto.line);
        }
    }

    pub fn variable(&mut self, name: &[u8]) -> Register {
        let index = match self.variables.iter().position(|v| v == name) {
            Some(index) => index,
            None => {
                self.variables.push(name.to_vec());
                self.variables.len() - 1
            }
        };
        Register::Variable(index as u32)
    }

    pub fn temporary(&mut self) -> Register {
        let register = Register::Temporary(self.next_temporary);
        self.next_temporary += 1;
        self.temporaries = self.temporaries.max(self.next_temporary);
        register
    }

    /// Temporaries made after a mark are free again after `release`.
    /// Leaves every temporary used so far alone.
    pub fn reserve_all(&mut self) {
        self.next_temporary = self.temporaries;
    }

    pub fn mark(&self) -> u32 {
        self.next_temporary
    }

    pub fn release(&mut self, mark: u32) {
        self.next_temporary = mark;
    }

    pub fn constant_index(&mut self, value: Value) -> u32 {
        self.constants.push(value);
        (self.constants.len() - 1) as u32
    }

    /// A temporary holding the constant.
    pub fn constant(&mut self, value: Value, line: u32) -> Register {
        let constant = self.constant_index(value);
        let dst = self.temporary();
        self.emit(Instruction::LoadConstant { dst, constant }, line);
        dst
    }

    pub fn name(&mut self, name: &Name) -> u32 {
        self.names.push(name.clone());
        (self.names.len() - 1) as u32
    }

    pub fn finish(mut self, decl: Option<Rc<FunctionDecl>>, namespace: Vec<u8>) -> Function {
        self.resolve_gotos();
        Function {
            decl,
            namespace,
            instructions: self.instructions,
            lines: self.lines,
            variables: self.variables,
            temporaries: self.temporaries,
            constants: self.constants,
            names: self.names,
            try_ranges: self.try_ranges,
            attribute_lists: self.attribute_lists,
        }
    }
}
