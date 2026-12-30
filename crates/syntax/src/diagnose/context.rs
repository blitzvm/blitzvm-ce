//! What surrounds the token a syntax error is at.

use mago_syntax::token::TokenKind;

use super::Lexeme;

pub(super) const ARROWS: &str = "\"->\" or \"?->\" or \"[\"";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// Where the next member of a class should start.
    ClassMemberStart,
    ClassBody,
    /// Between the braces of `use A\{...}`.
    GroupUse,
    Other,
}

/// The tokens before the offending one.
pub(super) struct Context<'t> {
    pub before: &'t [Lexeme],
    /// The offending token; `None` at the end of the file.
    pub at: Option<Lexeme>,
}

impl<'t> Context<'t> {
    pub(super) fn new(lexemes: &'t [Lexeme], index: usize) -> Self {
        Context {
            before: &lexemes[..index.min(lexemes.len())],
            at: lexemes.get(index).copied(),
        }
    }

    pub(super) fn inside_heredoc(&self) -> bool {
        use TokenKind as K;
        let starts = self
            .before
            .iter()
            .filter(|t| matches!(t.kind, K::DocumentStart(_)))
            .count();
        starts
            > self
                .before
                .iter()
                .filter(|t| t.kind == K::DocumentEnd)
                .count()
    }

    /// Whether the innermost parenthesis belongs to `if`, `while` or `switch`.
    pub(super) fn in_condition(&self) -> bool {
        use TokenKind as K;
        self.open_brackets().last().is_some_and(|&i| {
            i > 0
                && matches!(
                    self.before[i - 1].kind,
                    K::If | K::ElseIf | K::While | K::Switch
                )
        })
    }

    /// The kind of the innermost bracket still open.
    pub(super) fn innermost_bracket(&self) -> Option<TokenKind> {
        self.open_brackets().last().map(|&i| self.before[i].kind)
    }

    pub(super) fn previous_kind(&self) -> Option<TokenKind> {
        self.before.last().map(|t| t.kind)
    }

    /// Positions in `before` of the brackets still open, outermost first.
    fn open_brackets(&self) -> Vec<usize> {
        use TokenKind as K;
        let mut open = Vec::new();
        for (i, token) in self.before.iter().enumerate() {
            match token.kind {
                K::LeftBrace
                | K::DollarLeftBrace
                | K::LeftParenthesis
                | K::LeftBracket
                | K::HashLeftBracket => open.push(i),
                K::RightBrace | K::RightParenthesis | K::RightBracket => {
                    open.pop();
                }
                _ => {}
            }
        }
        open
    }

    /// Where the current statement starts in `before`.
    fn statement_index(&self) -> usize {
        use TokenKind as K;
        let open = self.open_brackets();
        let block = open
            .iter()
            .rev()
            .find(|&&i| self.before[i].kind == K::LeftBrace)
            .map_or(0, |&i| i + 1);
        let mut start = block;
        let mut depth = 0u32;
        let mut parentheses = 0u32;
        for (i, token) in self.before.iter().enumerate().skip(block) {
            match token.kind {
                K::LeftParenthesis => parentheses += 1,
                K::RightParenthesis => parentheses = parentheses.saturating_sub(1),
                K::LeftBrace | K::DollarLeftBrace => depth += 1,
                K::RightBrace => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        start = i + 1;
                    }
                }
                K::Semicolon | K::CloseTag | K::OpenTag | K::InlineText
                    if depth == 0 && parentheses == 0 =>
                {
                    start = i + 1
                }
                _ => {}
            }
        }
        start
    }

    pub(super) fn statement_start(&self) -> Option<TokenKind> {
        let index = self.statement_index();
        self.before.get(index).or(self.at.as_ref()).map(|t| t.kind)
    }

    pub(super) fn inside_string(&self) -> bool {
        use TokenKind as K;
        let count = |kind: K| self.before.iter().filter(|t| t.kind == kind).count();
        count(K::DoubleQuote) % 2 == 1 || self.inside_heredoc()
    }

    fn in_class_body(&self) -> bool {
        use TokenKind as K;
        let Some(&brace) = self.open_brackets().last() else {
            return false;
        };
        if self.before[brace].kind != K::LeftBrace {
            return false;
        }
        // Look through the header for the keyword that opened the body.
        self.before[..brace]
            .iter()
            .rev()
            .take_while(|t| !matches!(t.kind, K::Semicolon | K::LeftBrace | K::RightBrace))
            .any(|t| matches!(t.kind, K::Class | K::Interface | K::Trait | K::Enum))
    }

    pub(super) fn place(&self) -> Place {
        use TokenKind as K;
        let start = self.statement_index();
        let group_use = self.open_brackets().last().is_some_and(|&brace| {
            brace > 0 && self.before[brace - 1].kind == K::NamespaceSeparator
        });
        if group_use {
            Place::GroupUse
        } else if !self.in_class_body() {
            Place::Other
        } else if start == self.before.len() {
            Place::ClassMemberStart
        } else {
            Place::ClassBody
        }
    }

    /// The list PHP gives for a `{` behind a variable: what can end the
    /// construct the variable stands in, where that is little enough.
    pub(super) fn brace_offset(&self) -> Option<&'static str> {
        use TokenKind as K;
        if self.inside_string() {
            return Some(ARROWS);
        }
        match self.open_brackets().last() {
            Some(&open) if self.before[open].kind == K::LeftParenthesis => {
                match self.before[..open].last().map(|t| t.kind) {
                    Some(K::Unset) => Some(ARROWS),
                    Some(
                        K::Identifier
                        | K::QualifiedIdentifier
                        | K::FullyQualifiedIdentifier
                        | K::Variable
                        | K::Exit
                        | K::Die
                        | K::Isset
                        | K::List
                        | K::Array
                        | K::RightParenthesis
                        | K::RightBracket,
                    ) => Some("\")\""),
                    _ => None,
                }
            }
            Some(&open) if self.before[open].kind == K::LeftBracket => Some("\"]\""),
            _ => match self.statement_start() {
                Some(K::Echo | K::EchoTag) => Some("\",\" or \";\""),
                Some(K::Return) => Some("\";\""),
                _ => None,
            },
        }
    }

    /// The list for errors mago says little about.
    pub(super) fn otherwise(&self) -> Option<String> {
        use TokenKind as K;
        let at_top = self.open_brackets().is_empty();
        let statement_boundary = self.statement_index() == self.before.len();
        let stray = matches!(
            self.at.map(|t| t.kind),
            Some(
                K::Else
                    | K::ElseIf
                    | K::EndIf
                    | K::Catch
                    | K::Finally
                    | K::Case
                    | K::Default
                    | K::EqualGreaterThan
                    | K::Public
                    | K::NamespaceSeparator
            )
        );
        if at_top && statement_boundary && stray {
            return Some("end of file".to_string());
        }
        None
    }
}
