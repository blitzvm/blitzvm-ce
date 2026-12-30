//! Interpolated strings, heredocs and backticks.

use mago_span::HasSpan;
use mago_syntax::cst;

use super::Lowerer;
use super::literal::number;
use crate::ast::{Expr, ExprKind, InterpolationPart, InterpolationSyntax};
use crate::escapes::unescape;

impl Lowerer<'_> {
    pub(super) fn composite_string(&mut self, string: &cst::CompositeString<'_>) -> ExprKind {
        match string {
            cst::CompositeString::ShellExecute(shell) => {
                ExprKind::ShellExec(self.parts(shell.parts.iter(), Some(b'`')))
            }
            cst::CompositeString::Interpolated(string) => {
                joined(self.parts(string.parts.iter(), Some(b'"')))
            }
            cst::CompositeString::Document(document) => {
                let quote = match document.kind {
                    cst::DocumentKind::Heredoc => Some(0),
                    cst::DocumentKind::Nowdoc => None,
                };
                joined(self.parts(document.parts.iter(), quote))
            }
        }
    }

    /// `quote` is `None` in a nowdoc, which has no escapes.
    fn parts<'a, 'arena: 'a>(
        &mut self,
        parts: impl Iterator<Item = &'a cst::StringPart<'arena>>,
        quote: Option<u8>,
    ) -> Vec<InterpolationPart> {
        let mut out = Vec::new();
        for part in parts {
            let (expr, syntax) = match part {
                cst::StringPart::Literal(text) => {
                    let value = match quote {
                        Some(quote) => unescape(text.raw, quote)
                            .map(|u| u.value)
                            .unwrap_or_default(),
                        None => text.raw.to_vec(),
                    };
                    if value.is_empty() {
                        continue;
                    }
                    let span = self.span(text);
                    let kind = ExprKind::String(value);
                    (Expr { kind, span }, InterpolationSyntax::Plain)
                }
                cst::StringPart::Expression(expression) => self.simple_interpolation(expression),
                cst::StringPart::BracedExpression(braced) => (
                    self.expression(braced.expression),
                    InterpolationSyntax::Plain,
                ),
            };
            out.push(InterpolationPart { expr, syntax });
        }
        out
    }

    /// An interpolation without `{` before the `$`.
    fn simple_interpolation(
        &mut self,
        expression: &cst::Expression<'_>,
    ) -> (Expr, InterpolationSyntax) {
        use cst::Expression as E;
        let span = self.span(expression);
        match expression {
            E::ArrayAccess(access) => {
                let kind = ExprKind::Index {
                    base: self.boxed(access.array),
                    index: Some(Box::new(self.string_offset(access.index))),
                };
                (Expr { kind, span }, InterpolationSyntax::Plain)
            }
            E::Variable(cst::Variable::Indirect(braced)) => {
                let variable = |name: &[u8]| ExprKind::Variable(name.to_vec());
                // The lexer takes a name only where it follows `${` at once
                // and `}` or `[` follows it.
                let after_brace = braced.expression.span().start.offset == braced.span().start.offset + 2;
                let closes = |end: u32| end + 1 == braced.span().end.offset;
                let named = after_brace
                    && match braced.expression {
                        E::ArrayAccess(access) => {
                            access.array.span().end.offset == access.left_bracket.start.offset
                        }
                        other => closes(other.span().end.offset),
                    };
                let (kind, syntax) = match braced.expression {
                    _ if !named => (
                        self.indirect_variable(braced.expression),
                        InterpolationSyntax::DollarBraceExpression,
                    ),
                    E::Identifier(name) => {
                        (variable(name.value()), InterpolationSyntax::DollarBraceName)
                    }
                    E::ConstantAccess(constant) => (
                        variable(constant.name.value()),
                        InterpolationSyntax::DollarBraceName,
                    ),
                    E::ArrayAccess(access) => match access.array {
                        E::Identifier(name) => {
                            let base = Expr {
                                kind: variable(name.value()),
                                span: self.span(name),
                            };
                            let kind = ExprKind::Index {
                                base: Box::new(base),
                                index: Some(self.boxed(access.index)),
                            };
                            (kind, InterpolationSyntax::DollarBraceName)
                        }
                        _ => (
                            self.indirect_variable(braced.expression),
                            InterpolationSyntax::DollarBraceExpression,
                        ),
                    },
                    _ => (
                        self.indirect_variable(braced.expression),
                        InterpolationSyntax::DollarBraceExpression,
                    ),
                };
                (Expr { kind, span }, syntax)
            }
            _ => (self.expression(expression), InterpolationSyntax::Plain),
        }
    }

    /// The offset in `"$a[...]"`: a bare word is a string, and only a plain
    /// decimal integer is an integer.
    fn string_offset(&mut self, index: &cst::Expression<'_>) -> Expr {
        use cst::Expression as E;
        let span = self.span(index);
        let plain =
            |raw: &[u8]| raw == b"0" || (raw[0] != b'0' && raw.iter().all(u8::is_ascii_digit));
        let kind = match index {
            E::Identifier(word) => ExprKind::String(word.value().to_vec()),
            E::ConstantAccess(word) => ExprKind::String(word.name.value().to_vec()),
            E::Literal(cst::Literal::Integer(integer)) => match number(integer.raw) {
                int @ ExprKind::Int(_) if plain(integer.raw) => int,
                _ => ExprKind::String(integer.raw.to_vec()),
            },
            E::UnaryPrefix(negation) => match negation.operand {
                E::Literal(cst::Literal::Integer(integer)) => match number(integer.raw) {
                    ExprKind::Int(value) if plain(integer.raw) && value != 0 => {
                        ExprKind::Int(-value)
                    }
                    _ => ExprKind::String([b"-", integer.raw].concat()),
                },
                _ => return self.expression(index),
            },
            _ => return self.expression(index),
        };
        Expr { kind, span }
    }
}

/// A string whose parts turned out to hold no expression is a plain string.
fn joined(parts: Vec<InterpolationPart>) -> ExprKind {
    let mut text = Vec::new();
    for part in &parts {
        match &part.expr.kind {
            ExprKind::String(piece) if part.syntax == InterpolationSyntax::Plain => {
                text.extend_from_slice(piece)
            }
            _ => return ExprKind::Interpolated(parts),
        }
    }
    ExprKind::String(text)
}
