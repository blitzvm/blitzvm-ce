//! Combinations of types the grammar has no rule for.

use mago_span::HasSpan;
use mago_syntax::cst;

use super::Grammar;

impl Grammar<'_> {
    /// A property's type cannot mention `static`, which would read as the
    /// modifier.
    pub(super) fn no_static_type(&mut self, hint: &cst::Hint<'_>) {
        match hint {
            cst::Hint::Static(word) => self.unexpected(word.span.start.offset, None),
            cst::Hint::Nullable(nullable) => self.no_static_type(nullable.hint),
            cst::Hint::Union(union) => {
                self.no_static_type(union.left);
                self.no_static_type(union.right);
            }
            _ => {}
        }
    }

    pub(super) fn check_hint(&mut self, hint: &cst::Hint<'_>) {
        match hint {
            // `?` stands before a single type only.
            cst::Hint::Nullable(nullable) => {
                let operator = match nullable.hint {
                    cst::Hint::Union(union) => union.pipe,
                    cst::Hint::Intersection(intersection) => intersection.ampersand,
                    _ => return,
                };
                self.unexpected(operator.start.offset, Some("\"{\""));
            }
            // Parentheses group an intersection inside a union.
            cst::Hint::Parenthesized(group)
                if !matches!(group.hint, cst::Hint::Intersection(_)) =>
            {
                let close = group.right_parenthesis.span().start.offset;
                self.unexpected(close, Some("token \"&\""));
            }
            _ => {}
        }
    }
}
