//! What the compiler produces and the machine runs.

mod instruction;

pub use instruction::{Capture, ClassOperand, Instruction, PartialArgument, Position};

use blitz_runtime::Value;
use blitz_syntax::ast::{Attribute, ClassDecl, FunctionDecl, Name};
use std::fmt;
use std::rc::Rc;

/// Where a value is in a frame.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Register {
    /// A named variable; reading it leaves it there.
    Variable(u32),
    /// An intermediate value; the instruction that reads it takes it.
    Temporary(u32),
}

impl fmt::Debug for Register {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Register::Variable(i) => write!(f, "V{i}"),
            Register::Temporary(i) => write!(f, "T{i}"),
        }
    }
}

/// One compiled file.
pub struct Unit {
    pub main: Rc<Function>,
    /// The functions and closures of the file.
    pub functions: Vec<Rc<Function>>,
    /// Those declared at the top level, which exist before the file runs; the
    /// others are declared by `DeclareFunction`.
    pub hoisted: Vec<u32>,
    /// The class declarations of the file.
    pub classes: Vec<Rc<ClassDecl>>,
    /// Those written at the top level, which may be declared before the file
    /// runs.
    pub top_classes: Vec<u32>,
    /// The code of the methods; the classes find it by their declaration.
    pub methods: Vec<Rc<Function>>,
    pub strict_types: bool,
}

/// The body of a function, or of a file.
pub struct Function {
    /// The declaration: name, parameters and types. `None` for a file.
    pub decl: Option<Rc<FunctionDecl>>,
    pub namespace: Vec<u8>,
    pub instructions: Vec<Instruction>,
    /// The source line of each instruction.
    pub lines: Vec<u32>,
    /// The names of the variable registers.
    pub variables: Vec<Vec<u8>>,
    /// How many temporary registers a frame needs.
    pub temporaries: u32,
    pub constants: Vec<Value>,
    /// Names of functions and constants, with their namespace fallbacks.
    pub names: Vec<Name>,
    /// The `try` statements, inner ones first.
    pub try_ranges: Vec<TryRange>,
    /// The attributes of the file's `const` statements.
    pub attribute_lists: Vec<Rc<Vec<Attribute>>>,
}

/// One `try` statement: its body is `start..body_end`, its `catch` blocks
/// follow until `catch_end`.
pub struct TryRange {
    pub start: Position,
    pub body_end: Position,
    pub catch_end: Position,
    pub catches: Vec<Catch>,
    pub finally: Option<Finally>,
    /// Temporaries from this one on belong to the statements inside and are
    /// dropped when an exception is caught here.
    pub temporaries: u32,
}

pub struct Catch {
    pub classes: Vec<Vec<u8>>,
    pub variable: Option<Register>,
    pub target: Position,
    /// The line of the `catch`, where the variable is assigned.
    pub line: u32,
}

pub struct Finally {
    pub target: Position,
    pub end: Position,
    /// Holds where to go on after the block.
    pub state: Register,
}
