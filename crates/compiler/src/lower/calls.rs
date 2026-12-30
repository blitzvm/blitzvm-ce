//! Calls: one `Init`, a `Send` for every argument, then `Call`.
//!
//! Follows `Zend/zend_compile.c`
//! of php-src 8.6, The PHP Group and Contributors; BSD-3-Clause, see
//! THIRD_PARTY_NOTICES.md.

use super::{Lowered, Lowering, unsupported};
use super::expressions::literal_value;
use crate::bytecode::{Instruction, PartialArgument, Register};
use blitz_runtime::Value;
use blitz_syntax::ast::*;

/// Whether PHP compiles the call to instructions of its own, so that the
/// function has no frame in a trace (zend_try_compile_special_func): the name
/// must be certain when compiling, the arguments plain ones and of the number
/// the instructions take.
fn is_inlined(name: &Name, arguments: &[Argument]) -> bool {
    let plain = arguments.iter().all(|a| matches!(a.kind, ArgumentKind::Positional(_)));
    let count = arguments.len();
    let special = match name.resolved.to_ascii_lowercase().as_slice() {
        b"call_user_func" => count >= 1,
        b"call_user_func_array" | b"array_key_exists" => count == 2,
        b"strlen" | b"count" | b"sizeof" | b"gettype" | b"boolval" | b"intval" | b"floatval" | b"strval"
        | b"is_null" | b"is_bool" | b"is_int" | b"is_float" | b"is_string" | b"is_array" | b"is_object"
        | b"is_resource" | b"is_scalar" => count == 1,
        b"get_class" => count <= 1,
        b"get_called_class" => count == 0,
        b"sprintf" | b"printf" => plain && is_simple_format(arguments),
        _ => false,
    };
    special && plain && name.fallback.is_none()
}

/// `array_map(f(...), $array)`, which PHP compiles to a loop calling `f`
/// (zend_compile_func_array_map): the callback is a function or static method
/// made callable where it stands. With arguments bound it keeps its frame
/// here, as the call goes through the partial application.
fn maps_a_partial(name: &Name, arguments: &[Argument]) -> bool {
    let [Argument { kind: ArgumentKind::Positional(callback), .. }, Argument { kind: ArgumentKind::Positional(array), .. }] =
        arguments
    else {
        return false;
    };
    let (ExprKind::Call { arguments: bound, .. } | ExprKind::StaticCall { arguments: bound, .. }) = &callback.kind else {
        return false;
    };
    name.resolved.eq_ignore_ascii_case(b"array_map")
        && name.fallback.is_none()
        && matches!(bound.as_slice(), [Argument { kind: ArgumentKind::VariadicPlaceholder, .. }])
        && literal_value(array).is_none_or(|value| matches!(value, Value::Array(_)))
}

/// A format PHP compiles to a string interpolation
/// (zend_compile_func_sprintf): a literal with as many `%s` and `%d` as there
/// are values, and no other directive but `%%`.
fn is_simple_format(arguments: &[Argument]) -> bool {
    let Some((format, values)) = arguments.split_first() else {
        return false;
    };
    let ArgumentKind::Positional(format) = &format.kind else {
        return false;
    };
    let Some(Value::String(format)) = literal_value(format) else {
        return false;
    };
    let mut bytes = format.iter();
    let mut placeholders = 0;
    while let Some(&byte) = bytes.next() {
        if byte == b'%' {
            match bytes.next() {
                Some(b's' | b'd') => placeholders += 1,
                Some(b'%') => {}
                _ => return false,
            }
        }
    }
    format.len() < 256 && placeholders == values.len()
}

