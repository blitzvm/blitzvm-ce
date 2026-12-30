//! What may be written to, and what may follow `new`.

use mago_span::HasSpan;
use mago_syntax::cst;

use super::super::context::{ARROWS, Context};
use super::Grammar;

/// PHP's `variable` rule.
fn is_variable(expression: &cst::Expression<'_>) -> bool {
    use cst::Expression as E;
    matches!(
        expression,
        E::Variable(_)
            | E::ArrayAccess(_)
            | E::ArrayAppend(_)
            | E::Call(_)
            | E::Access(cst::Access::Property(_))
            | E::Access(cst::Access::NullSafeProperty(_))
            | E::Access(cst::Access::StaticProperty(_))
    )
}

fn is_number_or_string(expression: &cst::Expression<'_>) -> bool {
    matches!(expression, cst::Expression::Literal(_))
}

/// A class written by its name.
fn is_name(expression: &cst::Expression<'_>) -> bool {
    use cst::Expression as E;
    matches!(
        expression,
        E::Identifier(_) | E::ConstantAccess(_) | E::Self_(_) | E::Static(_) | E::Parent(_)
    )
}

/// `new A` without its parentheses.
fn is_bare_new(expression: &cst::Expression<'_>) -> bool {
    matches!(expression, cst::Expression::Instantiation(new) if new.argument_list.is_none())
}

