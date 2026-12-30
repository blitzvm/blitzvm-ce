//! Errors PHP reports somewhere else, or in other words, than at the token
//! mago stops at.

use mago_syntax::token::TokenKind;

use super::context::{Context, Place};
use super::{Found, Lexeme, scan::found, unexpected};
use crate::error::ErrorKind;
use crate::source::Source;

const CLASS_MODIFIERS: &str = "\"abstract\" or \"final\" or \"readonly\" or \"class\"";

/// `index` is the token mago stopped at, `wanted` what it asked for.
pub(super) fn special_case(
    source: Source<'_>,
    lexemes: &[Lexeme],
    index: usize,
    wanted: &[TokenKind],
) -> Option<Found> {
    use TokenKind as K;
    let kind = lexemes.get(index)?.kind;
    let previous = |back: usize| Some(lexemes.get(index.checked_sub(back)?)?.kind);
    match (kind, wanted) {
        // PHP parses `new A(...)` and `$a?->b(...)` and refuses them later.
        (K::RightParenthesis, _) if previous(1) == Some(K::DotDotDot) => {
            let new = previous(4) == Some(K::New);
            let message = if new {
                "Cannot create Closure for new expression"
            } else {
                "Cannot combine nullsafe operator with Closure creation"
            };
            let nullsafe = previous(4) == Some(K::QuestionMinusGreaterThan);
            (new || nullsafe).then(|| compile_error(source, lexemes[index].start, message))
        }
        // The `<?=` tag is an `echo`, which PHP's scanner refuses as a name.
        (K::EchoTag, [K::Identifier]) => Some(found(
            source,
            lexemes[index].start,
            "Cannot use \"<?=\" as an identifier",
        )),
        // `final function`: the modifier is fine, what follows is not.
        (K::Final | K::Abstract, []) => {
            let next = lexemes.get(index + 1)?.kind;
            let modifies = matches!(next, K::Class | K::Final | K::Abstract | K::Readonly);
            (!modifies).then(|| unexpected(source, lexemes, index + 1, Some(CLASS_MODIFIERS)))
        }
        // `public $x;` outside a class: PHP stops at `public`.
        (_, [K::Class]) => {
            let stray = |k| matches!(k, Some(K::Public | K::Private | K::Protected));
            stray(previous(1)).then(|| unexpected(source, lexemes, index - 1, Some("end of file")))
        }
        // `private (set)` with a space is `private` and a type in parentheses.
        (K::Identifier, [K::Variable])
            if previous(1) == Some(K::RightParenthesis)
                && previous(3) == Some(K::LeftParenthesis) =>
        {
            Some(unexpected(source, lexemes, index - 1, Some("token \"&\"")))
        }
        // `use const A\{const B}`: the group already says what it imports.
        (_, _) if matches!(previous(1), Some(K::Const | K::Function)) => {
            let group = Context::new(lexemes, index - 1);
            let typed = lexemes[..index - 1]
                .iter()
                .rev()
                .skip_while(|t| t.kind != K::Use)
                .count();
            let typed = matches!(
                lexemes.get(typed).map(|t| t.kind),
                Some(K::Const | K::Function)
            );
            let expected = match previous(2) {
                Some(K::LeftBrace) => "identifier or namespaced name",
                _ => "\"}\"",
            };
            (typed && group.place() == Place::GroupUse)
                .then(|| unexpected(source, lexemes, index - 1, Some(expected)))
        }
        _ => None,
    }
}

fn compile_error(source: Source<'_>, at: u32, message: &str) -> Found {
    let mut error = found(source, at, message);
    error.error.kind = ErrorKind::Compile;
    error
}
