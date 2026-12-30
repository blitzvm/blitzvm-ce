//! Operators, casts and `echo`. What each operator does to values is in
//! `ops.rs`.

use super::frame::Frame;
use crate::control::Result;
use crate::interp::Interp;
use blitz_compiler::bytecode::Register;
use blitz_runtime::Value;
use blitz_syntax::ast::{BinaryOp, CastKind, UnaryOp};

impl Interp {
    fn operate(&self, frame: &mut Frame, operator: BinaryOp, dst: Register, left: Register, right: Register) -> Result<()> {
        let a = self.read(frame, left)?;
        let b = self.read(frame, right)?;
        let result = self.arithmetic(operator, a, b)?;
        self.store(frame, dst, result);
        Ok(())
    }

    pub(super) fn add(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::Add, dst, left, right)
    }

    pub(super) fn subtract(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::Subtract, dst, left, right)
    }

    pub(super) fn multiply(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::Multiply, dst, left, right)
    }

    pub(super) fn divide(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::Divide, dst, left, right)
    }

    pub(super) fn modulo(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::Modulo, dst, left, right)
    }

    pub(super) fn power_of(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::Power, dst, left, right)
    }

    pub(super) fn concat(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        // PHP turns the left operand into text before it looks at the right
        // one, which a `__toString` can have changed by then.
        // An undefined variable warns first, so only defined ones go this way.
        let held = match left {
            Register::Variable(i) => self.quietly(frame, i as usize),
            Register::Temporary(_) => self.peek(frame, left)?,
        };
        if let Value::Object(_) = held
            && let Register::Variable(i) = right
            && !matches!(self.quietly(frame, i as usize), Value::Uninit)
        {
            let text = self.read(frame, left)?;
            let text = Value::String(self.to_string(&text)?);
            let right = self.read(frame, right)?;
            let result = self.arithmetic(BinaryOp::Concat, text, right)?;
            self.store(frame, dst, result);
            return Ok(());
        }
        self.operate(frame, BinaryOp::Concat, dst, left, right)
    }

    pub(super) fn shift_left(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::ShiftLeft, dst, left, right)
    }

    pub(super) fn shift_right(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::ShiftRight, dst, left, right)
    }

    pub(super) fn bit_and(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::BitAnd, dst, left, right)
    }

    pub(super) fn bit_or(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::BitOr, dst, left, right)
    }

    pub(super) fn bit_xor(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::BitXor, dst, left, right)
    }

    pub(super) fn bool_xor(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::Xor, dst, left, right)
    }

    pub(super) fn equal(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::Equal, dst, left, right)
    }

    pub(super) fn not_equal(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::NotEqual, dst, left, right)
    }

    pub(super) fn identical_to(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::Identical, dst, left, right)
    }

    pub(super) fn not_identical(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::NotIdentical, dst, left, right)
    }

    pub(super) fn less(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::Less, dst, left, right)
    }

    pub(super) fn less_or_equal(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::LessOrEqual, dst, left, right)
    }

    pub(super) fn spaceship(&self, frame: &mut Frame, dst: Register, left: Register, right: Register) -> Result<()> {
        self.operate(frame, BinaryOp::Spaceship, dst, left, right)
    }

    fn apply(&self, frame: &mut Frame, operator: UnaryOp, dst: Register, value: Register) -> Result<()> {
        let value = self.read(frame, value)?;
        let result = self.unary(operator, value)?;
        self.store(frame, dst, result);
        Ok(())
    }

    pub(super) fn bit_not(&self, frame: &mut Frame, dst: Register, value: Register) -> Result<()> {
        self.apply(frame, UnaryOp::BitNot, dst, value)
    }

    pub(super) fn not(&self, frame: &mut Frame, dst: Register, value: Register) -> Result<()> {
        self.apply(frame, UnaryOp::Not, dst, value)
    }

    pub(super) fn cast_value(&self, frame: &mut Frame, dst: Register, kind: CastKind, value: Register) -> Result<()> {
        let value = self.read(frame, value)?;
        let result = self.cast(kind, value)?;
        self.store(frame, dst, result);
        Ok(())
    }

    pub(super) fn case_equal(&self, frame: &mut Frame, dst: Register, subject: Register, value: Register) -> Result<()> {
        let subject = self.peek(frame, subject)?;
        let value = self.read(frame, value)?;
        let equal = self.loose_equals(&subject, &value)?;
        self.store(frame, dst, Value::Bool(equal));
        Ok(())
    }

    pub(super) fn case_identical(&self, frame: &mut Frame, dst: Register, subject: Register, value: Register) -> Result<()> {
        let subject = self.peek(frame, subject)?;
        let value = self.read(frame, value)?;
        let same = self.identical(&subject, &value)?;
        self.store(frame, dst, Value::Bool(same));
        Ok(())
    }

    pub(super) fn match_failed(&self, frame: &mut Frame, subject: Register) -> Result<()> {
        let subject = self.read(frame, subject)?;
        let limit = self.ini.get_int("zend.exception_string_param_max_len").max(0) as usize;
        let hidden = self.ini.get_bool("zend.exception_ignore_args");
        let shown = match &subject {
            Value::Bool(_) if hidden => "of type bool".into(),
            _ if hidden => format!("of type {}", subject.type_name()),
            Value::Object(o) if self.class_of(o).is_enum() => {
                let case = o.props.borrow().get_str("name").unwrap_or_default();
                let case = self.to_string(&case)?;
                format!("{}::{}", String::from_utf8_lossy(&o.class_name()), String::from_utf8_lossy(&case))
            }
            Value::Object(_) | Value::Array(_) => format!("of type {}", subject.type_name()),
            Value::String(_) if limit == 0 => "of type string".into(),
            // Quoted, shortened and escaped as a trace shows an argument.
            Value::String(_) => {
                let mut quoted = Vec::new();
                self.trace_argument(&mut quoted, &subject);
                String::from_utf8_lossy(&quoted).into_owned()
            }
            other => String::from_utf8_lossy(&self.export_scalar(other)).into_owned(),
        };
        Err(self.throw_new("UnhandledMatchError", format!("Unhandled match case {shown}")))
    }

    pub(super) fn echo_value(&self, frame: &mut Frame, value: Register) -> Result<()> {
        let value = self.read(frame, value)?;
        let text = self.to_string(&value)?;
        self.echo(&text)
    }
}
