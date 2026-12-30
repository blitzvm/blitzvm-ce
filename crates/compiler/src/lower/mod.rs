//! From the syntax tree to instructions, one file per family of syntax.

mod calls;
mod classes;
mod control;
mod exceptions;
mod expressions;
mod functions;
mod loops;
mod places;
mod statements;
mod variables;

use crate::bytecode::{Function, Instruction, Unit};
use crate::emit::Builder;
use blitz_syntax::ast::{ClassDecl, Expr, FunctionDecl, Program};
use blitz_runtime::Value;
use std::rc::Rc;

/// A piece of PHP this compiler does not translate yet.
#[derive(Debug)]
pub struct Unsupported {
    pub what: &'static str,
    pub line: u32,
}

pub type Lowered<T = ()> = Result<T, Unsupported>;

pub fn unsupported<T>(what: &'static str, line: u32) -> Lowered<T> {
    Err(Unsupported { what, line })
}

/// What is shared by all the functions of a file.
#[derive(Default)]
pub struct FileLowering {
    functions: Vec<Rc<Function>>,
    methods: Vec<Rc<Function>>,
    classes: Vec<Rc<ClassDecl>>,
    top_classes: Vec<u32>,
    strict_types: bool,
    /// `declare(ticks=N)` in force; 0 for none.
    ticks: u32,
    /// Methods are compiled with the file, not when first called.
    with_methods: bool,
}

/// One function being lowered.
pub struct Lowering<'f> {
    pub file: &'f mut FileLowering,
    pub code: Builder,
    pub namespace: Vec<u8>,
    /// The jumps of `?->` waiting for the end of their chain.
    pub short: Vec<usize>,
    /// The function is declared `function &name()`.
    pub by_reference: bool,
    pub generator: bool,
    /// Lowering a constant expression, whose `self::class` fails in other
    /// words than a script's does.
    pub constant: bool,
    /// Lowering the places an `unset` goes through.
    pub unsetting: bool,
}

/// Compiles a file, which returns 1 when it does not say otherwise.
pub fn compile_file(program: &Program) -> Lowered<Unit> {
    compile(program, 1i64.into(), false)
}

/// Compiles a file with the methods of its classes, for `--dump`.
pub fn compile_listing(program: &Program) -> Lowered<Unit> {
    compile(program, 1i64.into(), true)
}

/// Compiles the code of `eval`, which returns null.
pub fn compile_eval(program: &Program) -> Lowered<Unit> {
    compile(program, Value::Null, false)
}

/// Compiles one function on its own, as the first function of the unit.
pub fn compile_function(decl: &Rc<FunctionDecl>, namespace: &[u8], strict_types: bool) -> Lowered<Unit> {
    let mut file = FileLowering { strict_types, ..FileLowering::default() };
    functions::lower_alone(&mut file, decl, namespace)?;
    let main = Builder::default().finish(None, Vec::new());
    Ok(Unit {
        main: Rc::new(main),
        functions: file.functions,
        hoisted: Vec::new(),
        classes: file.classes,
        top_classes: file.top_classes,
        methods: file.methods,
        strict_types,
    })
}

/// Compiles a constant expression, which the unit's main function returns.
pub fn compile_expression(expr: &Expr, namespace: &[u8]) -> Lowered<Unit> {
    let mut file = FileLowering::default();
    let mut main = Lowering {
        file: &mut file,
        code: Builder::default(),
        namespace: namespace.to_vec(),
        short: Vec::new(),
        by_reference: false,
        generator: false,
        constant: true,
        unsetting: false,
    };
    let value = main.expression(expr)?;
    main.code.emit(Instruction::Return { value }, expr.span.line);
    let main = main.code.finish(None, namespace.to_vec());
    Ok(Unit {
        main: Rc::new(main),
        functions: file.functions,
        hoisted: Vec::new(),
        classes: file.classes,
        top_classes: file.top_classes,
        methods: file.methods,
        strict_types: false,
    })
}

fn compile(program: &Program, result: Value, with_methods: bool) -> Lowered<Unit> {
    let mut file = FileLowering { with_methods, ..FileLowering::default() };
    let hoisted = functions::hoist(&mut file, &program.statements)?;
    let mut main = Lowering { file: &mut file, code: Builder::default(), namespace: Vec::new(), short: Vec::new(), by_reference: false, generator: false, constant: false, unsetting: false };
    main.top_statements(&program.statements)?;
    let line = program.statements.last().map_or(1, |s| s.span.end_line);
    main.return_constant(result, line);
    let main = main.code.finish(None, Vec::new());
    Ok(Unit {
        main: Rc::new(main),
        functions: file.functions,
        hoisted,
        classes: file.classes,
        top_classes: file.top_classes,
        methods: file.methods,
        strict_types: file.strict_types,
    })
}
