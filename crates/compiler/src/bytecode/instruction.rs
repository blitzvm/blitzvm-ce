//! The instructions. `dst` is written; the other registers are read.
//!
//! A `Place…` instruction is one step of fetching for write: it leaves in
//! `dst` the place reached so far, which a later instruction writes to,
//! refers to or unsets.

use super::Register;
use blitz_syntax::ast::{BinaryOp, CastKind, IncludeKind, MagicConstant};

/// A position in the instruction list.
pub type Position = u32;

/// One argument of a partial application.
#[derive(Clone, Copy, Debug)]
pub enum PartialArgument {
    Positional(Register),
    /// A variable written as the argument, which a by-reference parameter
    /// binds.
    Variable(Register),
    Placeholder,
    Variadic,
    Named { name: u32, value: Register },
    /// A value written out in the source, which opcache may burn into the
    /// closure.
    Literal(Register),
    NamedLiteral { name: u32, value: Register },
    NamedVariable { name: u32, variable: Register },
    NamedPlaceholder(u32),
    Unpack(Register),
}

/// The class of `new X`, `X::` and `instanceof X`.
#[derive(Clone, Copy, Debug)]
pub enum ClassOperand {
    /// Written by name, `self`, `parent` and `static` included.
    Name(u32),
    /// An object or a string in a register.
    Value(Register),
    /// `new class { }`: the unit's class with this index.
    Anonymous(u32),
}

/// A variable a closure takes with it.
#[derive(Clone, Copy, Debug)]
pub struct Capture {
    pub variable: Register,
    pub by_ref: bool,
    /// Written in `use (…)`; an arrow function takes only what exists.
    pub written: bool,
}

#[derive(Clone, Debug)]
pub enum Instruction {
    // Values.
    LoadConstant { dst: Register, constant: u32 },
    Copy { dst: Register, source: Register },
    Free { register: Register },
    /// `Free` for what a loop holds when a jump or a return leaves it. What a
    /// destructor throws then is for the `try` blocks around the loop only, as
    /// if thrown at `loop_start`.
    FreeLeft { register: Register, loop_start: Position },
    LoadThis { dst: Register },
    /// `$this`, or null outside an object.
    QuietThis { dst: Register },
    /// Storage holding `$this`, for `=& $this`.
    ReferenceThis { dst: Register },
    /// A magic constant that is only known when the code runs.
    Magic { dst: Register, which: MagicConstant },

    // Operators.
    Add { dst: Register, left: Register, right: Register },
    Subtract { dst: Register, left: Register, right: Register },
    Multiply { dst: Register, left: Register, right: Register },
    Divide { dst: Register, left: Register, right: Register },
    Modulo { dst: Register, left: Register, right: Register },
    Power { dst: Register, left: Register, right: Register },
    Concat { dst: Register, left: Register, right: Register },
    ShiftLeft { dst: Register, left: Register, right: Register },
    ShiftRight { dst: Register, left: Register, right: Register },
    BitAnd { dst: Register, left: Register, right: Register },
    BitOr { dst: Register, left: Register, right: Register },
    BitXor { dst: Register, left: Register, right: Register },
    BoolXor { dst: Register, left: Register, right: Register },
    Equal { dst: Register, left: Register, right: Register },
    NotEqual { dst: Register, left: Register, right: Register },
    Identical { dst: Register, left: Register, right: Register },
    NotIdentical { dst: Register, left: Register, right: Register },
    Less { dst: Register, left: Register, right: Register },
    LessOrEqual { dst: Register, left: Register, right: Register },
    Spaceship { dst: Register, left: Register, right: Register },
    BitNot { dst: Register, value: Register },
    Not { dst: Register, value: Register },
    Cast { dst: Register, kind: CastKind, value: Register },
    /// `==` of a `switch` case; the subject stays.
    CaseEqual { dst: Register, subject: Register, value: Register },
    /// `===` of a `match` arm; the subject stays.
    CaseIdentical { dst: Register, subject: Register, value: Register },

    // Jumps.
    Jump { to: Position },
    JumpIfTrue { condition: Register, to: Position },
    JumpIfFalse { condition: Register, to: Position },
    /// `?:`: the value stays for the result.
    JumpIfTrueKeep { value: Register, to: Position },
    /// `??`: the value stays for the result.
    JumpIfNotNull { value: Register, to: Position },
    /// `?->`: the rest of the chain is skipped.
    JumpIfNull { value: Register, to: Position },
    MatchFailed { subject: Register },
    /// In a constant expression only an enum's properties can be read.
    RequireEnum { object: Register },
    /// In a constant expression only arrays can be unpacked.
    RequireArray { value: Register },
    /// Nor is an object's element read in one.
    RequireNoObject { value: Register },