impl Lowering<'_> {
    pub fn call(&mut self, callee: &Callee, arguments: &[Argument], line: u32) -> Lowered<Register> {
        match callee {
            Callee::Name(name) => {
                // PHP keeps the types of the callback's arguments loose, so
                // array_map() has its frame under strict types.
                let inlined = is_inlined(name, arguments) || !self.file.strict_types && maps_a_partial(name, arguments);
                let name = self.code.name(name);
                let init = if inlined { Instruction::InitInlined { name } } else { Instruction::InitFunction { name } };
                self.code.emit(init, line);
            }
            Callee::Expr(expr) => {
                let callable = self.expression(expr)?;
                self.code.emit(Instruction::InitCallable { callable }, line);
            }
        }
        if let Callee::Name(name) = callee
            && reads_variables_late(name, arguments)
        {
            return self.finish_late_call(arguments, line);
        }
        self.finish_call(arguments, line)
    }

    /// The arguments that are variables are read once the others have been
    /// computed.
    fn finish_late_call(&mut self, arguments: &[Argument], line: u32) -> Lowered<Register> {
        let mut computed = Vec::new();
        for argument in arguments {
            computed.push(match &argument.kind {
                ArgumentKind::Positional(expr) if !matches!(expr.kind, ExprKind::Variable(_)) => {
                    Some(self.held(expr, line)?)
                }
                _ => None,
            });
        }
        for (argument, value) in arguments.iter().zip(computed) {
            match value {
                Some(value) => {
                    self.code.emit(Instruction::SendValue { value, name: None }, argument.span.line);
                }
                None => self.send(argument)?,
            }
        }
        let dst = self.code.temporary();
        self.code.emit(Instruction::Call { dst: Some(dst) }, line);
        Ok(dst)
    }

    pub fn method_call(
        &mut self,
        object: &Expr,
        method: &MemberName,
        arguments: &[Argument],
        nullsafe: bool,
        line: u32,
    ) -> Lowered<Register> {
        let object = self.link(object)?;
        if nullsafe {
            self.skip_if_null(object, line);
        }
        let member = self.member(method, line)?;
        self.code.emit(Instruction::InitMethod { object, member }, line);
        self.finish_call(arguments, line)
    }

    pub fn static_call(&mut self, class: &ClassRef, method: &MemberName, arguments: &[Argument], line: u32) -> Lowered<Register> {
        if let Some((property, hook)) = parent_hook(class, method) {
            return self.parent_hook_call(property, hook, arguments, line);
        }
        let class = self.class_operand(class)?;
        let member = self.member(method, line)?;
        self.code.emit(Instruction::InitStaticMethod { class, member }, line);
        self.finish_call(arguments, line)
    }

    fn parent_hook_call(&mut self, property: &[u8], hook: &[u8], arguments: &[Argument], line: u32) -> Lowered<Register> {
        let property = self.code.constant_index(Value::str(property.to_vec()));
        let hook = self.code.constant_index(Value::str(hook.to_ascii_lowercase()));
        // The values are collected as for a call of something that takes
        // nothing by reference.
        let name = self.code.name(&global_name(b"max", Span::default()));
        self.code.emit(Instruction::InitFunction { name }, line);
        for argument in arguments {
            self.send(argument)?;
        }
        let dst = self.code.temporary();
        self.code.emit(Instruction::ParentHook { dst, property, hook }, line);
        Ok(dst)
    }

    /// `input |> callable`
    pub fn pipe(&mut self, input: &Expr, callable: &Expr, line: u32) -> Lowered<Register> {
        let input = self.expression(input)?;
        let value = self.code.temporary();
        self.code.emit(Instruction::Copy { dst: value, source: input }, line);
        let callable = self.expression(callable)?;
        self.code.emit(Instruction::InitCallable { callable }, line);
        self.code.emit(Instruction::SendValue { value, name: None }, line);
        let dst = self.code.temporary();
        self.code.emit(Instruction::Call { dst: Some(dst) }, line);
        Ok(dst)
    }

    fn partial(&mut self, arguments: &[Argument], line: u32) -> Lowered<Register> {
        let mut given = Vec::new();
        for argument in arguments {
            given.push(match &argument.kind {
                ArgumentKind::Positional(expr) => match self.plain_variable(expr, line)? {
                    Some(variable) => PartialArgument::Variable(variable),
                    None if literal_value(expr).is_some() => PartialArgument::Literal(self.held(expr, line)?),
                    None => PartialArgument::Positional(self.held(expr, line)?),
                },
                ArgumentKind::Placeholder => PartialArgument::Placeholder,
                ArgumentKind::VariadicPlaceholder => PartialArgument::Variadic,
                ArgumentKind::Named { name, value } => {
                    let name = self.code.constant_index(Value::str(name.name.clone()));
                    match self.plain_variable(value, line)? {
                        Some(variable) => PartialArgument::NamedVariable { name, variable },
                        None if literal_value(value).is_some() => {
                            PartialArgument::NamedLiteral { name, value: self.held(value, line)? }
                        }
                        None => PartialArgument::Named { name, value: self.held(value, line)? },
                    }
                }
                ArgumentKind::NamedPlaceholder(name) => {
                    PartialArgument::NamedPlaceholder(self.code.constant_index(Value::str(name.name.clone())))
                }
                ArgumentKind::Unpack(expr) => PartialArgument::Unpack(self.held(expr, line)?),
            });
        }
        let dst = self.code.temporary();
        self.code.emit(Instruction::MakePartial { dst, arguments: given }, line);
        Ok(dst)
    }

    /// The register of an expression that names a local variable.
    fn plain_variable(&mut self, expr: &Expr, line: u32) -> Lowered<Option<Register>> {
        match &expr.kind {
            ExprKind::Variable(name) if name != b"this" && name != b"GLOBALS" => Ok(Some(self.variable(name, line)?)),
            _ => Ok(None),
        }
    }

    /// The value as it is now, in a temporary.
    pub fn held(&mut self, expr: &Expr, line: u32) -> Lowered<Register> {
        let value = self.expression(expr)?;
        if matches!(value, Register::Temporary(_)) {
            return Ok(value);
        }
        let dst = self.code.temporary();
        self.code.emit(Instruction::Copy { dst, source: value }, line);
        Ok(dst)
    }

    pub fn finish_call(&mut self, arguments: &[Argument], line: u32) -> Lowered<Register> {
        if let [Argument { kind: ArgumentKind::VariadicPlaceholder, .. }] = arguments {
            let dst = self.code.temporary();
            self.code.emit(Instruction::MakeCallable { dst }, line);
            return Ok(dst);
        }
        let partial = arguments.iter().any(|a| {
            matches!(
                a.kind,
                ArgumentKind::Placeholder | ArgumentKind::NamedPlaceholder(_) | ArgumentKind::VariadicPlaceholder
            )
        });
        if partial {
            return self.partial(arguments, line);
        }
        for argument in arguments {
            self.send(argument)?;
        }
        let dst = self.code.temporary();
        self.code.emit(Instruction::Call { dst: Some(dst) }, line);
        Ok(dst)
    }

    pub fn send(&mut self, argument: &Argument) -> Lowered {
        let line = argument.span.line;
        let (name, expr) = match &argument.kind {
            ArgumentKind::Positional(expr) => (None, expr),
            ArgumentKind::Named { name, value } => {
                (Some(self.code.constant_index(Value::str(name.name.clone()))), value)
            }
            ArgumentKind::Unpack(expr) => {
                let values = self.expression(expr)?;
                self.code.emit(Instruction::SendUnpack { values }, line);
                return Ok(());
            }
            _ => return unsupported("partial application", line),
        };
        let mut expr = expr;
        while let ExprKind::Parenthesized(inner) = &expr.kind {
            expr = inner;
        }
        // Whether a variable or element goes by value or by reference is the
        // callee's choice.
        match &expr.kind {
            ExprKind::Variable(variable) if variable != b"this" && variable != b"GLOBALS" => {
                let variable = self.variable(variable, line)?;
                self.code.emit(Instruction::SendVariable { variable, name }, line);
            }
            ExprKind::Variable(variable) if variable == b"this" => {
                let value = self.code.temporary();
                self.code.emit(Instruction::ReferenceThis { dst: value }, line);
                self.code.emit(Instruction::SendResult { value, name }, line);
            }
            // `$a[]` can only be written.
            ExprKind::Index { .. } | ExprKind::Property { .. } if appends(expr) => {
                let choose = self.code.emit(Instruction::JumpIfByValue { name, to: 0 }, line);
                let place = self.place(expr)?;
                self.code.emit(Instruction::SendPlace { place, name }, line);
                let end = self.code.emit(Instruction::Jump { to: 0 }, line);
                self.code.land(choose);
                let message = self.code.constant_index(Value::str(b"Cannot use [] for reading".to_vec()));
                // Of the whole argument it ends the script; further in it is
                // an `Error`.
                let refuse = match expr.kind {
                    ExprKind::Index { index: None, .. } => Instruction::Fail { message },
                    _ => Instruction::Raise { message },
                };
                self.code.emit(refuse, line);
                self.code.land(end);
            }
            // Nothing can be written into an element of a temporary: PHP
            // says so only if the callee takes it by reference.
            ExprKind::Index { .. } | ExprKind::Property { nullsafe: false, .. } if is_of_temporary(expr) => {
                let choose = self.code.emit(Instruction::JumpIfByValue { name, to: 0 }, line);
                let message = self.code.constant_index(Value::str(b"Cannot use temporary expression in write context".to_vec()));
                self.code.emit(Instruction::Raise { message }, line);
                self.code.land(choose);
                let value = self.expression(expr)?;
                self.code.emit(Instruction::SendValue { value, name }, line);
            }
            ExprKind::Index { .. } | ExprKind::Property { nullsafe: false, .. } | ExprKind::StaticProperty { .. } => {
                let choose = self.code.emit(Instruction::JumpIfByValue { name, to: 0 }, line);
                let place = self.place(expr)?;
                self.code.emit(Instruction::SendPlace { place, name }, line);
                let end = self.code.emit(Instruction::Jump { to: 0 }, line);
                self.code.land(choose);
                let value = self.expression(expr)?;
                self.code.emit(Instruction::SendValue { value, name }, line);
                self.code.land(end);
            }
            ExprKind::Call { .. }
            | ExprKind::MethodCall { .. }
            | ExprKind::StaticCall { .. }
            | ExprKind::Pipe { .. } => {
                let value = self.expression(expr)?;
                self.code.emit(Instruction::SendResult { value, name }, line);
            }
            // `$a = &$b` is the variable itself.
            ExprKind::AssignRef { target, source } if matches!(&target.kind, ExprKind::Variable(v) if v != b"this")
                && matches!(source.kind, ExprKind::Variable(_)) => {
                let value = self.expression(expr)?;
                self.code.emit(Instruction::Free { register: value }, line);
                let ExprKind::Variable(variable) = &target.kind else { unreachable!() };
                let variable = self.variable(variable, line)?;
                self.code.emit(Instruction::SendVariable { variable, name }, line);
            }
            _ => {
                let value = self.expression(expr)?;
                self.code.emit(Instruction::SendValue { value, name }, line);
            }
        }
        Ok(())
    }

    /// `\`…\`` is a call of `shell_exec`.
    pub fn shell_exec(&mut self, parts: &[InterpolationPart], span: Span) -> Lowered<Register> {
        let value = self.interpolation(parts, span.line)?;
        let name = self.code.name(&global_name(b"shell_exec", span));
        self.code.emit(Instruction::InitFunction { name }, span.line);
        self.code.emit(Instruction::SendValue { value, name: None }, span.line);
        let dst = self.code.temporary();
        self.code.emit(Instruction::Call { dst: Some(dst) }, span.line);
        Ok(dst)
    }

    /// `exit` and `die` are the function `exit`, in every namespace.
    pub fn exit(&mut self, arguments: Option<&[Argument]>, span: Span) -> Lowered<Register> {
        let callee = Callee::Name(global_name(b"exit", span));
        self.call(&callee, arguments.unwrap_or_default(), span.line)
    }
}

