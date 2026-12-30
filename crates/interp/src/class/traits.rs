//! `use SomeTrait;`: a trait's members are copied into the class, as if they
//! had been written there.
//!
//! Follows `Zend/zend_inheritance.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::{Class, ClassConstantInfo, ConstantState, Method, MethodBody, PropertyInfo};
use blitz_syntax::ast::ExprKind;
use crate::call::Function;
use crate::control::Result;
use crate::errors::E_COMPILE_WARNING;
use crate::interp::Interp;
use blitz_runtime::object::mangle;
use blitz_syntax::ast::*;
use std::collections::HashSet;
use std::rc::Rc;

impl Interp {
    pub(super) fn use_traits(&self, class: &mut Class, uses: &[&TraitUse]) -> Result<()> {
        let Some(first) = uses.first() else {
            return Ok(());
        };
        self.line.set(first.span.line);
        // The `insteadof` and `as` rules of every `use` cover all the traits.
        let mut traits = Vec::new();
        let mut adaptations = Vec::new();
        for trait_use in uses {
            for name in &trait_use.traits {
                let Some(found) = self.autoload_class(&name.resolved)? else {
                    return Err(self.error(format!("Trait \"{}\" not found", String::from_utf8_lossy(&name.resolved))));
                };
                if found.kind != ClassKind::Trait {
                    self.line.set(class.start_line);
                    return Err(self.error(format!(
                        "{} cannot use {} - it is not a trait",
                        class.name_str(),
                        found.name_str()
                    )));
                }
                self.check_deprecated_trait(&found, class)?;
                class.traits.push(found.name.clone());
                traits.push(found);
            }
            adaptations.extend(&trait_use.adaptations);
        }
        let mut excluded_methods = HashSet::new();
        for adaptation in &adaptations {
            self.check_adaptation(class, &traits, adaptation, &mut excluded_methods)?;
        }
        for used in &traits {
            for (lower, method) in &used.methods {
                let excluded = adaptations.iter().any(|a| match a {
                    TraitAdaptation::Precedence { method: name, instead_of, .. } => {
                        name.name.eq_ignore_ascii_case(lower)
                            && instead_of.iter().any(|t| t.resolved.eq_ignore_ascii_case(&used.name))
                    }
                    TraitAdaptation::Alias { .. } => false,
                });
                let mut visibility = None;
                let mut is_final = false;
                for adaptation in &adaptations {
                    let TraitAdaptation::Alias { trait_name, method: name, modifiers, alias } = adaptation else {
                        continue;
                    };
                    let from_this = trait_name.as_ref().is_none_or(|t| t.resolved.eq_ignore_ascii_case(&used.name));
                    if !from_this || !name.name.eq_ignore_ascii_case(lower) {
                        continue;
                    }
                    match alias {
                        // `as other`: a second name, even if the original
                        // is excluded.
                        Some(alias) => {
                            let copy = self.copy_trait_method(
                                class,
                                used,
                                method,
                                &alias.name,
                                modifiers.visibility,
                                modifiers.is_final,
                            );
                            self.warn_private_final(method, &copy)?;
                            self.add_trait_method(class, copy)?;
                        }
                        // `as private`: changes the original.
                        None => {
                            visibility = modifiers.visibility;
                            is_final = modifiers.is_final;
                        }
                    }
                }
                if !excluded {
                    let copy = self.copy_trait_method(class, used, method, &method.name, visibility, is_final);
                    self.warn_private_final(method, &copy)?;
                    self.add_trait_method(class, copy)?;
                }
            }
            self.copy_trait_members(class, used)?;
        }
        for adaptation in &adaptations {
            let TraitAdaptation::Alias { trait_name, method, alias: Some(alias), .. } = adaptation else {
                continue;
            };
            let used = traits.iter().find(|t| match trait_name {
                Some(name) => name.resolved.eq_ignore_ascii_case(&t.name),
                None => t.method(&method.name).is_some(),
            });
            if let Some(used) = used {
                let original = [used.name.as_slice(), b"::", &method.name].concat();
                class.trait_aliases.push((Rc::new(alias.name.clone()), Rc::new(original)));
            }
        }
        Ok(())
    }