    // Reading.
    FetchVariable { dst: Register, name: Register },
    /// The place of `$$name` for `+=` or `++`, which read what they write.
    PlaceVariableToUpdate { dst: Register, name: Register },
    FetchGlobal { dst: Register, name: Register },
    FetchGlobals { dst: Register },
    FetchElement { dst: Register, base: Register, key: Register },
    /// One entry of `[…] = base`; the base stays.
    FetchListElement { dst: Register, base: Register, key: Register },
    FetchProperty { dst: Register, object: Register, member: Register },
    FetchStaticProperty { dst: Register, class: ClassOperand, member: Register },
    FetchConstant { dst: Register, name: u32 },
    /// `constant` is set in a constant expression, where PHP finds constants
    /// that are defined by themselves.
    FetchClassConstant { dst: Register, class: ClassOperand, member: Register, constant: bool, computed: bool },
    FetchClassName { dst: Register, class: ClassOperand, constant: bool },

    // Fetch for write.
    PlaceElement { dst: Register, base: Register, key: Register },
    PlaceAppend { dst: Register, base: Register },
    PlaceProperty { dst: Register, object: Register, member: Register },
    /// `assigned`: the property itself is what `=` writes, not something
    /// reached through it. `unset`: an element or property is taken away
    /// from it, which an uninitialized property has none of.
    PlaceStaticProperty { dst: Register, class: ClassOperand, member: Register, assigned: bool, unset: bool },
    PlaceGlobal { dst: Register, name: Register },
    /// `$$name`
    PlaceVariable { dst: Register, name: Register },

    // Writing. A target is a variable or a place.
    Assign { target: Register, value: Register, dst: Option<Register> },
    AssignRef { target: Register, source: Register, dst: Option<Register> },
    CompoundAssign { operator: BinaryOp, target: Register, value: Register, dst: Option<Register> },
    PreIncrement { target: Register, dst: Option<Register> },
    PreDecrement { target: Register, dst: Option<Register> },
    PostIncrement { target: Register, dst: Option<Register> },
    PostDecrement { target: Register, dst: Option<Register> },
    BindGlobal { variable: Register },
    /// `global $$name`
    BindGlobalNamed { name: Register },
    /// `X::$p =& $source`
    BindStaticProperty { class: ClassOperand, member: Register, source: Register, dst: Option<Register> },
    /// Binds a `static` variable that has its storage and jumps past the
    /// instructions of the initial value.
    BindStatic { variable: Register, to: Position },
    InitStatic { variable: Register, value: Register },
    UnsetVariable { variable: Register },
    UnsetElement { base: Register, key: Register },
    UnsetProperty { object: Register, member: Register },
    UnsetGlobal { name: Register },
    UnsetNamed { name: Register },
    /// Refused, once the class has been found.
    /// Warns if the variable was never written.
    RequireVariable { variable: Register },
    UnsetStaticProperty { class: ClassOperand, name: Register },

    // isset, empty, ??.
    /// Reads a variable without the warning for an undefined one.
    QuietVariable { dst: Register, variable: Register },
    /// The value at a place, or null; the place stays.
    QuietPlace { dst: Register, place: Register },
    /// `[&$a] = f()`: notices that what `f` returned is no reference.
    ReferenceableSource { register: Register },
    QuietElement { dst: Register, base: Register, key: Register },
    /// `empty($base[$key])`: SimpleXML tells it apart from reading quietly.
    EmptyElement { dst: Register, base: Register, key: Register },
    QuietProperty { dst: Register, object: Register, member: Register },
    QuietStaticProperty { dst: Register, class: ClassOperand, member: Register },
    QuietGlobal { dst: Register, name: Register },
    QuietNamed { dst: Register, name: Register },
    IssetVariable { dst: Register, variable: Register },
    IssetElement { dst: Register, base: Register, key: Register },
    IssetProperty { dst: Register, object: Register, member: Register },
    EmptyProperty { dst: Register, object: Register, member: Register },

    // Arrays.
    NewArray { dst: Register },
    ArrayPush { array: Register, value: Register },
    ArrayInsert { array: Register, key: Register, value: Register },
    /// `[&$x]` and `[key => &$x]`.
    ArrayBind { array: Register, key: Option<Register>, source: Register },
    ArraySpread { array: Register, source: Register },

