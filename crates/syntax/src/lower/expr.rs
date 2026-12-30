//! Expressions other than calls and strings.

use std::rc::Rc;
use mago_syntax::cst;

use super::Lowerer;
use super::literal::literal;
use crate::ast::{
    ArrayItem, ArraySyntax, BinaryOp, CastKind, ClassRef, Expr, ExprKind, Identifier, IncludeKind,
    MagicConstant, MatchArm, MemberName, NameKind, Span, UnaryOp,
};
use crate::error::ErrorKind;

/// `&$value` as mago gives it: the expression, and whether there was an `&`.
pub(super) fn without_reference<'a, 'arena>(
    expression: &'a cst::Expression<'arena>,
) -> (&'a cst::Expression<'arena>, bool) {
    match expression {
        cst::Expression::UnaryPrefix(prefix)
            if matches!(prefix.operator, cst::UnaryPrefixOperator::Reference(_)) =>
        {
            (prefix.operand, true)
        }
        _ => (expression, false),
    }
}

impl Lowerer<'_> {
    pub(super) fn boxed(&mut self, expression: &cst::Expression<'_>) -> Box<Expr> {
        Box::new(self.expression(expression))
    }

    pub(super) fn optional(
        &mut self,
        expression: Option<&cst::Expression<'_>>,
    ) -> Option<Box<Expr>> {
        expression.map(|e| self.boxed(e))
    }

    pub(super) fn expressions<'a, 'arena: 'a>(
        &mut self,
        expressions: impl Iterator<Item = &'a &'arena cst::Expression<'arena>>,
    ) -> Vec<Expr> {
        expressions.map(|e| self.expression(e)).collect()
    }

    pub(super) fn expression(&mut self, expression: &cst::Expression<'_>) -> Expr {
        use cst::Expression as E;
        let span = self.span(expression);
        let kind = match expression {
            E::Literal(it) => literal(it),
            E::CompositeString(it) => self.composite_string(it),
            E::Variable(it) => return self.variable(it),
            E::Parenthesized(it) => ExprKind::Parenthesized(self.boxed(it.expression)),
            E::Binary(it) => self.binary(it),
            E::UnaryPrefix(it) => self.unary_prefix(it),
            E::UnaryPostfix(it) => {
                let operand = self.boxed(it.operand);
                match it.operator {
                    cst::UnaryPostfixOperator::PostIncrement(_) => ExprKind::PostIncrement(operand),
                    cst::UnaryPostfixOperator::PostDecrement(_) => ExprKind::PostDecrement(operand),
                }
            }
            E::Assignment(it) => self.assignment(it),
            E::Conditional(it) => ExprKind::Conditional {
                condition: self.boxed(it.condition),
                then: self.optional(it.then),
                otherwise: self.boxed(it.r#else),
            },
            E::Array(it) => ExprKind::Array {
                syntax: ArraySyntax::Short,
                items: self.array_items(it.elements.iter()),
            },
            E::LegacyArray(it) => ExprKind::Array {
                syntax: ArraySyntax::Long,
                items: self.array_items(it.elements.iter()),
            },
            E::List(it) => ExprKind::Array {
                syntax: ArraySyntax::List,
                items: self.array_items(it.elements.iter()),
            },
            E::ArrayAccess(it) => ExprKind::Index {
                base: self.boxed(it.array),
                index: Some(self.boxed(it.index)),
            },
            E::ArrayAppend(it) => ExprKind::Index {
                base: self.boxed(it.array),
                index: None,
            },
            E::ConstantAccess(it) => ExprKind::Constant(self.constant_name(&it.name)),
            E::Identifier(it) => ExprKind::Constant(self.constant_name(it)),
            E::Self_(word) | E::Static(word) | E::Parent(word) => {
                ExprKind::Constant(self.literal_name(word.value, span))
            }
            E::MagicConstant(it) => match (magic_constant(it), &self.trait_name, &self.property_name) {
                (MagicConstant::Trait, Some(name), _) => ExprKind::String(name.clone()),
                // Fixed where it is written, as `__TRAIT__` is: also in the
                // attributes and default of the property.
                (MagicConstant::Property, _, Some(name)) => ExprKind::String(name.clone()),
                (constant, _, _) => ExprKind::MagicConstant(constant),
            },
            E::Access(it) => self.access(it),
            E::Call(it) => self.call(it),
            E::PartialApplication(it) => self.partial_application(it),
            E::Instantiation(it) => self.instantiation(it),
            E::AnonymousClass(it) => self.anonymous_class(it),
            E::Clone(it) => self.clone_(it),
            E::Construct(it) => self.construct(it),
            E::Closure(it) => ExprKind::Closure(Rc::new(self.closure(it))),
            E::ArrowFunction(it) => ExprKind::ArrowFunction(Rc::new(self.arrow_function(it))),
            E::Match(it) => self.match_(it),
            E::Yield(it) => self.yield_(it),
            E::Throw(it) => ExprKind::Throw(self.boxed(it.exception)),
            E::Pipe(it) => ExprKind::Pipe {
                input: self.boxed(it.input),
                callable: self.boxed(it.callable),
            },
            _ => {
                self.reject(ErrorKind::Parse, "syntax error", span.line);
                ExprKind::Null
            }
        };
        let line = line_of_work(&kind).unwrap_or(span.line);
        Expr { kind, span: Span { line, ..span } }
    }

    pub(super) fn variable(&mut self, variable: &cst::Variable<'_>) -> Expr {
        let span = self.span(variable);
        let kind = match variable {
            cst::Variable::Direct(direct) => ExprKind::Variable(self.variable_name(direct).name),
            cst::Variable::Indirect(braced) => self.indirect_variable(braced.expression),
            cst::Variable::Nested(nested) => {
                ExprKind::VariableVariable(Box::new(self.variable(nested.variable)))
            }
        };
        Expr { kind, span }
    }

    /// `${expr}`. A literal string is the same as writing the name.
    pub(super) fn indirect_variable(&mut self, expression: &cst::Expression<'_>) -> ExprKind {
        let name = self.expression(expression);
        match name.kind {
            ExprKind::String(name) => ExprKind::Variable(name),
            _ => ExprKind::VariableVariable(Box::new(name)),
        }
    }

    fn binary(&mut self, binary: &cst::Binary<'_>) -> ExprKind {
        use cst::BinaryOperator as B;
        let left = self.boxed(binary.lhs);
        let op = match binary.operator {
            B::Instanceof(_) => {
                let class = self.class_ref(binary.rhs);
                return ExprKind::Instanceof { value: left, class };
            }
            B::Addition(_) => BinaryOp::Add,
            B::Subtraction(_) => BinaryOp::Subtract,
            B::Multiplication(_) => BinaryOp::Multiply,
            B::Division(_) => BinaryOp::Divide,
            B::Modulo(_) => BinaryOp::Modulo,
            B::Exponentiation(_) => BinaryOp::Power,
            B::StringConcat(_) => BinaryOp::Concat,
            B::BitwiseAnd(_) => BinaryOp::BitAnd,
            B::BitwiseOr(_) => BinaryOp::BitOr,
            B::BitwiseXor(_) => BinaryOp::BitXor,
            B::LeftShift(_) => BinaryOp::ShiftLeft,
            B::RightShift(_) => BinaryOp::ShiftRight,
            B::And(_) | B::LowAnd(_) => BinaryOp::And,
            B::Or(_) | B::LowOr(_) => BinaryOp::Or,
            B::LowXor(_) => BinaryOp::Xor,
            B::NullCoalesce(_) => BinaryOp::Coalesce,
            B::Equal(_) => BinaryOp::Equal,
            B::NotEqual(_) | B::AngledNotEqual(_) => BinaryOp::NotEqual,
            B::Identical(_) => BinaryOp::Identical,
            B::NotIdentical(_) => BinaryOp::NotIdentical,
            B::LessThan(_) => BinaryOp::Less,
            B::LessThanOrEqual(_) => BinaryOp::LessOrEqual,
            B::GreaterThan(_) => BinaryOp::Greater,
            B::GreaterThanOrEqual(_) => BinaryOp::GreaterOrEqual,
            B::Spaceship(_) => BinaryOp::Spaceship,
        };
        let right = self.boxed(binary.rhs);
        ExprKind::Binary { op, left, right }
    }

    fn assignment(&mut self, assignment: &cst::Assignment<'_>) -> ExprKind {
        use cst::AssignmentOperator as A;
        let target = self.boxed(assignment.lhs);
        let op = match assignment.operator {
            A::Assign(_) => {
                let (source, by_ref) = without_reference(assignment.rhs);
                let source = self.boxed(source);
                return if by_ref {
                    ExprKind::AssignRef { target, source }
                } else {
                    ExprKind::Assign {
                        target,
                        value: source,
                    }
                };
            }
            A::Addition(_) => BinaryOp::Add,
            A::Subtraction(_) => BinaryOp::Subtract,
            A::Multiplication(_) => BinaryOp::Multiply,
            A::Division(_) => BinaryOp::Divide,
            A::Modulo(_) => BinaryOp::Modulo,
            A::Exponentiation(_) => BinaryOp::Power,
            A::Concat(_) => BinaryOp::Concat,
            A::BitwiseAnd(_) => BinaryOp::BitAnd,
            A::BitwiseOr(_) => BinaryOp::BitOr,
            A::BitwiseXor(_) => BinaryOp::BitXor,
            A::LeftShift(_) => BinaryOp::ShiftLeft,
            A::RightShift(_) => BinaryOp::ShiftRight,
            A::Coalesce(_) => BinaryOp::Coalesce,
        };
        let value = self.boxed(assignment.rhs);
        ExprKind::CompoundAssign { op, target, value }
    }

    fn unary_prefix(&mut self, prefix: &cst::UnaryPrefix<'_>) -> ExprKind {
        use cst::UnaryPrefixOperator as U;
        let operand = self.boxed(prefix.operand);
        let unary = |op, operand| ExprKind::Unary { op, operand };
        let cast = |kind, operand| ExprKind::Cast { kind, operand };
        match prefix.operator {
            U::ErrorControl(_) => ExprKind::Silence(operand),
            U::Plus(_) => unary(UnaryOp::Plus, operand),
            U::Negation(_) => unary(UnaryOp::Minus, operand),
            U::Not(_) => unary(UnaryOp::Not, operand),
            U::BitwiseNot(_) => unary(UnaryOp::BitNot, operand),
            U::PreIncrement(_) => ExprKind::PreIncrement(operand),
            U::PreDecrement(_) => ExprKind::PreDecrement(operand),
            U::IntCast(..) | U::IntegerCast(..) => cast(CastKind::Int, operand),
            U::BoolCast(..) | U::BooleanCast(..) => cast(CastKind::Bool, operand),
            U::FloatCast(..) | U::DoubleCast(..) | U::RealCast(..) => {
                cast(CastKind::Float, operand)
            }
            U::StringCast(..) | U::BinaryCast(..) => cast(CastKind::String, operand),
            U::ArrayCast(..) => cast(CastKind::Array, operand),
            U::ObjectCast(..) => cast(CastKind::Object, operand),
            U::UnsetCast(..) => cast(CastKind::Unset, operand),
            U::VoidCast(..) => cast(CastKind::Void, operand),
            U::Reference(span) => {
                let line = self.source.line(span.start.offset);
                self.reject(
                    ErrorKind::Parse,
                    "syntax error, unexpected token \"&\"",
                    line,
                );
                ExprKind::Null
            }
        }
    }

    pub(super) fn array_items<'a, 'arena: 'a>(
        &mut self,
        elements: impl Iterator<Item = &'a cst::ArrayElement<'arena>>,
    ) -> Vec<ArrayItem> {
        elements
            .map(|element| match element {
                cst::ArrayElement::KeyValue(pair) => {
                    let key = Some(self.expression(pair.key));
                    let (value, by_ref) = without_reference(pair.value);
                    let value = self.expression(value);
                    ArrayItem::Value { key, value, by_ref }
                }
                cst::ArrayElement::Value(element) => {
                    let (value, by_ref) = without_reference(element.value);
                    let value = self.expression(value);
                    ArrayItem::Value {
                        key: None,
                        value,
                        by_ref,
                    }
                }
                cst::ArrayElement::Variadic(spread) => {
                    ArrayItem::Spread(self.expression(spread.value))
                }
                cst::ArrayElement::Missing(hole) => ArrayItem::Hole(self.span(hole)),
            })
            .collect()
    }

    /// The class before `::` or after `new` and `instanceof`.
    pub(super) fn class_ref(&mut self, expression: &cst::Expression<'_>) -> ClassRef {
        use cst::Expression as E;
        match expression {
            E::Identifier(name) => ClassRef::Name(self.class_name(name)),
            E::ConstantAccess(constant) => ClassRef::Name(self.class_name(&constant.name)),
            E::Self_(word) | E::Static(word) | E::Parent(word) => {
                let span = self.span(expression);
                ClassRef::Name(self.literal_name(word.value, span))
            }
            _ => {
                let expr = self.boxed(expression);
                match string_name(&expr) {
                    Some(written) => {
                        let mut name = self.literal_name(written, expr.span);
                        name.kind = NameKind::FullyQualified;
                        ClassRef::Name(name)
                    }
                    None => ClassRef::Expr(expr),
                }
            }
        }
    }

    /// The name after `->` or `::`.
    pub(super) fn member_name(
        &mut self,
        selector: &cst::ClassLikeMemberSelector<'_>,
    ) -> MemberName {
        use cst::ClassLikeMemberSelector as S;
        match selector {
            S::Identifier(name) => MemberName::Identifier(self.identifier(name)),
            S::Variable(variable) => MemberName::Expr(Box::new(self.variable(variable))),
            S::Expression(braced) => self.braced_member_name(braced.expression),
            S::Missing(span) => {
                let line = self.source.line(span.start.offset);
                self.reject(ErrorKind::Parse, "syntax error", line);
                MemberName::Identifier(Identifier {
                    name: Vec::new(),
                    span: self.span(span),
                })
            }
        }
    }

    fn braced_member_name(&mut self, expression: &cst::Expression<'_>) -> MemberName {
        let name = self.expression(expression);
        match name.kind {
            ExprKind::String(text) => MemberName::Identifier(Identifier {
                name: text,
                span: name.span,
            }),
            kind => MemberName::Expr(Box::new(Expr {
                kind,
                span: name.span,
            })),
        }
    }

    fn access(&mut self, access: &cst::Access<'_>) -> ExprKind {
        use cst::Access as A;
        match access {
            A::Property(it) => ExprKind::Property {
                object: self.boxed(it.object),
                name: self.member_name(&it.property),
                nullsafe: false,
            },
            A::NullSafeProperty(it) => ExprKind::Property {
                object: self.boxed(it.object),
                name: self.member_name(&it.property),
                nullsafe: true,
            },
            A::StaticProperty(it) => ExprKind::StaticProperty {
                class: self.class_ref(it.class),
                property: Box::new(self.variable(&it.property)),
            },
            A::ClassConstant(it) => {
                let class = self.class_ref(it.class);
                let name = match &it.constant {
                    cst::ClassLikeConstantSelector::Identifier(name) => {
                        if name.value.eq_ignore_ascii_case(b"class") {
                            return ExprKind::ClassName(class);
                        }
                        MemberName::Identifier(self.identifier(name))
                    }
                    cst::ClassLikeConstantSelector::Expression(braced) => {
                        self.braced_member_name(braced.expression)
                    }
                    cst::ClassLikeConstantSelector::Missing(span) => {
                        let line = self.source.line(span.start.offset);
                        self.reject(ErrorKind::Parse, "syntax error", line);
                        return ExprKind::Null;
                    }
                };
                ExprKind::ClassConstant { class, name }
            }
        }
    }

    fn construct(&mut self, construct: &cst::Construct<'_>) -> ExprKind {
        use cst::Construct as C;
        let include = |this: &mut Self, kind, path: &cst::Expression<'_>| ExprKind::Include {
            kind,
            path: this.boxed(path),
        };
        match construct {
            C::Isset(it) => ExprKind::Isset(self.expressions(it.values.iter())),
            C::Empty(it) => ExprKind::Empty(self.boxed(it.value)),
            C::Eval(it) => ExprKind::Eval(self.boxed(it.value)),
            C::Include(it) => include(self, IncludeKind::Include, it.value),
            C::IncludeOnce(it) => include(self, IncludeKind::IncludeOnce, it.value),
            C::Require(it) => include(self, IncludeKind::Require, it.value),
            C::RequireOnce(it) => include(self, IncludeKind::RequireOnce, it.value),
            C::Print(it) => ExprKind::Print(self.boxed(it.value)),
            C::Exit(it) => ExprKind::Exit(it.arguments.as_ref().map(|a| self.arguments(a))),
            C::Die(it) => ExprKind::Exit(it.arguments.as_ref().map(|a| self.arguments(a))),
        }
    }

    fn match_(&mut self, match_: &cst::Match<'_>) -> ExprKind {
        let subject = self.boxed(match_.expression);
        let arms = match_
            .arms
            .iter()
            .map(|arm| {
                let span = self.span(arm);
                match arm {
                    cst::MatchArm::Expression(arm) => MatchArm {
                        conditions: Some(self.expressions(arm.conditions.iter())),
                        body: self.expression(arm.expression),
                        span,
                    },
                    cst::MatchArm::Default(arm) => MatchArm {
                        conditions: None,
                        body: self.expression(arm.expression),
                        span,
                    },
                }
            })
            .collect();
        ExprKind::Match { subject, arms }
    }

    fn yield_(&mut self, yield_: &cst::Yield<'_>) -> ExprKind {
        self.has_yield = true;
        match yield_ {
            cst::Yield::Value(it) => ExprKind::Yield {
                key: None,
                value: self.optional(it.value),
            },
            cst::Yield::Pair(it) => ExprKind::Yield {
                key: Some(self.boxed(it.key)),
                value: Some(self.boxed(it.value)),
            },
            cst::Yield::From(it) => ExprKind::YieldFrom(self.boxed(it.iterator)),
        }
    }
}