/// PHP compiles some calls of built-in functions to one instruction
/// (`ZEND_FRAMELESS_ICALL_*`), which reads a variable when it runs, after the
/// arguments that follow it have been computed.
fn reads_variables_late(name: &Name, arguments: &[Argument]) -> bool {
    name.fallback.is_none()
        && arguments.len() == 2
        && arguments.iter().all(|a| matches!(a.kind, ArgumentKind::Positional(_)))
        && [&b"min"[..], b"max"].iter().any(|frameless| name.resolved.eq_ignore_ascii_case(frameless))
}

pub fn global_name(name: &[u8], span: Span) -> Name {
    Name { written: name.to_vec(), kind: NameKind::FullyQualified, resolved: name.to_vec(), fallback: None, span }
}

/// The property and hook of `parent::$property::hook`.
fn parent_hook<'a>(class: &'a ClassRef, method: &'a MemberName) -> Option<(&'a [u8], &'a [u8])> {
    let ClassRef::Expr(target) = class else {
        return None;
    };
    let ExprKind::StaticProperty { class: ClassRef::Name(parent), property } = &target.kind else {
        return None;
    };
    let ExprKind::Variable(property) = &property.kind else {
        return None;
    };
    let MemberName::Identifier(hook) = method else {
        return None;
    };
    let is_hook = hook.name.eq_ignore_ascii_case(b"get") || hook.name.eq_ignore_ascii_case(b"set");
    (parent.resolved.eq_ignore_ascii_case(b"parent") && is_hook).then_some((property.as_slice(), hook.name.as_slice()))
}

/// Whether an element belongs to what PHP holds as a temporary: a literal, a
/// constant, or `func_get_args()` where it is compiled to an instruction. A
/// property belongs to one only if what holds it is written as a literal.
fn is_of_temporary(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Index { base, .. } | ExprKind::Parenthesized(base) => is_of_temporary(base),
        ExprKind::Property { object, nullsafe: false, .. } => {
            !matches!(object.kind, ExprKind::Constant(_) | ExprKind::ClassConstant { .. }) && is_of_temporary(object)
        }
        ExprKind::Constant(_) | ExprKind::ClassConstant { .. } | ExprKind::String(_) | ExprKind::Array { .. } => true,
        ExprKind::Call { callee: Callee::Name(name), arguments } => {
            name.fallback.is_none() && arguments.is_empty() && name.resolved.eq_ignore_ascii_case(b"func_get_args")
        }
        _ => false,
    }
}

/// Whether an element is reached through `[]`.
fn appends(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Index { base, index } => index.is_none() || appends(base),
        ExprKind::Property { object, nullsafe: false, .. } => appends(object),
        _ => false,
    }
}
