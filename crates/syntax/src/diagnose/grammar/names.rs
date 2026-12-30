//! Where PHP wants a plain identifier, its reserved words do not count.

use mago_span::HasSpan;
use mago_syntax::cst;

use super::Grammar;
use crate::diagnose::token_name::is_reserved;

pub(super) const USE_NAME: &str = "identifier or fully qualified name or namespaced name";

const RELATIVE: &[u8] = b"namespace\\";

fn is_relative(name: &[u8]) -> bool {
    name.len() >= RELATIVE.len() && name[..RELATIVE.len()].eq_ignore_ascii_case(RELATIVE)
}

impl Grammar<'_> {
    /// The name of a class, constant, label or alias.
    pub(super) fn declared_name(&mut self, name: &cst::LocalIdentifier<'_>) {
        if is_reserved(name.value) {
            self.unexpected(name.span.start.offset, Some("identifier"));
        }
    }

    /// Function names may also be `readonly`.
    pub(super) fn function_name(&mut self, name: &cst::LocalIdentifier<'_>) {
        if is_reserved(name.value) && !name.value.eq_ignore_ascii_case(b"readonly") {
            self.unexpected(name.span.start.offset, Some("\"(\""));
        }
    }

    /// `die:` is the `exit` expression followed by a stray colon.
    pub(super) fn check_label(&mut self, label: &cst::Label<'_>) {
        if is_reserved(label.name.value) {
            self.unexpected(label.colon.start.offset, None);
        }
    }

    /// Names after `extends` and `implements`.
    pub(super) fn class_names<'a, 'arena: 'a>(
        &mut self,
        names: impl Iterator<Item = &'a cst::Identifier<'arena>>,
    ) {
        for name in names {
            let value = name.value();
            if is_reserved(value) && !value.eq_ignore_ascii_case(b"static") {
                self.unexpected(name.span().start.offset, None);
            }
        }
    }

    pub(super) fn check_use_item(&mut self, item: &cst::UseItem<'_>) {
        if let Some(alias) = &item.alias {
            self.declared_name(&alias.identifier);
        }
    }

    pub(super) fn no_relative_names<'a, 'arena: 'a>(
        &mut self,
        items: impl Iterator<Item = &'a cst::UseItem<'arena>>,
    ) {
        for item in items {
            if is_relative(item.name.value()) {
                self.unexpected(item.name.span().start.offset, None);
            }
        }
    }

    /// Names between the braces of `use A\{...}` are relative to `A`.
    pub(super) fn group_items<'a, 'arena: 'a>(
        &mut self,
        items: impl Iterator<Item = &'a cst::UseItem<'arena>>,
        expected: &str,
    ) {
        let mut empty = true;
        for item in items {
            empty = false;
            let value = item.name.value();
            if value.starts_with(b"\\") || is_relative(value) || is_reserved(value) {
                self.unexpected(item.name.span().start.offset, Some(expected));
            }
        }
        // mago accepts empty braces; the brace is found by the caller's span.
        if empty {
            self.empty_group(expected);
        }
    }

    fn empty_group(&mut self, expected: &str) {
        use mago_syntax::token::TokenKind as K;
        let empty = self.lexemes.windows(3).find(|w| {
            w[0].kind == K::NamespaceSeparator
                && w[1].kind == K::LeftBrace
                && w[2].kind == K::RightBrace
        });
        if let Some(window) = empty {
            self.unexpected(window[2].start, Some(expected));
        }
    }

    pub(super) fn check_namespace(&mut self, namespace: &cst::Namespace<'_>) {
        let braced = matches!(namespace.body, cst::NamespaceBody::BraceDelimited(_));
        if *self.braced_namespaces.get_or_insert(braced) != braced {
            let message = "Cannot mix bracketed namespace declarations \
                with unbracketed namespace declarations";
            self.fatal(namespace.namespace.span().start.offset, message);
        }
        if let cst::NamespaceBody::BraceDelimited(block) = &namespace.body {
            self.allow_at_top(block.statements.iter());
            return;
        }
        let keyword = namespace.namespace.span().start.offset;
        match &namespace.name {
            None => self.unexpected_after(keyword, Some("\"{\"")),
            Some(name) if is_relative(name.value()) => {
                self.unexpected(name.span().start.offset, Some("\"{\""));
            }
            Some(_) => {}
        }
        if let cst::NamespaceBody::Implicit(body) = &namespace.body {
            self.allow_at_top(body.statements.iter());
        }
    }
}
