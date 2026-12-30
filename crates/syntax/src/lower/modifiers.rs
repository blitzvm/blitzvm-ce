//! Closely follows the modifier rules in Zend/zend_compile.c of PHP 8.6.
//! Copyright © The PHP Group and Contributors, Zend Technologies Ltd.;
//! authors Andi Gutmans, Zeev Suraski, Nikita Popov and others.
//! SPDX-License-Identifier: BSD-3-Clause (see THIRD_PARTY_NOTICES.md).

//! PHP's parser checks modifier combinations itself, so these are errors of
//! [`crate::parse`].

use mago_span::HasSpan;
use mago_syntax::cst;

use super::Lowerer;
use crate::ast::{Modifiers, Visibility};
use crate::error::ErrorKind;

/// What the modifiers are written on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Target {
    Property,
    Method,
    Constant,
    /// A promoted constructor parameter.
    Parameter,
    Hook,
}

impl Target {
    fn noun(self) -> &'static str {
        match self {
            Target::Property => "property",
            Target::Method => "method",
            Target::Constant => "class constant",
            Target::Parameter => "parameter",
            Target::Hook => "property hook",
        }
    }

    fn allows(self, modifier: &cst::Modifier<'_>) -> bool {
        use cst::Modifier as M;
        let stores_value = matches!(self, Target::Property | Target::Parameter);
        match modifier {
            M::Public(_) | M::Protected(_) | M::Private(_) => self != Target::Hook,
            M::Final(_) => true,
            M::Readonly(_) | M::PublicSet(_) | M::ProtectedSet(_) | M::PrivateSet(_) => {
                stores_value
            }
            M::Abstract(_) => matches!(self, Target::Method | Target::Property),
            M::Static(_) => matches!(self, Target::Method | Target::Property),
        }
    }
}

fn spelling(modifier: &cst::Modifier<'_>) -> &'static str {
    use cst::Modifier as M;
    match modifier {
        M::Public(_) => "public",
        M::Protected(_) => "protected",
        M::Private(_) => "private",
        M::Static(_) => "static",
        M::Final(_) => "final",
        M::Readonly(_) => "readonly",
        M::Abstract(_) => "abstract",
        M::PublicSet(_) => "public(set)",
        M::ProtectedSet(_) => "protected(set)",
        M::PrivateSet(_) => "private(set)",
    }
}

/// Records one modifier and says whether it was already there. A second
/// visibility is an error of its own.
fn add(modifiers: &mut Modifiers, modifier: &cst::Modifier<'_>) -> Result<bool, ()> {
    use cst::Modifier as M;
    let visibility = |slot: &mut Option<Visibility>, value| match slot.replace(value) {
        None => Ok(false),
        Some(_) => Err(()),
    };
    let flag = |slot: &mut bool| Ok(std::mem::replace(slot, true));
    match modifier {
        M::Public(_) => visibility(&mut modifiers.visibility, Visibility::Public),
        M::Protected(_) => visibility(&mut modifiers.visibility, Visibility::Protected),
        M::Private(_) => visibility(&mut modifiers.visibility, Visibility::Private),
        M::PublicSet(_) => visibility(&mut modifiers.set_visibility, Visibility::Public),
        M::ProtectedSet(_) => visibility(&mut modifiers.set_visibility, Visibility::Protected),
        M::PrivateSet(_) => visibility(&mut modifiers.set_visibility, Visibility::Private),
        M::Static(_) => flag(&mut modifiers.is_static),
        M::Abstract(_) => flag(&mut modifiers.is_abstract),
        M::Final(_) => flag(&mut modifiers.is_final),
        M::Readonly(_) => flag(&mut modifiers.is_readonly),
    }
}

impl Lowerer<'_> {
    /// Modifiers of a class member or promoted parameter.
    pub(super) fn member_modifiers<'a, 'arena: 'a>(
        &mut self,
        written: impl Iterator<Item = &'a cst::Modifier<'arena>> + Clone,
        target: Target,
    ) -> Modifiers {
        let mut modifiers = Modifiers::default();
        // PHP checks the list when it reads the token after it.
        let Some(last) = written.clone().last() else {
            return modifiers;
        };
        let line = self
            .source
            .line(self.source.next_code(last.span().end.offset));
        for modifier in written {
            let name = spelling(modifier);
            if !target.allows(modifier) {
                let message = format!("Cannot use the {name} modifier on a {}", target.noun());
                self.reject(ErrorKind::Compile, message, line);
                break;
            }
            let Ok(duplicate) = add(&mut modifiers, modifier) else {
                let message = "Multiple access type modifiers are not allowed";
                self.reject(ErrorKind::Compile, message, line);
                break;
            };
            if modifiers.is_abstract
                && modifiers.is_final
                && matches!(target, Target::Method | Target::Property)
            {
                let message = format!(
                    "Cannot use the final modifier on an abstract {}",
                    target.noun()
                );
                self.reject(ErrorKind::Compile, message, line);
                break;
            }
            if duplicate {
                let message = format!("Multiple {name} modifiers are not allowed");
                self.reject(ErrorKind::Compile, message, line);
                break;
            }
        }
        modifiers
    }

    /// `abstract`, `final` and `readonly` before `class`.
    pub(super) fn class_modifiers<'a, 'arena: 'a>(
        &mut self,
        written: impl Iterator<Item = &'a cst::Modifier<'arena>>,
        anonymous: bool,
    ) -> Modifiers {
        use cst::Modifier as M;
        let mut modifiers = Modifiers::default();
        for modifier in written {
            let line = self.span(modifier).line;
            let name = spelling(modifier);
            let allowed = match modifier {
                M::Readonly(_) => true,
                M::Abstract(_) | M::Final(_) => !anonymous,
                _ => false,
            };
            let problem = if !allowed && anonymous {
                Some(format!(
                    "Cannot use the {name} modifier on an anonymous class"
                ))
            } else if !allowed {
                self.reject(
                    ErrorKind::Parse,
                    format!("syntax error, unexpected token \"{name}\""),
                    line,
                );
                break;
            } else if add(&mut modifiers, modifier) != Ok(false) {
                Some(format!("Multiple {name} modifiers are not allowed"))
            } else if modifiers.is_abstract && modifiers.is_final {
                Some("Cannot use the final modifier on an abstract class".to_string())
            } else {
                None
            };
            if let Some(problem) = problem {
                self.reject(ErrorKind::Compile, problem, line);
                break;
            }
        }
        modifiers
    }
}
