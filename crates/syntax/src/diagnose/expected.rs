//! The "expecting ..." part of PHP's syntax errors.
//!
//! PHP lists what its parser would have accepted when there are at most four
//! such tokens. mago says what it wanted; where the two differ, the statement
//! the error is in tells which list PHP gives.

use mago_syntax::token::TokenKind;

use super::context::{Context, Place};

const COMMA_OR_END: &str = "\",\" or \";\"";

pub(super) fn expected(context: &Context<'_>, mago: &[TokenKind]) -> Option<String> {
    use TokenKind as K;
    let previous = context.previous_kind();
    let at = context.at.map(|t| t.kind);
    if let Some(list) = by_surroundings(context) {
        return (!list.is_empty()).then(|| list.to_string());
    }
    let found = match mago {
        [K::Semicolon, K::CloseTag] | [K::Semicolon] => return statement_end(context),
        [K::RightBrace] if context.innermost_bracket() == Some(K::DollarLeftBrace) => return None,
        [K::RightBrace] if context.inside_string() => "\"->\" or \"?->\" or \"[\"",
        // Anything that could continue the expression is possible here too.
        [K::Colon] if at == Some(K::Semicolon) => return None,
        [K::RightParenthesis] if at == Some(K::LeftBrace) && context.in_condition() => return None,
        [kind] => return exactly(context, *kind),
        [K::Variable, K::DollarLeftBrace, K::Dollar] => match previous {
            Some(K::Dollar | K::LeftBrace | K::DollarLeftBrace) => "variable or \"{\" or \"$\"",
            _ => "variable or \"$\"",
        },
        kinds if kinds.contains(&K::Variable) && kinds.contains(&K::LeftBrace) => {
            // PHP gives no list after `::`.
            if previous == Some(K::ColonColon) {
                return None;
            }
            "identifier or variable or \"{\" or \"$\""
        }
        _ => return context.otherwise(),
    };
    Some(found.to_string())
}

/// Lists that depend on the neighbouring tokens more than on what mago wanted.
fn by_surroundings(context: &Context<'_>) -> Option<&'static str> {
    use TokenKind as K;
    let at = context.at.map(|t| t.kind);
    let previous = context.previous_kind();
    let before_that = context
        .before
        .len()
        .checked_sub(2)
        .map(|i| context.before[i].kind);
    if context.place() == Place::GroupUse {
        let typed = context
            .before
            .iter()
            .rev()
            .take(8)
            .any(|t| matches!(t.kind, K::Function | K::Const));
        return match previous {
            Some(K::LeftBrace) if typed => Some("identifier or namespaced name"),
            Some(K::LeftBrace) => {
                Some("identifier or namespaced name or \"function\" or \"const\"")
            }
            Some(K::Comma) => Some("\"}\""),
            _ => None,
        };
    }
    match (previous, at) {
        // A heredoc with nothing after its opening line.
        (Some(K::DocumentStart(_)), None) => Some(""),
        (Some(K::Return), Some(K::Return | K::Ampersand | K::RightBrace)) => Some("\";\""),
        (Some(K::New), Some(K::Namespace))
            if matches!(before_that, Some(K::LeftParenthesis | K::Comma)) =>
        {
            // `new:` as the name of an argument.
            Some("\":\"")
        }
        (Some(K::New), _) => Some("\"class\""),
        (Some(K::Function), Some(K::QualifiedIdentifier)) => Some("\"(\""),
        (
            Some(K::EndIf | K::EndWhile | K::EndFor | K::EndForeach | K::EndSwitch | K::EndDeclare),
            None,
        ) => Some("\";\""),
        (Some(K::Comma), Some(K::Comma)) => match context.innermost_bracket() {
            Some(K::LeftParenthesis) => Some("\")\""),
            Some(K::LeftBrace) => Some("\"}\""),
            _ => None,
        },
        (Some(K::LeftBrace), Some(K::Comma)) => Some("\"}\""),
        (Some(K::Comma), Some(K::Foreach))
            if context.innermost_bracket() == Some(K::LeftBracket) =>
        {
            Some("\"]\"")
        }
        _ => None,
    }
}

pub(super) fn statement_end(context: &Context<'_>) -> Option<String> {
    use TokenKind as K;
    if context.place() == Place::ClassBody {
        return Some(COMMA_OR_END.to_string());
    }
    let list = match context.statement_start() {
        Some(K::Echo | K::Const | K::Global | K::Static) => COMMA_OR_END,
        Some(K::Return | K::Break | K::Continue | K::Goto | K::Do | K::For) => "\";\"",
        // The end of `do ... while (...)`.
        Some(K::While) if context.at.is_none() => "\";\"",
        _ => return context.otherwise(),
    };
    Some(list.to_string())
}
/// mago wanted one particular token.
fn exactly(context: &Context<'_>, kind: TokenKind) -> Option<String> {
    use TokenKind as K;
    if context.place() == Place::ClassMemberStart {
        return Some("\"function\"".to_string());
    }
    let name = match kind {
        K::LeftParenthesis => "\"(\"",
        K::RightParenthesis => "\")\"",
        K::LeftBracket => "\"[\"",
        K::RightBracket => "\"]\"",
        K::LeftBrace => "\"{\"",
        K::RightBrace => "\"}\"",
        K::Equal => "\"=\"",
        K::Colon => "\":\"",
        K::EqualGreaterThan => "\"=>\"",
        K::Comma => "\",\"",
        K::Variable => "variable",
        K::Identifier => return identifier(context),
        K::Class => "\"abstract\" or \"final\" or \"readonly\" or \"class\"",
        _ => return context.otherwise(),
    };
    Some(name.to_string())
}

fn identifier(context: &Context<'_>) -> Option<String> {
    use TokenKind as K;
    // PHP lists `identifier` only where nothing but a plain name may stand;
    // elsewhere several kinds of names fit and it lists none.
    let list = match context.previous_kind() {
        Some(K::Class | K::Interface | K::Trait | K::Enum | K::Const | K::Goto | K::As) => {
            "identifier"
        }
        Some(K::Comma) => match context.statement_start() {
            Some(K::Use) => "identifier or fully qualified name or namespaced name",
            Some(K::Const) => "identifier",
            _ => return None,
        },
        _ => return None,
    };
    Some(list.to_string())
}
