//! Classes, interfaces, traits and enums: their headers, methods and trait
//! uses.
//!
//! Follows Zend/zend_compile.c, zend_inheritance.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::attributes::Target;
use super::context::{Check, Checker, ClassContext, FunctionContext, text};
use super::names::unqualified;
use super::types::{self, CType};
use blitz_syntax::ast::*;

impl Checker {
    pub fn class_declaration(&mut self, decl: &ClassDecl) -> Check {
        self.at(decl.span);
        let name = match &decl.name {
            Some(short) => {
                if self.class.is_some() {
                    return self.fail("Class declarations may not be nested");
                }
                let kind = match decl.kind {
                    ClassKind::Enum => "an enum name",
                    ClassKind::Interface => "an interface name",
                    ClassKind::Trait => "a trait name",
                    ClassKind::Class => "a class name",
                };
                self.valid_class_name(&short.name, kind)?;
                if !self.declare_symbol(UseKind::Class, &short.name, &decl.full_name) {
                    return self.fail(format!(
                        "Cannot redeclare class {} (previously declared as local import)",
                        text(&decl.full_name)
                    ));
                }
                decl.full_name.clone()
            }
            None => {
                let base = decl.extends.as_ref().or(decl.implements.first());
                let mut name = base.map_or_else(|| b"class".to_vec(), |n| n.resolved.clone());
                name.extend_from_slice(b"@anonymous");
                name
            }
        };
        if let Some(parent) = &decl.extends {
            self.reserved_reference(parent, "class name")?;
        }
        let context = ClassContext {
            name,
            kind: decl.kind,
            is_abstract: decl.modifiers.is_abstract,
            is_readonly: decl.modifiers.is_readonly,
            anonymous: decl.name.is_none(),
            parent: decl.extends.as_ref().map(|p| p.resolved.clone()),
            methods: Vec::new(),
            properties: Vec::new(),
            constants: Vec::new(),
            abstract_members: Vec::new(),
        };
        let outer = self.class.replace(context);
        let result = self.class_body(decl);
        self.class = outer;
        result
    }

    /// A class named in a header may not be `self`, `parent` or `static`.
    fn reserved_reference(&self, name: &Name, what: &str) -> Check {
        let lower = name.resolved.to_ascii_lowercase();
        if name.kind == NameKind::Unqualified && matches!(lower.as_slice(), b"self" | b"parent" | b"static") {
            return self.fail(format!("Cannot use \"{}\" as {what}, as it is reserved", text(&name.written)));
        }
        Ok(())
    }

    fn class_body(&mut self, decl: &ClassDecl) -> Check {
        self.attributes(&decl.attributes, Target::Class)?;
        self.at(decl.span);
        for interface in &decl.implements {
            self.reserved_reference(interface, "interface name")?;
        }
        if let Some(backing) = &decl.backing_type {
            let (compiled, _) = self.type_decl(backing, false)?;
            if compiled.is_class() || (compiled.mask != types::INT && compiled.mask != types::STRING) {
                return self.fail(format!("Enum backing type must be int or string, {} given", compiled.to_text()));
            }
        }
        for member in &decl.members {
            match member {
                Member::Method(method) => self.method(method)?,
                Member::Properties(group) => self.properties(group)?,
                Member::Constants(group) => self.class_constants(group)?,
                Member::EnumCase(case) => self.enum_case(case, decl.backing_type.is_some())?,
                Member::TraitUse(uses) => self.trait_use(uses)?,
            }
        }
        self.at(decl.span);
        self.abstract_leftovers()
    }

    /// A concrete class without a parent cannot keep abstract members.
    fn abstract_leftovers(&self) -> Check {
        let Some(class) = &self.class else {
            return Ok(());
        };
        let count = class.abstract_members.len();
        // An anonymous class is told at its declaration, under its full name.
        if count == 0 || class.is_abstract || class.kind != ClassKind::Class || class.name.starts_with(b"class@anonymous") {
            return Ok(());
        }
        let (s, listed) = (if count > 1 { "s" } else { "" }, &class.abstract_members[..count.min(3)]);
        let mut names = listed.iter().map(|m| text(m)).collect::<Vec<_>>().join(", ");
        if count > 3 {
            names.push_str(", ...");
        }
        self.fail(format!(
            "Class {} contains {count} abstract method{s} and must therefore be declared abstract or implement the remaining method{s} ({names})",
            text(&class.name)
        ))
    }

