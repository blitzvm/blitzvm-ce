//! Lists that PHP does not let end in a comma, and empty or missing elements.

use mago_span::HasSpan;
use mago_syntax::cst;

use super::Grammar;

impl Grammar<'_> {
    pub(super) fn no_trailing_comma<T: HasSpan>(
        &mut self,
        list: &cst::TokenSeparatedSequence<'_, T>,
        expected: Option<&str>,
    ) {
        if let Some(comma) = list.get_trailing_token() {
            self.unexpected_after(comma.start.offset, expected);
        }
    }

    pub(super) fn check_for(&mut self, for_: &cst::For<'_>) {
        self.no_trailing_comma(&for_.initializations, None);
        self.no_trailing_comma(&for_.conditions, None);
        self.no_trailing_comma(&for_.increments, None);
        // `(void)` may discard everything but the condition that is tested.
        let tested = for_.conditions.len().saturating_sub(1);
        let discarded = for_
            .initializations
            .iter()
            .chain(for_.conditions.iter().take(tested))
            .chain(for_.increments.iter());
        for expression in discarded {
            self.allow_void_cast(expression);
        }
        if let Some(cst::Expression::UnaryPrefix(last)) = for_.conditions.last()
            && matches!(last.operator, cst::UnaryPrefixOperator::VoidCast(..))
        {
            self.void_casts.push(last.span().start.offset);
            self.unexpected(last.span().end.offset, Some("\",\""));
        }
    }
}
