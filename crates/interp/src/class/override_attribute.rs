//! `#[\Override]`: a member that carries it must override or implement one
//! the class inherits. PHP checks this when it links the class.

use super::{Class, MethodBody, PropertyInfo};
use crate::control::Result;
use crate::interp::Interp;
use blitz_syntax::ast::{Attribute, ClassKind, Visibility};
use std::rc::Rc;

fn marked(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|a| a.name.resolved.eq_ignore_ascii_case(b"Override"))
}

impl Interp {
    pub(super) fn check_override_attributes(&self, class: &Class) -> Result<()> {
        // A trait is judged by the classes that use it.
        if class.kind == ClassKind::Trait {
            return Ok(());
        }
        let interfaces: Vec<Rc<Class>> = class.interfaces.iter().map(|&id| self.class(id)).collect();
        let parent = class.parent.as_ref();
        for (lower, method) in &class.methods {
            let (MethodBody::Code(function) | MethodBody::Abstract(function)) = &method.body else {
                continue;
            };
            if method.class_id != class.id || !marked(&function.decl.attributes) {
                continue;
            }
            // A constructor only has to match an abstract one.
            let constructor = lower.as_slice() == b"__construct";
            let inherited = parent.and_then(|p| p.methods.get(lower)).is_some_and(|m| {
                m.visibility != Visibility::Private && (!constructor || matches!(m.body, MethodBody::Abstract(_)))
            });
            // So does an abstract method of a trait the class uses.
            let from_trait = class.traits.iter().filter_map(|name| self.find_class(name)).any(|used| {
                used.methods.get(lower).is_some_and(|m| matches!(m.body, MethodBody::Abstract(_)))
            });
            if !inherited && !from_trait && !interfaces.iter().any(|i| i.methods.contains_key(lower)) {
                self.line.set(function.decl.span.line);
                return Err(self.compile_fatal(format!(
                    "{}::{}() has #[\\Override] attribute, but no matching parent method exists",
                    class.name_str(),
                    String::from_utf8_lossy(&method.name)
                )));
            }
        }
        for (name, property) in &class.properties {
            if property.class_id != class.id || !marked(&property.attributes) {
                continue;
            }
            let inherited = parent
                .and_then(|p| p.properties.get(name))
                .is_some_and(|p| p.visibility != Visibility::Private);
            if !inherited && !interfaces.iter().any(|i| i.properties.contains_key(name)) {
                return Err(self.compile_fatal(format!(
                    "{}::${} has #[\\Override] attribute, but no matching parent property exists",
                    class.name_str(),
                    String::from_utf8_lossy(name)
                )));
            }
        }
        // A hook overrides the same hook, or one of a property without any.
        for (name, property) in &class.properties {
            if property.class_id != class.id {
                continue;
            }
            for (kind, hook) in [("get", &property.get_hook), ("set", &property.set_hook)] {
                let Some(function) = hook.as_ref().filter(|f| marked(&f.decl.attributes)) else {
                    continue;
                };
                let same = |p: &PropertyInfo| {
                    if kind == "get" { p.get_hook.is_some() } else { p.set_hook.is_some() }
                };
                let inherited = parent
                    .and_then(|p| p.properties.get(name))
                    // A backed property has `get`, and `set` unless it is readonly
                    // (`property_has_operation`).
                    .is_some_and(|p| {
                        let backed = !p.is_virtual && (kind == "get" || !p.is_readonly);
                        p.visibility != Visibility::Private && (backed || same(p))
                    });
                if !inherited && !interfaces.iter().any(|i| i.properties.get(name).is_some_and(|p| same(p))) {
                    self.line.set(function.decl.span.line);
                    return Err(self.compile_fatal(format!(
                        "{}::${}::{kind}() has #[\\Override] attribute, but no matching parent method exists",
                        class.name_str(),
                        String::from_utf8_lossy(name)
                    )));
                }
            }
        }
        for (name, constant) in &class.constants {
            if constant.class_id != class.id || !marked(&constant.attributes) {
                continue;
            }
            let inherited = parent
                .and_then(|p| p.constants.get(name))
                .is_some_and(|c| c.visibility != Visibility::Private);
            if !inherited && !interfaces.iter().any(|i| i.constants.contains_key(name)) {
                return Err(self.compile_fatal(format!(
                    "{}::{} has #[\\Override] attribute, but no matching parent constant exists",
                    class.name_str(),
                    String::from_utf8_lossy(name)
                )));
            }
        }
        Ok(())
    }
}
