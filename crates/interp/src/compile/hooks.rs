//! Property hooks.
//!
//! Follows Zend/zend_compile.c, zend_inheritance.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::attributes::Target;
use super::context::{Check, Checker, FunctionContext, text};
use super::types::{self, CType};
use blitz_syntax::ast::*;

impl Checker {
    /// The `{ get ... set ... }` of a property already declared.
    pub fn hooks(
        &mut self,
        property: &[u8],
        type_: Option<&Type>,
        modifiers: Modifiers,
        hooks: &[FunctionDecl],
        readonly: bool,
        has_default: bool,
    ) -> Check {
        let Some(class) = &self.class else {
            return Ok(());
        };
        let interface = class.is_interface();
        let has_parent = class.parent.is_some();
        let class_name = text(&class.name);
        let shown = format!("{class_name}::${}", text(property));
        if readonly {
            return self.fail("Hooked properties cannot be readonly");
        }
        if hooks.is_empty() {
            return self.fail("Property hook list must not be empty");
        }
        let private = modifiers.visibility == Some(Visibility::Private);
        let abstract_property = modifiers.is_abstract || interface;
        let (mut get, mut set, mut abstract_hook) = (false, false, false);
        for hook in hooks {
            self.at(hook.span);
            let name = text(&hook.name.name);
            if modifiers.is_static {
                return self.fail("Cannot declare hooks for static property");
            }
            if hook.modifiers.is_final && private {
                return self.fail("Property hook cannot be both final and private");
            }
            let is_abstract = interface || (modifiers.is_abstract && hook.body.is_none());
            if is_abstract {
                abstract_hook = true;
                if hook.body.is_some() {
                    return self.fail("Abstract property hook cannot have body");
                }
                if private {
                    return self.fail("Property hook cannot be both abstract and private");
                }
                if hook.modifiers.is_final {
                    return self.fail("Property hook cannot be both abstract and final");
                }
            } else if hook.body.is_none() {
                return self.fail("Non-abstract property hook must have a body");
            }
            let kind = match hook.name.name.to_ascii_lowercase().as_slice() {
                b"get" => "get",
                b"set" => "set",
                _ => {
                    return self.fail(format!(
                        "Unknown hook \"{name}\" for property {shown}, expected \"get\" or \"set\""
                    ));
                }
            };
            if kind == "get" {
                if hook.parameter_list {
                    return self.fail(format!("get hook of property {shown} must not have a parameter list"));
                }
            } else {
                self.set_hook_parameter(hook, &name, &shown, type_)?;
            }
            self.hook_body(property, kind, type_, hook)?;
            if is_abstract {
                if let Some(class) = &mut self.class {
                    class.abstract_members.push(format!("{shown}::{kind}").into_bytes());
                }
            }
            let seen = if kind == "get" { &mut get } else { &mut set };
            if std::mem::replace(seen, true) {
                return self.fail(format!("Cannot redeclare property hook \"{name}\""));
            }
        }
        if has_parent {
            // What the parent has decides the rest, when the class is linked.
            return Ok(());
        }
        let is_virtual = interface
            || !hooks.iter().any(|h| {
                (h.name.name.eq_ignore_ascii_case(b"set") && h.arrow_body)
                    || h.body.as_ref().is_some_and(|b| crate::compile::uses_property(b, property))
            });
        if is_virtual && has_default {
            return self.fail(format!("Cannot specify default value for virtual hooked property {shown}"));
        }
        let by_ref_get = hooks.iter().any(|h| h.returns_ref && h.name.name.eq_ignore_ascii_case(b"get"));
        if by_ref_get && !is_virtual && set {
            return self.fail(format!(
                "Get hook of backed property {class_name}::{} with set hook may not return by reference",
                text(property)
            ));
        }
        if abstract_property && !abstract_hook {
            return self.fail(format!("Abstract property {shown} must specify at least one abstract hook"));
        }
        // Built-in classes declare virtual properties that only they may set.
        let built_in = self.file_name.as_bytes() == crate::interp::PRELUDE_FILE;
        if is_virtual && modifiers.set_visibility.is_some() && (!get || !set) && !built_in {
            let prefix = if get { "get-only" } else { "set-only" };
            return self.fail(format!("{prefix} virtual property {shown} must not specify asymmetric visibility"));
        }
        Ok(())
    }

    fn set_hook_parameter(&mut self, hook: &FunctionDecl, name: &str, shown: &str, type_: Option<&Type>) -> Check {
        if hook.parameters.is_empty() {
            return Ok(());
        }
        if hook.parameters.len() != 1 {
            return self.fail(format!("{name} hook of property {shown} must accept exactly one parameters"));
        }
        let value = &hook.parameters[0];
        let parameter = format!("Parameter ${} of {name} hook {shown}", text(&value.name.name));
        if value.by_ref {
            return self.fail(format!("{parameter} must not be pass-by-reference"));
        }
        if value.variadic {
            return self.fail(format!("{parameter} must not be variadic"));
        }
        if value.default.is_some() {
            return self.fail(format!("{parameter} must not have a default value"));
        }
        let incompatible = format!(
            "Type of parameter ${} of hook {shown}::set must be compatible with property type",
            text(&value.name.name)
        );
        match (type_, &value.type_) {
            (None, None) => Ok(()),
            (Some(property), Some(written)) => {
                let property = self.type_decl(property, false)?.0;
                let accepted = self.type_decl(written, false)?.0;
                if covers(&accepted, &property) { Ok(()) } else { self.fail(incompatible) }
            }
            _ => self.fail(incompatible),
        }
    }

    fn hook_body(&mut self, property: &[u8], kind: &'static str, type_: Option<&Type>, hook: &FunctionDecl) -> Check {
        let mut name = b"$".to_vec();
        name.extend_from_slice(property);
        name.extend_from_slice(format!("::{kind}").as_bytes());
        let context = FunctionContext {
            name: Some(name),
            hook: Some((property.to_vec(), kind)),
            ..FunctionContext::default()
        };
        // The hook takes its types from the property.
        let mut decl = hook.clone();
        if kind == "get" {
            decl.return_type = type_.cloned();
        } else {
            decl.return_type = None;
            if decl.arrow_body
                && let Some([Stmt { kind: StmtKind::Return(Some(value)), span }]) = decl.body.as_deref()
            {
                let statement = Stmt { kind: StmtKind::Expression(value.clone()), span: *span };
                decl.body = Some(vec![statement]);
            }
        }
        let fallback = (kind == "set").then(|| CType::of(types::VOID));
        self.function_body(&decl, context, Target::Method, fallback).map(|_| ())
    }
}

/// Whether `wide` accepts everything `narrow` does, as far as that is known
/// without loading classes.
fn covers(wide: &CType, narrow: &CType) -> bool {
    if wide.mask == types::MIXED {
        return true;
    }
    if wide.is_class() && narrow.is_class() {
        return true;
    }
    narrow.mask & !wide.mask == 0 && (!narrow.is_class() || wide.has(types::OBJECT))
}