    fn method(&mut self, decl: &FunctionDecl) -> Check {
        self.at(decl.span);
        self.method_header(decl)?;
        let name = decl.name.name.clone();
        let fallback = name.eq_ignore_ascii_case(b"__tostring").then(|| CType::of(types::STRING));
        let context = FunctionContext { name: Some(name), ..FunctionContext::default() };
        let signature = self.function_body(decl, context, Target::Method, fallback)?;
        self.magic_method(decl, &signature)
    }

    /// The rules about modifiers and bodies (`zend_begin_method_decl`).
    fn method_header(&mut self, decl: &FunctionDecl) -> Check {
        let Some(class) = &self.class else {
            return Ok(());
        };
        let (kind, anonymous) = (class.kind, class.anonymous);
        let (class_abstract, class_name) = (class.is_abstract, text(&class.name));
        let name = &decl.name.name;
        let shown = text(name);
        let modifiers = decl.modifiers;
        let private = modifiers.visibility == Some(Visibility::Private);
        if modifiers.is_readonly {
            return self.fail("Cannot use 'readonly' as method modifier");
        }
        if private && modifiers.is_final && !name.eq_ignore_ascii_case(b"__construct") {
            self.warn(
                super::Level::CompileWarning,
                "Private methods cannot be final as they are never overridden by other classes",
            );
        }
        if modifiers.is_abstract && !class_abstract && kind != ClassKind::Trait {
            return self.fail(match kind {
                _ if anonymous => format!("Anonymous class method {shown}() must not be abstract"),
                ClassKind::Enum => format!("Enum method {class_name}::{shown}() must not be abstract"),
                ClassKind::Interface => format!("Interface method {class_name}::{shown}() must not be abstract"),
                _ => format!(
                    "Class {class_name} declares abstract method {shown}() and must therefore be declared abstract"
                ),
            });
        }
        let interface = kind == ClassKind::Interface;
        if interface {
            if !matches!(modifiers.visibility, None | Some(Visibility::Public)) {
                return self.fail(format!("Access type for interface method {class_name}::{shown}() must be public"));
            }
            if modifiers.is_final {
                return self.fail(format!("Interface method {class_name}::{shown}() must not be final"));
            }
        }
        let word = if interface { "Interface" } else { "Abstract" };
        if interface || modifiers.is_abstract {
            if private && kind != ClassKind::Trait {
                return self.fail(format!("{word} function {class_name}::{shown}() cannot be declared private"));
            }
            if decl.body.is_some() {
                return self.fail(format!("{word} function {class_name}::{shown}() cannot contain body"));
            }
        } else if decl.body.is_none() {
            return self.fail(format!("Non-abstract method {class_name}::{shown}() must contain body"));
        }
        let lower = name.to_ascii_lowercase();
        if let Some(class) = &mut self.class {
            if class.methods.contains(&lower) {
                return self.fail(format!("Cannot redeclare {class_name}::{shown}()"));
            }
            class.methods.push(lower);
        }
        Ok(())
    }

    fn trait_use(&mut self, uses: &TraitUse) -> Check {
        self.at(uses.span);
        for used in &uses.traits {
            if let Some(class) = &self.class
                && class.is_interface()
            {
                return self.fail(format!(
                    "Cannot use traits inside of interfaces. {} is used in {}",
                    text(unqualified(&used.resolved)),
                    text(&class.name)
                ));
            }
            self.reserved_reference(used, "trait name")?;
        }
        for adaptation in &uses.adaptations {
            match adaptation {
                TraitAdaptation::Precedence { instead_of, trait_name, .. } => {
                    self.reserved_reference(trait_name, "trait name")?;
                    for name in instead_of {
                        self.reserved_reference(name, "trait name")?;
                    }
                }
                TraitAdaptation::Alias { modifiers, trait_name, .. } => {
                    if let Some(trait_name) = trait_name {
                        self.reserved_reference(trait_name, "trait name")?;
                    }
                    if modifiers.is_static {
                        return self.fail("Cannot use \"static\" as method modifier in trait alias");
                    }
                    if modifiers.is_abstract {
                        return self.fail("Cannot use \"abstract\" as method modifier in trait alias");
                    }
                }
            }
        }
        Ok(())
    }
}
