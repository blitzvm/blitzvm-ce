//! Type declarations.

use mago_syntax::cst;

use super::Lowerer;
use crate::ast::{Name, Type, TypeKind};

impl Lowerer<'_> {
    pub(super) fn type_(&mut self, hint: &cst::Hint<'_>) -> Type {
        use cst::Hint as H;
        let span = self.span(hint);
        let kind = match hint {
            H::Parenthesized(inner) => return self.type_(inner.hint),
            H::Nullable(nullable) => TypeKind::Nullable(Box::new(self.type_(nullable.hint))),
            H::Union(_) => {
                let mut members = Vec::new();
                self.union_members(hint, &mut members);
                TypeKind::Union(members)
            }
            H::Intersection(_) => {
                let mut members = Vec::new();
                self.intersection_members(hint, &mut members);
                TypeKind::Intersection(members)
            }
            H::Identifier(name) => TypeKind::Named(self.class_name(name)),
            H::Array(_) => TypeKind::Array,
            H::Callable(_) => TypeKind::Callable,
            H::Static(_) => TypeKind::Static,
            H::Null(word) | H::True(word) | H::False(word) | H::Self_(word) | H::Parent(word) => {
                TypeKind::Named(self.literal_name(word.value, span))
            }
            H::Void(word)
            | H::Never(word)
            | H::Float(word)
            | H::Bool(word)
            | H::Integer(word)
            | H::String(word)
            | H::Object(word)
            | H::Mixed(word)
            | H::Iterable(word) => TypeKind::Named(self.literal_name(word.value, span)),
        };
        Type { kind, span }
    }

    fn union_members(&mut self, hint: &cst::Hint<'_>, out: &mut Vec<Type>) {
        match hint {
            cst::Hint::Union(union) => {
                self.union_members(union.left, out);
                self.union_members(union.right, out);
            }
            member => out.push(self.type_(member)),
        }
    }

    fn intersection_members(&mut self, hint: &cst::Hint<'_>, out: &mut Vec<Type>) {
        match hint {
            cst::Hint::Intersection(intersection) => {
                self.intersection_members(intersection.left, out);
                self.intersection_members(intersection.right, out);
            }
            member => out.push(self.type_(member)),
        }
    }

    /// The class names of `catch (A | B $e)`.
    pub(super) fn caught_types(&mut self, hint: &cst::Hint<'_>) -> Vec<Name> {
        let type_ = self.type_(hint);
        let members = match type_.kind {
            TypeKind::Union(members) => members,
            kind => vec![Type {
                kind,
                span: type_.span,
            }],
        };
        let mut names = Vec::new();
        for member in members {
            match member.kind {
                TypeKind::Named(name) => names.push(name),
                TypeKind::Static => names.push(self.literal_name(b"static", member.span)),
                _ => self.reject(crate::ErrorKind::Parse, "syntax error", member.span.line),
            }
        }
        names
    }
}
