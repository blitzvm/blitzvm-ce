//! `#[...]`: argument rules for every attribute, and where PHP's own ones may
//! stand.
//!
//! Follows Zend/zend_compile.c, zend_attributes.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::context::{Check, Checker, text};
use blitz_syntax::ast::*;

/// What an attribute is written on. The order is PHP's, for its messages.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Class,
    Function,
    Method,
    Property,
    ClassConstant,
    Parameter,
    Constant,
}

const TARGET_NAMES: [&str; 7] =
    ["class", "function", "method", "property", "class constant", "parameter", "constant"];

impl Target {
    fn name(self) -> &'static str {
        TARGET_NAMES[self as usize]
    }
}

/// The targets of an attribute built into PHP, if it is one.
fn builtin_targets(name: &[u8]) -> Option<&'static [Target]> {
    use Target::*;
    const ALL: &[Target] = &[Class, Function, Method, Property, ClassConstant, Parameter, Constant];
    let table: [(&str, &[Target]); 8] = [
        ("Attribute", &[Class]),
        ("ReturnTypeWillChange", &[Method]),
        ("AllowDynamicProperties", &[Class]),
        ("SensitiveParameter", &[Parameter]),
        ("Override", &[Method, Property, ClassConstant]),
        ("Deprecated", &[Class, Function, Method, ClassConstant, Constant]),
        ("NoDiscard", &[Function, Method]),
        ("DelayedTargetValidation", ALL),
    ];
    table.iter().find(|(n, _)| name.eq_ignore_ascii_case(n.as_bytes())).map(|&(_, t)| t)
}

pub fn has_attribute(attributes: &[Attribute], name: &str) -> bool {
    attributes.iter().any(|a| a.name.resolved.eq_ignore_ascii_case(name.as_bytes()))
}

/// Whether a trace has arguments of this function to hide.
pub fn has_sensitive_parameters(function: &crate::call::Function) -> bool {
    function.decl.parameters.iter().any(|p| has_attribute(&p.attributes, "SensitiveParameter"))
}

impl Checker {
    pub fn attributes(&mut self, attributes: &[Attribute], target: Target) -> Check {
        for attribute in attributes {
            self.attribute_arguments(attribute)?;
        }
        let delayed = has_attribute(attributes, "DelayedTargetValidation");
        for (i, attribute) in attributes.iter().enumerate() {
            let name = &attribute.name.resolved;
            let Some(allowed) = builtin_targets(name) else {
                continue;
            };
            let allowed_here = allowed.contains(&target);
            if !allowed_here && !delayed {
                let allowed: Vec<&str> = allowed.iter().map(|t| t.name()).collect();
                return self.fail(format!(
                    "Attribute \"{}\" cannot target {} (allowed targets: {})",
                    text(name),
                    target.name(),
                    allowed.join(", ")
                ));
            }
            // Delaying the check of the target does not delay this one.
            let repeated = attributes.iter().enumerate().any(|(j, other)| {
                i != j && other.name.resolved.eq_ignore_ascii_case(name)
            });
            if repeated {
                return self.fail(format!("Attribute \"{}\" must not be repeated", text(name)));
            }
            if allowed_here && !delayed {
                self.validate_attribute(name, target)?;
            }
        }
        Ok(())
    }

    fn attribute_arguments(&mut self, attribute: &Attribute) -> Check {
        let mut seen: Vec<&[u8]> = Vec::new();
        for argument in attribute.arguments.iter().flatten() {
            let value = match &argument.kind {
                ArgumentKind::Unpack(_) => return self.fail("Cannot use unpacking in attribute argument list"),
                ArgumentKind::Named { name, value } => {
                    if seen.contains(&name.name.as_slice()) {
                        return self.fail(format!("Duplicate named parameter ${}", text(&name.name)));
                    }
                    seen.push(&name.name);
                    value
                }
                ArgumentKind::Positional(value) => {
                    if !seen.is_empty() {
                        return self.fail("Cannot use positional argument after named argument");
                    }
                    value
                }
                _ => return self.fail("Cannot create Closure as attribute argument"),
            };
            self.constant_expression(value, true)?;
        }
        Ok(())
    }

    /// The extra rules of some built-in attributes (zend_attributes.c).
    fn validate_attribute(&mut self, name: &[u8], target: Target) -> Check {
        if name.eq_ignore_ascii_case(b"NoDiscard") && self.function.hook.is_some() {
            return self.fail("#[\\NoDiscard] is not supported for property hooks");
        }
        let Some(class) = self.class.as_ref().filter(|_| target == Target::Class) else {
            return Ok(());
        };
        let shown = text(&class.name);
        let kind = match class.kind {
            ClassKind::Trait => "trait",
            ClassKind::Interface => "interface",
            ClassKind::Enum => "enum",
            ClassKind::Class => "class",
        };
        let is_plain_class = class.kind == ClassKind::Class;
        let message = if name.eq_ignore_ascii_case(b"Attribute") {
            if !is_plain_class {
                Some(format!("Cannot apply #[\\Attribute] to {kind} {shown}"))
            } else if class.is_abstract {
                Some(format!("Cannot apply #[\\Attribute] to abstract class {shown}"))
            } else {
                None
            }
        } else if name.eq_ignore_ascii_case(b"AllowDynamicProperties") {
            if class.is_readonly && class.kind != ClassKind::Trait && class.kind != ClassKind::Interface {
                Some(format!("Cannot apply #[\\AllowDynamicProperties] to readonly class {shown}"))
            } else if !is_plain_class {
                Some(format!("Cannot apply #[\\AllowDynamicProperties] to {kind} {shown}"))
            } else {
                None
            }
        } else if name.eq_ignore_ascii_case(b"Deprecated") && class.kind != ClassKind::Trait {
            Some(format!("Cannot apply #[\\Deprecated] to {kind} {shown}"))
        } else {
            None
        };
        match message {
            Some(message) => self.fail(message),
            None => Ok(()),
        }
    }
}