/// The text of a string literal used where a name is expected, possibly in
/// parentheses.
pub(super) fn string_name(expression: &Expr) -> Option<&[u8]> {
    match &expression.kind {
        ExprKind::String(name) => Some(name),
        ExprKind::Parenthesized(inner) => string_name(inner),
        _ => None,
    }
}

fn magic_constant(constant: &cst::MagicConstant<'_>) -> MagicConstant {
    use cst::MagicConstant as M;
    match constant {
        M::Line(_) => MagicConstant::Line,
        M::File(_) => MagicConstant::File,
        M::Directory(_) => MagicConstant::Dir,
        M::Trait(_) => MagicConstant::Trait,
        M::Method(_) => MagicConstant::Method,
        M::Function(_) => MagicConstant::Function,
        M::Property(_) => MagicConstant::Property,
        M::Namespace(_) => MagicConstant::Namespace,
        M::Class(_) => MagicConstant::Class,
    }
}

/// The line PHP's messages and traces give for an expression that does not
/// report the line it starts on: the name of a member that is reached, the
/// key of an element, the right operand of an operator.
fn line_of_work(kind: &ExprKind) -> Option<u32> {
    let member = |name: &MemberName| match name {
        MemberName::Identifier(identifier) => identifier.span.line,
        MemberName::Expr(expr) => expr.span.line,
    };
    Some(match kind {
        ExprKind::MethodCall { method, .. } | ExprKind::StaticCall { method, .. } => member(method),
        ExprKind::Property { name, .. } => member(name),
        ExprKind::Index { index: Some(index), .. } => index.span.line,
        ExprKind::Binary { right, .. } => right.span.line,
        _ => return None,
    })
}