    fn check_adaptation(
        &self,
        class: &Class,
        traits: &[Rc<Class>],
        adaptation: &TraitAdaptation,
        excluded: &mut HashSet<(Vec<u8>, usize)>,
    ) -> Result<()> {
        let used = |name: &Name| {
            if let Some(found) = traits.iter().find(|t| name.resolved.eq_ignore_ascii_case(&t.name)) {
                return Ok(found);
            }
            let message = match self.find_class(&name.resolved) {
                None => format!("Could not find trait {}", String::from_utf8_lossy(&name.resolved)),
                Some(found) if found.kind != ClassKind::Trait => format!(
                    "Class {} is not a trait, Only traits may be used in 'as' and 'insteadof' statements",
                    found.name_str()
                ),
                Some(found) => format!("Required Trait {} wasn't added to {}", found.name_str(), class.name_str()),
            };
            Err(self.compile_fatal(message))
        };
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        match adaptation {
            TraitAdaptation::Precedence { trait_name, method, instead_of } => {
                let winner = used(trait_name)?;
                if winner.method(&method.name).is_none() {
                    return Err(self.compile_fatal(format!(
                        "A precedence rule was defined for {}::{} but this method does not exist",
                        winner.name_str(),
                        text(&method.name)
                    )));
                }
                for other in instead_of {
                    let other = used(other)?;
                    if !excluded.insert((method.name.to_ascii_lowercase(), other.id)) {
                        return Err(self.compile_fatal(format!(
                            "Failed to evaluate a trait precedence ({}). Method of trait {} was defined to be excluded multiple times",
                            text(&method.name),
                            other.name_str()
                        )));
                    }
                    if other.id == winner.id {
                        return Err(self.compile_fatal(format!(
                            "Inconsistent insteadof definition. The method {} is to be used from {}, but {} is also on the exclude list",
                            text(&method.name),
                            winner.name_str(),
                            winner.name_str()
                        )));
                    }
                }
            }
            TraitAdaptation::Alias { trait_name, method, alias, .. } => {
                if let Some(name) = trait_name {
                    let found = used(name)?;
                    if found.method(&method.name).is_none() {
                        return Err(self.compile_fatal(format!(
                            "An alias was defined for {}::{} but this method does not exist",
                            found.name_str(),
                            text(&method.name)
                        )));
                    }
                    return Ok(());
                }
                let mut with_method = traits.iter().filter(|t| t.method(&method.name).is_some());
                match (with_method.next(), with_method.next()) {
                    (None, _) => {
                        let name = text(&method.name);
                        let message = match alias {
                            Some(alias) => format!(
                                "An alias ({}) was defined for method {name}(), but this method does not exist",
                                text(&alias.name)
                            ),
                            None => format!(
                                "The modifiers of the trait method {name}() are changed, but this method does not exist. Error"
                            ),
                        };
                        return Err(self.compile_fatal(message));
                    }
                    (Some(one), Some(two)) => {
                        let (name, one, two) = (text(&method.name), one.name_str(), two.name_str());
                        return Err(self.compile_fatal(format!(
                            "An alias was defined for method {name}(), which exists in both {one} and {two}. Use {one}::{name} or {two}::{name} to resolve the ambiguity"
                        )));
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// A method that `as` made private and final (zend_add_trait_method).
    fn warn_private_final(&self, original: &Method, copy: &Method) -> Result<()> {
        if !original.is_final
            && copy.is_final
            && copy.visibility == Visibility::Private
            && !copy.name.eq_ignore_ascii_case(b"__construct")
        {
            self.diagnose(E_COMPILE_WARNING, b"Private methods cannot be final as they are never overridden by other classes")?;
        }
        Ok(())
    }

    fn copy_trait_method(
        &self,
        class: &Class,
        used: &Class,
        method: &Method,
        name: &[u8],
        visibility: Option<Visibility>,
        is_final: bool,
    ) -> Method {
        let copy = |f: &Rc<Function>| {
            Rc::new(Function {
                name: Rc::new(name.to_vec()),
                decl: f.decl.clone(),
                file: f.file.clone(),
                strict: f.strict,
                namespace: f.namespace.clone(),
                trait_name: f.trait_name.clone().or_else(|| Some(used.name.clone())),
                class: Some(class.id),
                statics: Rc::default(),
            })
        };
        Method {
            name: Rc::new(name.to_vec()),
            body: match &method.body {
                MethodBody::Code(f) => MethodBody::Code(copy(f)),
                MethodBody::Abstract(f) => MethodBody::Abstract(copy(f)),
                MethodBody::Native(b) => MethodBody::Native(b.clone()),
            },
            visibility: visibility.unwrap_or(method.visibility),
            is_static: method.is_static,
            is_final: is_final || method.is_final,
            class_id: class.id,
            declared: method.declared.clone(),
        }
    }

    /// The class's own method wins over a trait's, which wins over an
    /// inherited one.
    fn add_trait_method(&self, class: &mut Class, method: Method) -> Result<()> {
        let lower = method.name.to_ascii_lowercase();
        if let Some(existing) = class.methods.get(&lower).cloned() {
            if existing.class_id == class.id {
                let from_trait = existing.function().is_some_and(|f| f.trait_name.is_some());
                if !from_trait {
                    // An abstract trait method states what the class's own
                    // method must look like.
                    if method.is_abstract() {
                        self.check_abstract_trait_method(class, &method, &existing)?;
                    }
                    return Ok(());
                }
                // The same method arriving through two traits is not two methods.
                if let (Some(old), Some(new)) = (existing.function(), method.function())
                    && Rc::ptr_eq(&old.decl, &new.decl)
                    && existing.visibility == method.visibility
                {
                    return Ok(());
                }
                if method.is_abstract() {
                    return self.check_abstract_trait_method(class, &method, &existing);
                }
                if existing.is_abstract() {
                    self.check_abstract_trait_method(class, &existing, &method)?;
                } else {
                    let new = method.function().and_then(|f| f.trait_name.clone()).unwrap_or_default();
                    let old = existing.function().and_then(|f| f.trait_name.clone()).unwrap_or_default();
                    let original = |m: &Method| {
                        let name = m.function().map(|f| f.decl.name.name.clone()).unwrap_or_default();
                        String::from_utf8_lossy(&name).into_owned()
                    };
                    return Err(self.compile_fatal(format!(
                        "Trait method {}::{} has not been applied as {}::{}, because of collision with {}::{}",
                        String::from_utf8_lossy(&new),
                        original(&method),
                        class.name_str(),
                        String::from_utf8_lossy(&method.name),
                        String::from_utf8_lossy(&old),
                        String::from_utf8_lossy(&existing.name)
                    )));
                }
            } else if method.is_abstract() {
                return self.check_abstract_trait_method(class, &method, &existing);
            } else {
                self.check_override(class, &existing, &method)?;
            }
        }
        class.methods.insert(lower, Rc::new(method));
        Ok(())
    }

    /// An abstract method of a trait states what the method under its name
    /// must look like, but not how visible it is. Errors name the trait.
    fn check_abstract_trait_method(&self, class: &Class, wanted: &Method, existing: &Method) -> Result<()> {
        let trait_name = wanted.function().and_then(|f| f.trait_name.clone());
        let used = trait_name.and_then(|name| self.find_class(&name));
        let wanted = Method {
            name: wanted.name.clone(),
            body: match &wanted.body {
                MethodBody::Code(f) => MethodBody::Code(f.clone()),
                MethodBody::Abstract(f) => MethodBody::Abstract(f.clone()),
                MethodBody::Native(f) => MethodBody::Native(f.clone()),
            },
            visibility: existing.visibility,
            is_static: wanted.is_static,
            is_final: wanted.is_final,
            class_id: used.map_or(wanted.class_id, |used| used.id),
            declared: wanted.declared.clone(),
        };
        self.check_override(class, &wanted, existing)
    }

    /// The trait used before `used` that declares a member, else the class
    /// itself.
    fn declared_first(&self, class: &Class, used: &Class, declares: impl Fn(&Class) -> bool) -> String {
        class
            .traits
            .iter()
            .take_while(|other| **other != used.name)
            .filter_map(|other| self.find_class(other))
            .find(|other| declares(other))
            .map_or_else(|| class.name_str(), |other| other.name_str())
    }

    fn copy_trait_members(&self, class: &mut Class, used: &Class) -> Result<()> {
        for (name, constant) in &used.constants {
            let mut copy = super::declare::copy_constant(constant);
            copy.class_id = class.id;
            if class.constants.get(name).is_some_and(|existing| existing.is_case && existing.class_id == class.id) {
                self.line.set(class.start_line);
                return Err(self.compile_fatal(format!(
                    "Cannot use trait {0}, because {0}::{1} conflicts with enum case {2}::{1}",
                    used.name_str(),
                    String::from_utf8_lossy(name),
                    class.name_str()
                )));
            }
            if let Some(existing) = class.constants.get(name)
                && existing.class_id == class.id
            {
                let written = |t: &Option<Type>| t.as_ref().map(|t| self.type_display(t, None));
                if !same_constant(existing, &copy) || written(&existing.type_) != written(&copy.type_) {
                    let first = self.declared_first(class, used, |other| other.constants.contains_key(name));
                    self.line.set(class.start_line);
                    return Err(self.compile_fatal(format!(
                        "{first} and {} define the same constant ({}) in the composition of {}. However, the definition differs and is considered incompatible. Class was composed",
                        used.name_str(),
                        String::from_utf8_lossy(name),
                        class.name_str()
                    )));
                }
                continue;
            }
            self.add_constant(class, copy, false)?;
        }
        for (name, property) in &used.properties {
            let mut info: PropertyInfo = (**property).clone();
            info.class_id = class.id;
            if class.is_readonly && !info.is_readonly {
                self.line.set(class.start_line);
                return Err(self.compile_fatal(format!(
                    "Readonly class {} cannot use trait with a non-readonly property {}::${}",
                    class.name_str(),
                    used.name_str(),
                    String::from_utf8_lossy(name)
                )));
            }
            if info.visibility == Visibility::Private {
                info.key = Rc::new(mangle(&info.name, Some(&class.name)));
            }
            if let Some(existing) = class.properties.get(name)
                && existing.class_id == class.id
            {
                if existing.has_hooks() || info.has_hooks() {
                    return Err(self.compile_fatal(format!(
                        "{} and {} define the same hooked property (${}) in the composition of {}. Conflict resolution between hooked properties is currently not supported. Class was composed",
                        self.declared_first(class, used, |other| other.properties.contains_key(name)),
                        used.name_str(),
                        String::from_utf8_lossy(name),
                        class.name_str()
                    )));
                }
                let compatible = existing.visibility == info.visibility
                    && existing.is_static == info.is_static
                    && existing.is_readonly == info.is_readonly
                    && existing.type_.as_ref().map(|t| self.type_display(t, None))
                        == info.type_.as_ref().map(|t| self.type_display(t, None))
                    && same_default(existing.default.as_deref(), info.default.as_deref());
                if !compatible {
                    return Err(self.compile_fatal(format!(
                        "{} and {} define the same property (${}) in the composition of {}. However, the definition differs and is considered incompatible. Class was composed",
                        self.declared_first(class, used, |other| other.properties.contains_key(name)),
                        used.name_str(),
                        String::from_utf8_lossy(name),
                        class.name_str()
                    )));
                }
                continue;
            }
            class.layout.retain(|p| p.name != info.name || p.visibility == Visibility::Private);
            if info.is_static {
                if info.default.is_none() {
                    class.statics.borrow_mut().insert(name.clone(), blitz_runtime::Value::Null.cell());
                } else {
                    class.statics.borrow_mut().remove(name);
                }
                class.properties.insert(name.clone(), Rc::new(info));
            } else {
                let info = Rc::new(info);
                class.layout.push(info.clone());
                class.properties.insert(name.clone(), info);
            }
        }
        Ok(())
    }
}

/// Whether two declarations of a constant agree. Values that are not yet
/// evaluated are compared when both are written as literals.
fn same_constant(a: &ClassConstantInfo, b: &ClassConstantInfo) -> bool {
    if a.visibility != b.visibility || a.is_final != b.is_final {
        return false;
    }
    match (&*a.state.borrow(), &*b.state.borrow()) {
        (ConstantState::Pending(a), ConstantState::Pending(b)) => same_value(a, b),
        _ => true,
    }
}

/// Whether two literals are equal; other expressions are taken to agree.
fn same_value(a: &Expr, b: &Expr) -> bool {
    match (&a.kind, &b.kind) {
        (ExprKind::Int(a), ExprKind::Int(b)) => a == b,
        (ExprKind::String(a), ExprKind::String(b)) => a == b,
        (ExprKind::Float(a), ExprKind::Float(b)) => a == b,
        (ExprKind::Bool(a), ExprKind::Bool(b)) => a == b,
        (ExprKind::Null, ExprKind::Null) => true,
        _ => !(is_literal(a) && is_literal(b)),
    }
}

fn is_literal(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::Int(_) | ExprKind::String(_) | ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Null)
}

/// No default is the same as `null` only for untyped properties, which have
/// the same type here.
fn same_default(a: Option<&Expr>, b: Option<&Expr>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => same_value(a, b),
        (None, None) => true,
        (Some(other), None) | (None, Some(other)) => matches!(other.kind, ExprKind::Null),
    }
}