    // Iteration.
    IterateStart { iterator: Register, subject: Register, by_reference: bool, end: Position },
    IterateNext { iterator: Register, value: Register, key: Option<Register>, end: Position },

    // Calls.
    InitFunction { name: u32 },
    /// `InitFunction` of a `call_user_func` that PHP compiles into the call
    /// itself: the function leaves no frame of its own in traces.
    InitInlined { name: u32 },
    InitCallable { callable: Register },
    InitMethod { object: Register, member: Register },
    InitStaticMethod { class: ClassOperand, member: Register },
    /// Makes the object and prepares the call of its constructor.
    InitNew { dst: Register, class: ClassOperand },
    SendValue { value: Register, name: Option<u32> },
    SendVariable { variable: Register, name: Option<u32> },
    /// Chooses between fetching an argument to read or to write.
    JumpIfByValue { name: Option<u32>, to: Position },
    SendPlace { place: Register, name: Option<u32> },
    /// A call's or assignment's result, which a by-reference parameter only
    /// complains about.
    SendResult { value: Register, name: Option<u32> },
    /// `values` is a place when the spread thing is a variable, whose
    /// elements parameters may take by reference.
    SendUnpack { values: Register },
    /// `f(?, $x, ...)`: makes the closure in place of calling.
    MakePartial { dst: Register, arguments: Vec<PartialArgument> },
    /// `parent::$property::get()` in a hook. The arguments are sent as for a
    /// call.
    ParentHook { dst: Register, property: u32, hook: u32 },
    Call { dst: Option<Register> },
    /// `f(...)`
    MakeCallable { dst: Register },

    // Functions and returning.
    JumpIfPassed { parameter: u32, to: Position },
    SetDefault { parameter: u32, value: Register },
    Return { value: Register },
    /// `return` in a function declared `function &name()`: the caller gets
    /// the storage.
    ReturnReference { place: Register },
    /// Turns a place into storage that stays in the register.
    MakeReference { dst: Register, place: Register },
    /// Applies the return type to a value that waits for `finally` blocks.
    VerifyReturn { value: Register },
    /// The end of the body was reached without a `return`.
    ReturnNone { value: Register },
    MakeClosure { dst: Register, function: u32, captures: Vec<Capture> },

    // Generators.
    /// Suspends; `Received` follows and takes what resumes.
    Yield { key: Option<Register>, value: Option<Register> },
    YieldReference { key: Option<Register>, place: Register },
    Received { dst: Register },
    DelegateStart { delegate: Register, source: Register },
    /// Runs again after each value it passes on.
    YieldFrom { dst: Register, delegate: Register },

    /// Ends the script with a fatal error.
    Fail { message: u32 },
    /// Throws an `Error` the script can catch.
    Raise { message: u32 },

    // Exceptions. Catches and finally blocks are found through `try_ranges`.
    Throw { value: Register },
    /// Runs a finally block and comes back.
    CallFinally { state: Register, to: Position },
    /// Comes back, or goes on throwing.
    EndFinally { state: Register },

    // Classes and declarations.
    DeclareFunction { index: u32 },
    DeclareClass { index: u32 },
    DeclareConstant { name: u32, value: Register, attributes: Option<u32> },
    Instanceof { dst: Register, value: Register, class: ClassOperand },
    Clone { dst: Register, object: Register, with: Option<Register> },

    // Code from elsewhere.
    Include { dst: Register, kind: IncludeKind, path: Register },
    Eval { dst: Register, code: Register },

    // The rest.
    Echo { value: Register },
    /// After a statement in code under `declare(ticks=N)`.
    Tick { every: u32 },
    BeginSilence { saved: Register },
    EndSilence { saved: Register },
}

impl Instruction {
    /// The position a jump goes to, to be filled in once it is known.
    pub fn target(&mut self) -> Option<&mut Position> {
        match self {
            Instruction::Jump { to }
            | Instruction::JumpIfTrue { to, .. }
            | Instruction::JumpIfFalse { to, .. }
            | Instruction::JumpIfTrueKeep { to, .. }
            | Instruction::JumpIfNotNull { to, .. }
            | Instruction::JumpIfNull { to, .. }
            | Instruction::JumpIfByValue { to, .. }
            | Instruction::JumpIfPassed { to, .. }
            | Instruction::BindStatic { to, .. }
            | Instruction::CallFinally { to, .. }
            | Instruction::IterateStart { end: to, .. }
            | Instruction::IterateNext { end: to, .. } => Some(to),
            _ => None,
        }
    }
}