impl Grammar<'_> {
    /// Something that is only read where PHP wants a variable.
    fn not_a_variable(&mut self, expression: &cst::Expression<'_>) {
        let span = expression.span();
        if is_number_or_string(expression) {
            self.unexpected(span.start.offset, None);
        } else if is_bare_new(expression) {
            self.unexpected(span.end.offset, Some("\"(\""));
        } else {
            // A constant could still be followed by an access.
            self.unexpected(span.end.offset, Some(ARROWS));
        }
    }

    pub(super) fn check_assignment(&mut self, assignment: &cst::Assignment<'_>) {
        use cst::Expression as E;
        let operator = assignment.operator.span().start.offset;
        let plain = matches!(assignment.operator, cst::AssignmentOperator::Assign(_));
        match assignment.lhs {
            E::Array(_) if plain => {}
            E::List(list) if plain => self.targets.push(list.span().start.offset),
            target if is_variable(target) => {}
            _ => self.unexpected(operator, None),
        }
        if plain
            && let E::UnaryPrefix(prefix) = assignment.rhs
            && matches!(prefix.operator, cst::UnaryPrefixOperator::Reference(_))
            && !is_variable(prefix.operand)
        {
            self.not_a_variable(prefix.operand);
        }
    }

    pub(super) fn check_prefix(&mut self, prefix: &cst::UnaryPrefix<'_>) {
        use cst::UnaryPrefixOperator as U;
        match prefix.operator {
            U::PreIncrement(_) | U::PreDecrement(_) if !is_variable(prefix.operand) => {
                match prefix.operand {
                    cst::Expression::UnaryPostfix(postfix) => {
                        self.unexpected(postfix.operator.span().start.offset, None);
                    }
                    operand => self.unexpected(operand.span().start.offset, None),
                }
            }
            U::VoidCast(..) => {
                let start = prefix.span().start.offset;
                if !self.void_casts.contains(&start) {
                    self.unexpected(start, None);
                }
            }
            _ => {}
        }
    }

    pub(super) fn allow_void_cast(&mut self, expression: &cst::Expression<'_>) {
        if let cst::Expression::UnaryPrefix(prefix) = expression
            && matches!(prefix.operator, cst::UnaryPrefixOperator::VoidCast(..))
        {
            self.void_casts.push(prefix.span().start.offset);
        }
    }

    pub(super) fn check_postfix(&mut self, postfix: &cst::UnaryPostfix<'_>) {
        if !is_variable(postfix.operand) {
            self.unexpected(postfix.operator.span().start.offset, None);
        }
    }

    pub(super) fn check_foreach(&mut self, foreach: &cst::Foreach<'_>) {
        let targets = match &foreach.target {
            cst::ForeachTarget::Value(target) => [None, Some(target.value)],
            cst::ForeachTarget::KeyValue(target) => [Some(target.key), Some(target.value)],
        };
        if let [Some(cst::Expression::UnaryPrefix(key)), _] = targets
            && matches!(key.operator, cst::UnaryPrefixOperator::Reference(_))
        {
            self.fatal(key.span().start.offset, "Key element cannot be a reference");
        }
        for target in targets.into_iter().flatten() {
            let target = match target {
                cst::Expression::UnaryPrefix(prefix)
                    if matches!(prefix.operator, cst::UnaryPrefixOperator::Reference(_)) =>
                {
                    prefix.operand
                }
                target => target,
            };
            match target {
                cst::Expression::List(list) => self.targets.push(list.span().start.offset),
                cst::Expression::Array(_) => {}
                target if is_variable(target) => {}
                target => self.not_a_variable(target),
            }
        }
    }

    pub(super) fn check_elements<'a, 'arena: 'a>(
        &mut self,
        elements: impl Iterator<Item = &'a cst::ArrayElement<'arena>>,
    ) {
        for element in elements {
            let value = match element {
                cst::ArrayElement::KeyValue(pair) => pair.value,
                cst::ArrayElement::Value(element) => element.value,
                _ => continue,
            };
            match value {
                cst::Expression::List(list) => self.targets.push(list.span().start.offset),
                cst::Expression::UnaryPrefix(prefix)
                    if matches!(prefix.operator, cst::UnaryPrefixOperator::Reference(_))
                        && !is_variable(prefix.operand) =>
                {
                    self.not_a_variable(prefix.operand);
                }
                _ => {}
            }
        }
    }

    /// `list()` only stands where something is assigned to it.
    pub(super) fn check_list(&mut self, list: &cst::List<'_>) {
        self.check_elements(list.elements.iter());
        if !self.targets.contains(&list.span().start.offset) {
            self.unexpected(list.span().end.offset, Some("\"=\""));
        }
    }

    pub(super) fn check_unset(&mut self, unset: &cst::Unset<'_>) {
        if unset.values.is_empty() {
            self.unexpected(unset.right_parenthesis.start.offset, None);
        }
        for value in unset.values.iter() {
            match value {
                value if is_variable(value) => {}
                cst::Expression::Instantiation(_) => {
                    self.unexpected(value.span().end.offset, Some(ARROWS));
                }
                cst::Expression::Binary(binary) => {
                    self.unexpected(binary.operator.span().start.offset, Some(ARROWS));
                }
                value => self.not_a_variable(value),
            }
        }
    }

    /// The class after `new` is a name, a variable or a parenthesized
    /// expression. A name can only be followed by `::$property`.
    /// `$a{0}`, which PHP 8 has no rule for and mago reads as `$a[0]`.
    pub(super) fn check_brace_offset(&mut self, access: &cst::ArrayAccess<'_>) {
        let at = access.left_bracket.start.offset;
        if self.source.bytes[at as usize] != b'{' {
            return;
        }
        let index = self.lexemes.partition_point(|t| t.start < at);
        let expected = Context::new(self.lexemes, index).brace_offset();
        self.unexpected(at, expected);
    }

    pub(super) fn check_instantiation(&mut self, new: &cst::Instantiation<'_>) {
        if is_number_or_string(new.class) {
            self.unexpected(new.class.span().start.offset, Some("\"class\""));
        }
        self.check_class_reference(new.class);
    }

    fn check_class_reference(&mut self, class: &cst::Expression<'_>) {
        use cst::Access as A;
        use cst::Call as C;
        use cst::Expression as E;
        let (base, operator) = match class {
            E::Access(A::Property(it)) => (it.object, it.arrow),
            E::Access(A::NullSafeProperty(it)) => (it.object, it.question_mark_arrow),
            E::ArrayAccess(it) => (it.array, it.left_bracket),
            E::ArrayAppend(it) => (it.array, it.left_bracket),
            E::Call(C::Method(it)) => (it.object, it.arrow),
            E::Access(A::StaticProperty(it)) => return self.check_class_reference(it.class),
            E::Access(A::ClassConstant(it)) if is_name(it.class) => {
                let colons = it.double_colon.start.offset;
                return self.unexpected_after(colons, Some("variable or \"$\""));
            }
            E::Call(C::StaticMethod(it)) if is_name(it.class) => {
                let colons = it.double_colon.start.offset;
                return self.unexpected_after(colons, Some("variable or \"$\""));
            }
            _ => return,
        };
        if is_name(base) {
            self.unexpected_dereference(operator.start.offset);
        } else {
            self.check_class_reference(base);
        }
    }

    /// Only `new A()` can be indexed or have members taken without
    /// parentheses around it.
    pub(super) fn check_dereferenced_new(&mut self, expression: &cst::Expression<'_>) {
        use cst::Access as A;
        use cst::Call as C;
        use cst::Expression as E;
        match expression {
            E::Access(A::Property(it)) if is_bare_new(it.object) => {
                self.unexpected_dereference(it.arrow.start.offset);
            }
            E::Access(A::NullSafeProperty(it)) if is_bare_new(it.object) => {
                self.unexpected_dereference(it.question_mark_arrow.start.offset);
            }
            E::ArrayAccess(it) if is_bare_new(it.array) => {
                self.unexpected_dereference(it.left_bracket.start.offset);
            }
            E::ArrayAppend(it) if is_bare_new(it.array) => {
                self.unexpected_dereference(it.left_bracket.start.offset);
            }
            E::Call(C::Method(it)) if is_bare_new(it.object) => {
                self.unexpected(it.arrow.start.offset, None);
            }
            // `new A::$b` names a class, so only a variable may follow.
            E::Access(A::ClassConstant(it)) if is_bare_new(it.class) => {
                self.unexpected_after(it.double_colon.start.offset, Some("variable or \"$\""));
            }
            E::Call(C::StaticMethod(it)) if is_bare_new(it.class) => {
                self.unexpected_after(it.double_colon.start.offset, Some("variable or \"$\""));
            }
            E::Assignment(it) if is_bare_new(it.lhs) => {
                self.unexpected(it.operator.span().start.offset, None);
            }
            _ => {}
        }
    }

    /// The token after a bare `new A`, where the list of what could come
    /// instead depends on the statement.
    fn unexpected_dereference(&mut self, at: u32) {
        let index = self.lexemes.partition_point(|t| t.start < at);
        let found = crate::diagnose::statement_end_error(self.source, self.lexemes, index);
        self.report(found);
    }
}
