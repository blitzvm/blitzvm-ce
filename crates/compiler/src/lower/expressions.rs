//! Expressions: values, operators and the ones that choose.

use super::places::{is_globals, is_writable};
use super::{Lowered, Lowering, unsupported};
use crate::bytecode::{Instruction, Register};
use blitz_runtime::{Array, Key, Value};
use blitz_syntax::ast::*;

type Operator = fn(Register, Register, Register) -> Instruction;

impl Lowering<'_> {
    /// Evaluates an expression whose value is not used.
    pub fn discard(&mut self, expr: &Expr) -> Lowered {
        let mark = self.code.mark();
        let line = expr.span.line;
        match &expr.kind {
            ExprKind::Assign { target, value } => self.assign(target, value, None)?,
            ExprKind::CompoundAssign { op, target, value } if *op != BinaryOp::Coalesce => {
                self.compound_assign(*op, target, value, None, line)?
            }
            ExprKind::PreIncrement(target) | ExprKind::PostIncrement(target) => {
                self.increment(target, true, false, None, line)?
            }
            ExprKind::PreDecrement(target) | ExprKind::PostDecrement(target) => {
                self.increment(target, false, false, None, line)?
            }
            _ => {
                let value = self.expression(expr)?;
                // A call whose result is thrown away says so, for `#[\NoDiscard]`.
                self.code.discard_result(value);
                if matches!(value, Register::Temporary(_)) {
                    self.code.emit(Instruction::Free { register: value }, line);
                }
            }
        }
        self.code.release(mark);
        Ok(())
    }

    /// Emits what computes the expression and says where its value is. A
    /// `?->` inside its chain of `->`, `::` and `[]` ends here.
    pub fn expression(&mut self, expr: &Expr) -> Lowered<Register> {
        self.chain(Value::Null, expr.span.line, |lowering| lowering.link(expr))
    }

    /// Lowers a whole chain: where a `?->` in it skips to, `skipped` is the
    /// value.
    pub fn chain(
        &mut self,
        skipped: Value,
        line: u32,
        lower: impl FnOnce(&mut Self) -> Lowered<Register>,
    ) -> Lowered<Register> {
        let outer = std::mem::take(&mut self.short);
        let value = lower(self);
        let skips = std::mem::replace(&mut self.short, outer);
        let value = value?;
        if skips.is_empty() {
            return Ok(value);
        }
        let dst = self.code.temporary();
        self.code.emit(Instruction::Copy { dst, source: value }, line);
        let end = self.code.emit(Instruction::Jump { to: 0 }, line);
        for skip in skips {
            self.code.land(skip);
        }
        let constant = self.code.constant_index(skipped);
        self.code.emit(Instruction::LoadConstant { dst, constant }, line);
        self.code.land(end);
        Ok(dst)
    }

    /// Like `expression`, for the object part of a chain such as `a->b`,
    /// `a->b()` or `a[0]`: a `?->` skips to where the whole chain ends.
    pub fn link(&mut self, expr: &Expr) -> Lowered<Register> {
        let line = expr.span.line;
        Ok(match &expr.kind {
            ExprKind::Null => self.code.constant(Value::Null, line),
            ExprKind::Bool(b) => self.code.constant(Value::Bool(*b), line),
            ExprKind::Int(i) => self.code.constant(Value::Int(*i), line),
            ExprKind::Float(f) => self.code.constant(Value::Float(*f), line),
            ExprKind::String(s) => self.code.constant(Value::str(s.clone()), line),
            ExprKind::Interpolated(parts) => self.interpolation(parts, line)?,
            // Parentheses do not end a `?->` chain.
            ExprKind::Parenthesized(inner) => self.link(inner)?,
            ExprKind::Variable(name) => self.variable(name, line)?,
            ExprKind::VariableVariable(inner) => {
                let name = self.expression(inner)?;
                let dst = self.code.temporary();
                self.code.emit(Instruction::FetchVariable { dst, name }, line);
                dst
            }
            ExprKind::Constant(name) => {
                let name = self.code.name(name);
                let dst = self.code.temporary();
                self.code.emit(Instruction::FetchConstant { dst, name }, line);
                dst
            }
            ExprKind::Array { items, .. } => self.array(items, line)?,
            ExprKind::Index { base, index: Some(index) } if is_globals(base) => {
                let name = self.expression(index)?;
                let dst = self.code.temporary();
                self.code.emit(Instruction::FetchGlobal { dst, name }, line);
                dst
            }
            ExprKind::Index { base, index: Some(index) } => {
                let base = self.link(base)?;
                let key = self.expression(index)?;
                if self.constant {
                    self.code.emit(Instruction::RequireNoObject { value: base }, line);
                }
                let dst = self.code.temporary();
                self.code.emit(Instruction::FetchElement { dst, base, key }, line);
                dst
            }
            ExprKind::Assign { target, value } => {
                let dst = self.code.temporary();
                self.assign(target, value, Some(dst))?;
                dst
            }
            ExprKind::AssignRef { target, source } => {
                let dst = self.code.temporary();
                self.assign_ref(target, source, Some(dst), line)?;
                dst
            }
            ExprKind::CompoundAssign { op: BinaryOp::Coalesce, target, value } => {
                self.coalesce_assign(target, value, line)?
            }
            ExprKind::CompoundAssign { op, target, value } => {
                let dst = self.code.temporary();
                self.compound_assign(*op, target, value, Some(dst), line)?;
                dst
            }
            ExprKind::PreIncrement(target) => self.increment_value(target, true, false, line)?,
            ExprKind::PreDecrement(target) => self.increment_value(target, false, false, line)?,
            ExprKind::PostIncrement(target) => self.increment_value(target, true, true, line)?,
            ExprKind::PostDecrement(target) => self.increment_value(target, false, true, line)?,
            ExprKind::Binary { op, left, right } => self.binary(*op, left, right, line)?,
            ExprKind::Unary { op, operand } => self.unary(*op, operand, line)?,
            ExprKind::Cast { kind, operand } => {
                let value = self.expression(operand)?;
                let dst = self.code.temporary();
                self.code.emit(Instruction::Cast { dst, kind: *kind, value }, line);
                dst
            }
            ExprKind::Conditional { condition, then, otherwise } => {
                self.conditional(condition, then.as_deref(), otherwise, line)?
            }
            ExprKind::Match { subject, arms } => self.match_expression(subject, arms, line)?,
            ExprKind::Print(inner) => {
                let value = self.expression(inner)?;
                self.code.emit(Instruction::Echo { value }, line);
                self.code.constant(Value::Int(1), line)
            }
            ExprKind::Isset(targets) => self.isset(targets, line)?,
            ExprKind::MethodCall { object, method, arguments, nullsafe } => {
                self.method_call(object, method, arguments, *nullsafe, line)?
            }
            ExprKind::StaticCall { class, method, arguments } => self.static_call(class, method, arguments, line)?,
            ExprKind::New { class, arguments } => self.new_object(class, arguments, line)?,
            ExprKind::Clone(arguments) => self.clone_object(arguments, line)?,
            ExprKind::Pipe { input, callable } => self.pipe(input, callable, line)?,
            ExprKind::Closure(decl) => self.closure(decl, false)?,
            ExprKind::ArrowFunction(decl) => self.closure(decl, true)?,
            ExprKind::Property { object, name, nullsafe } => {
                let object = self.link(object)?;
                if *nullsafe {
                    self.skip_if_null(object, line);
                }
                let mut member = self.member(name, line)?;
                if self.constant {
                    // The name has to be a string before the object is looked at.
                    if matches!(name, MemberName::Expr(_)) {
                        let dst = self.code.temporary();
                        self.code.emit(Instruction::Cast { dst, kind: CastKind::String, value: member }, line);
                        member = dst;
                    }
                    self.code.emit(Instruction::RequireEnum { object }, line);
                }
                let dst = self.code.temporary();
                self.code.emit(Instruction::FetchProperty { dst, object, member }, line);
                dst
            }
            ExprKind::StaticProperty { class, property } => {
                let class = self.class_operand(class)?;
                let member = self.static_member(property)?;
                let dst = self.code.temporary();
                self.code.emit(Instruction::FetchStaticProperty { dst, class, member }, line);
                dst
            }
            ExprKind::ClassConstant { class, name } => {
                let class = self.class_operand(class)?;
                let member = self.member(name, line)?;
                let dst = self.code.temporary();
                let constant = self.constant;
                let computed = matches!(name, MemberName::Expr(_));
                self.code.emit(Instruction::FetchClassConstant { dst, class, member, constant, computed }, line);
                dst
            }
            ExprKind::ClassName(class) => {
                let class = self.class_operand(class)?;
                let dst = self.code.temporary();
                let constant = self.constant;
                self.code.emit(Instruction::FetchClassName { dst, class, constant }, line);
                dst
            }
            ExprKind::Instanceof { value, class } => {
                let value = self.expression(value)?;
                let class = self.class_operand(class)?;
                let dst = self.code.temporary();
                self.code.emit(Instruction::Instanceof { dst, value, class }, line);
                dst
            }
            ExprKind::Throw(inner) => {
                let value = self.expression(inner)?;
                self.code.emit(Instruction::Throw { value }, line);
                // Nothing comes back, but every expression has a register.
                self.code.constant(Value::Null, line)
            }
            ExprKind::Silence(inner) => {
                let saved = self.code.temporary();
                self.code.emit(Instruction::BeginSilence { saved }, line);
                let value = self.expression(inner)?;
                let dst = self.code.temporary();
                self.code.emit(Instruction::Copy { dst, source: value }, line);
                self.code.emit(Instruction::EndSilence { saved }, line);
                dst
            }
            ExprKind::MagicConstant(which) => self.magic_constant(*which, line)?,
            ExprKind::Empty(target) => self.empty(target, line)?,
            ExprKind::Call { callee, arguments } => self.call(callee, arguments, line)?,
            ExprKind::Exit(arguments) => self.exit(arguments.as_deref(), expr.span)?,
            ExprKind::ShellExec(parts) => self.shell_exec(parts, expr.span)?,
            ExprKind::Yield { key, value } => self.yield_expression(key.as_deref(), value.as_deref(), line)?,
            ExprKind::YieldFrom(source) => {
                let source = self.expression(source)?;
                let delegate = self.code.temporary();
                self.code.emit(Instruction::DelegateStart { delegate, source }, line);
                let dst = self.code.temporary();
                self.code.emit(Instruction::YieldFrom { dst, delegate }, line);
                dst
            }
            ExprKind::Include { kind, path } => {
                let path = self.expression(path)?;
                let dst = self.code.temporary();
                self.code.emit(Instruction::Include { dst, kind: *kind, path }, line);
                dst
            }
            ExprKind::Eval(code) => {
                let code = self.expression(code)?;
                let dst = self.code.temporary();
                self.code.emit(Instruction::Eval { dst, code }, line);
                dst
            }
            _ => return unsupported("this expression", line),
        })
    }

    fn magic_constant(&mut self, which: MagicConstant, line: u32) -> Lowered<Register> {
        match which {
            MagicConstant::Line => Ok(self.code.constant(Value::Int(i64::from(line)), line)),
            MagicConstant::Namespace => {
                let namespace = self.namespace.clone();
                Ok(self.code.constant(Value::str(namespace), line))
            }
            _ => {
                let dst = self.code.temporary();
                self.code.emit(Instruction::Magic { dst, which }, line);
                Ok(dst)
            }
        }
    }

    fn yield_expression(&mut self, key: Option<&Expr>, value: Option<&Expr>, line: u32) -> Lowered<Register> {
        let key = match key {
            Some(key) => Some(self.expression(key)?),
            None => None,
        };
        match value {
            // A call may hand over a reference of its own.
            Some(value)
                if self.by_reference
                    && (is_writable(value)
                        || matches!(value.kind, ExprKind::Call { .. } | ExprKind::MethodCall { .. } | ExprKind::StaticCall { .. })) =>
            {
                let place = self.place(value)?;
                self.code.emit(Instruction::YieldReference { key, place }, line);
            }
            _ => {
                let value = match value {
                    Some(value) => Some(self.expression(value)?),
                    None => None,
                };
                self.code.emit(Instruction::Yield { key, value }, line);
            }
        }
        let dst = self.code.temporary();
        self.code.emit(Instruction::Received { dst }, line);
        Ok(dst)
    }

    pub fn skip_if_null(&mut self, value: Register, line: u32) {
        let jump = self.code.emit(Instruction::JumpIfNull { value, to: 0 }, line);
        self.short.push(jump);
    }

    pub fn interpolation(&mut self, parts: &[InterpolationPart], line: u32) -> Lowered<Register> {
        let mut result = None;
        for part in parts {
            let mut value = self.expression(&part.expr)?;
            // The first part becomes text before the others are evaluated.
            if result.is_none() && parts.len() > 1 && matches!(value, Register::Variable(_)) {
                let text = self.code.temporary();
                self.code.emit(Instruction::Cast { dst: text, kind: CastKind::String, value }, part.expr.span.line);
                value = text;
            }
            result = Some(match result {
                None => value,
                Some(left) => {
                    let dst = self.code.temporary();
                    self.code.emit(Instruction::Concat { dst, left, right: value }, part.expr.span.line);
                    dst
                }
            });
        }
        let value = match result {
            Some(value) => value,
            None => self.code.constant(Value::str(Vec::new()), line),
        };
        // A single part still has to become a string.
        if parts.len() > 1 {
            return Ok(value);
        }
        let dst = self.code.temporary();
        self.code.emit(Instruction::Cast { dst, kind: CastKind::String, value }, line);
        Ok(dst)
    }

    fn array(&mut self, items: &[ArrayItem], line: u32) -> Lowered<Register> {
        // An array of literals is a constant, as in PHP: all who have it
        // share one, and the cycle collector does not count it.
        if let Some(constant) = literal_array(items) {
            return Ok(self.code.constant(constant, line));
        }
        let array = self.code.temporary();
        self.code.emit(Instruction::NewArray { dst: array }, line);
        for item in items {
            let (key, value, by_ref) = match item {
                ArrayItem::Value { key, value, by_ref } => (key, value, *by_ref),
                ArrayItem::Spread(expr) => {
                    let source = self.expression(expr)?;
                    if self.constant {
                        self.code.emit(Instruction::RequireArray { value: source }, expr.span.line);
                    }
                    self.code.emit(Instruction::ArraySpread { array, source }, expr.span.line);
                    continue;
                }
                ArrayItem::Hole(_) => return unsupported("an empty element in an array", line),
            };
            let at = value.span.line;
            if by_ref {
                let key = match key {
                    Some(key) => Some(self.expression(key)?),
                    None => None,
                };
                let source = self.place(value)?;
                self.code.emit(Instruction::ArrayBind { array, key, source }, at);
                continue;
            }
            match key {
                Some(key) => {
                    let key = self.expression(key)?;
                    let value = self.expression(value)?;
                    self.code.emit(Instruction::ArrayInsert { array, key, value }, at);
                }
                None => {
                    let value = self.expression(value)?;
                    self.code.emit(Instruction::ArrayPush { array, value }, at);
                }
            }
        }
        Ok(array)
    }

    fn binary(&mut self, op: BinaryOp, left: &Expr, right: &Expr, line: u32) -> Lowered<Register> {
        let operator: Operator = match op {
            BinaryOp::And => return self.and_or(left, right, false, line),
            BinaryOp::Or => return self.and_or(left, right, true, line),
            BinaryOp::Coalesce => return self.coalesce(left, right, line),
            BinaryOp::Add => |dst, left, right| Instruction::Add { dst, left, right },
            BinaryOp::Subtract => |dst, left, right| Instruction::Subtract { dst, left, right },
            BinaryOp::Multiply => |dst, left, right| Instruction::Multiply { dst, left, right },
            BinaryOp::Divide => |dst, left, right| Instruction::Divide { dst, left, right },
            BinaryOp::Modulo => |dst, left, right| Instruction::Modulo { dst, left, right },
            BinaryOp::Power => |dst, left, right| Instruction::Power { dst, left, right },
            BinaryOp::Concat => |dst, left, right| Instruction::Concat { dst, left, right },
            BinaryOp::ShiftLeft => |dst, left, right| Instruction::ShiftLeft { dst, left, right },
            BinaryOp::ShiftRight => |dst, left, right| Instruction::ShiftRight { dst, left, right },
            BinaryOp::BitAnd => |dst, left, right| Instruction::BitAnd { dst, left, right },
            BinaryOp::BitOr => |dst, left, right| Instruction::BitOr { dst, left, right },
            BinaryOp::BitXor => |dst, left, right| Instruction::BitXor { dst, left, right },
            BinaryOp::Xor => |dst, left, right| Instruction::BoolXor { dst, left, right },
            BinaryOp::Equal => |dst, left, right| Instruction::Equal { dst, left, right },
            BinaryOp::NotEqual => |dst, left, right| Instruction::NotEqual { dst, left, right },
            BinaryOp::Identical => |dst, left, right| Instruction::Identical { dst, left, right },
            BinaryOp::NotIdentical => |dst, left, right| Instruction::NotIdentical { dst, left, right },
            BinaryOp::Less => |dst, left, right| Instruction::Less { dst, left, right },
            BinaryOp::LessOrEqual => |dst, left, right| Instruction::LessOrEqual { dst, left, right },
            // PHP has no instructions for these: the operands change places.
            BinaryOp::Greater => |dst, left, right| Instruction::Less { dst, left: right, right: left },
            BinaryOp::GreaterOrEqual => {
                |dst, left, right| Instruction::LessOrEqual { dst, left: right, right: left }
            }
            BinaryOp::Spaceship => |dst, left, right| Instruction::Spaceship { dst, left, right },
        };
        // PHP's machine takes a literal second in the operations where the
        // order makes no difference, which shows in the message for operands
        // of the wrong types.
        let literal = |e: &Expr| {
            use ExprKind::{Array, Bool, Float, Int, Null, String};
            matches!(e.kind, Null | Bool(_) | Int(_) | Float(_) | String(_) | Array { .. })
        };
        let commutative = matches!(
            op,
            BinaryOp::Multiply | BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor
        ) || matches!(op, BinaryOp::Equal | BinaryOp::NotEqual | BinaryOp::Identical | BinaryOp::NotIdentical);
        let swap = commutative && literal(left) && !literal(right);
        // What a `function &f()` returned is taken as a value before the other
        // operand can change it.
        let by_call = matches!(left.kind, ExprKind::Call { .. } | ExprKind::MethodCall { .. } | ExprKind::StaticCall { .. });
        let mut left = self.expression(left)?;
        if by_call {
            let value = self.code.temporary();
            self.code.emit(Instruction::Copy { dst: value, source: left }, line);
            left = value;
        }
        let right = self.expression(right)?;
        let (left, right) = if swap { (right, left) } else { (left, right) };
        let dst = self.code.temporary();
        self.code.emit(operator(dst, left, right), line);
        Ok(dst)
    }

    /// `&&` and `||` give a boolean and do not evaluate the right side when
    /// the left one decides.
    fn and_or(&mut self, left: &Expr, right: &Expr, is_or: bool, line: u32) -> Lowered<Register> {
        let jump = |condition| match is_or {
            true => Instruction::JumpIfTrue { condition, to: 0 },
            false => Instruction::JumpIfFalse { condition, to: 0 },
        };
        let left = self.expression(left)?;
        let first = self.code.emit(jump(left), line);
        let right = self.expression(right)?;
        let second = self.code.emit(jump(right), line);
        let dst = self.code.temporary();
        let constant = self.code.constant_index(Value::Bool(!is_or));
        self.code.emit(Instruction::LoadConstant { dst, constant }, line);
        let end = self.code.emit(Instruction::Jump { to: 0 }, line);
        self.code.land(first);
        self.code.land(second);
        let constant = self.code.constant_index(Value::Bool(is_or));
        self.code.emit(Instruction::LoadConstant { dst, constant }, line);
        self.code.land(end);
        Ok(dst)
    }

    /// `left ?? right`: the left side is read without warnings.
    fn coalesce(&mut self, left: &Expr, right: &Expr, line: u32) -> Lowered<Register> {
        let dst = self.code.temporary();
        let left = self.quiet(left)?;
        self.code.emit(Instruction::Copy { dst, source: left }, line);
        let done = self.code.emit(Instruction::JumpIfNotNull { value: dst, to: 0 }, line);
        let right = self.expression(right)?;
        self.code.emit(Instruction::Copy { dst, source: right }, line);
        self.code.land(done);
        Ok(dst)
    }

    /// PHP writes `+x` and `-x` as multiplications.
    fn unary(&mut self, op: UnaryOp, operand: &Expr, line: u32) -> Lowered<Register> {
        let value = self.expression(operand)?;
        let dst = self.code.temporary();
        let instruction = match op {
            UnaryOp::Not => Instruction::Not { dst, value },
            UnaryOp::BitNot => Instruction::BitNot { dst, value },
            UnaryOp::Plus | UnaryOp::Minus => {
                let factor = if op == UnaryOp::Plus { 1 } else { -1 };
                let right = self.code.constant(Value::Int(factor), line);
                Instruction::Multiply { dst, left: value, right }
            }
        };
        self.code.emit(instruction, line);
        Ok(dst)
    }

    fn conditional(&mut self, condition: &Expr, then: Option<&Expr>, otherwise: &Expr, line: u32) -> Lowered<Register> {
        let dst = self.code.temporary();
        let condition = self.expression(condition)?;
        let end = match then {
            Some(then) => {
                let skip = self.code.emit(Instruction::JumpIfFalse { condition, to: 0 }, line);
                let value = self.expression(then)?;
                self.code.emit(Instruction::Copy { dst, source: value }, then.span.line);
                let end = self.code.emit(Instruction::Jump { to: 0 }, line);
                self.code.land(skip);
                end
            }
            None => {
                self.code.emit(Instruction::Copy { dst, source: condition }, line);
                self.code.emit(Instruction::JumpIfTrueKeep { value: dst, to: 0 }, line)
            }
        };
        let value = self.expression(otherwise)?;
        self.code.emit(Instruction::Copy { dst, source: value }, otherwise.span.line);
        self.code.land(end);
        Ok(dst)
    }

    /// All conditions are tried in order, then the default.
    fn match_expression(&mut self, subject: &Expr, arms: &[MatchArm], line: u32) -> Lowered<Register> {
        let at = subject.span.line;
        // A variable is compared as it is when each condition has been computed.
        let computed = arms.iter().filter_map(|a| a.conditions.as_ref()).flatten().any(|condition| {
            use ExprKind::{Float, Int, Null, String};
            !matches!(condition.kind, Null | ExprKind::Bool(_) | Int(_) | Float(_) | String(_))
        });
        let subject = match subject.kind {
            ExprKind::Variable(_) if computed => self.expression(subject)?,
            _ => self.held(subject, at)?,
        };
        let dst = self.code.temporary();
        let mut tests = Vec::new();
        for (arm, conditions) in arms.iter().enumerate().filter_map(|(i, a)| Some((i, a.conditions.as_ref()?))) {
            for condition in conditions {
                let value = self.expression(condition)?;
                let found = self.code.temporary();
                self.code.emit(Instruction::CaseIdentical { dst: found, subject, value }, condition.span.line);
                let jump = Instruction::JumpIfTrue { condition: found, to: 0 };
                tests.push((arm, self.code.emit(jump, condition.span.line)));
            }
        }
        let otherwise = self.code.emit(Instruction::Jump { to: 0 }, line);
        let mut ends = Vec::new();
        for (i, arm) in arms.iter().enumerate() {
            for (_, jump) in tests.iter().filter(|(of, _)| *of == i) {
                self.code.land(*jump);
            }
            if arm.conditions.is_none() {
                self.code.land(otherwise);
            }
            if matches!(subject, Register::Temporary(_)) {
                self.code.emit(Instruction::Free { register: subject }, arm.span.line);
            }
            let value = self.expression(&arm.body)?;
            self.code.emit(Instruction::Copy { dst, source: value }, arm.body.span.line);
            ends.push(self.code.emit(Instruction::Jump { to: 0 }, arm.span.line));
        }
        if arms.iter().all(|a| a.conditions.is_some()) {
            self.code.land(otherwise);
            self.code.emit(Instruction::MatchFailed { subject }, line);
        }
        for end in ends {
            self.code.land(end);
        }
        Ok(dst)
    }
}

/// The value of an array literal of nothing but literals.
fn literal_array(items: &[ArrayItem]) -> Option<Value> {
    let mut array = Array::new();
    for item in items {
        let ArrayItem::Value { key, value, by_ref: false } = item else {
            return None;
        };
        let value = literal_value(value)?;
        match key.as_ref().map(|key| &key.kind) {
            None => {
                if !array.push(value) {
                    return None;
                }
            }
            Some(ExprKind::Int(number)) => array.set(Key::Int(*number), value),
            Some(ExprKind::String(text)) => array.set(Key::from_bytes(text), value),
            // Other keys are converted, with their messages, when run.
            Some(_) => return None,
        }
    }
    Some(Value::array(array))
}

pub(super) fn literal_value(expr: &Expr) -> Option<Value> {
    Some(match &expr.kind {
        ExprKind::Null => Value::Null,
        ExprKind::Bool(value) => Value::Bool(*value),
        ExprKind::Int(value) => Value::Int(*value),
        ExprKind::Float(value) => Value::Float(*value),
        ExprKind::String(text) => Value::str(text.clone()),
        ExprKind::Array { items, .. } => return literal_array(items),
        _ => return None,
    })
}
