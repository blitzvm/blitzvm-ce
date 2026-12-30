//! Properties, class constants and enum cases.
//!
//! Follows Zend/zend_compile.c, zend_API.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::Level;
use super::attributes::Target;
use super::context::{Check, Checker, text};
use super::literal::literal_type;
use super::types::{self, CType};
use blitz_syntax::ast::*;

impl Checker {
    pub fn properties(&mut self, group: &PropertyGroup) -> Check {
        self.at(group.span);
        let Some(class) = &self.class else {
            return Ok(());
        };
        let (kind, class_name, readonly_class) = (class.kind, text(&class.name), class.is_readonly);
        let mut modifiers = group.modifiers;
        if kind == ClassKind::Enum {
            return self.fail(format!("Enum {class_name} cannot include properties"));
        }
        let private = modifiers.visibility == Some(Visibility::Private);
        if modifiers.is_final && private {
            return self.fail("Property cannot be both final and private");
        }
        if kind == ClassKind::Interface {
            if modifiers.is_final {
                return self.fail("Property in interface cannot be final");
            }
            if private || modifiers.visibility == Some(Visibility::Protected) {
                return self.fail("Property in interface cannot be protected or private");
            }
            if modifiers.is_abstract {
                return self.fail(
                    "Property in interface cannot be explicitly abstract. All interface members are implicitly abstract",
                );
            }
            modifiers.is_abstract = true;
        }
        for property in &group.properties {
            self.at(property.name.span);
            let name = property.name.name.clone();
            let shown = format!("{class_name}::${}", text(&name));
            if property.hooks.is_none() {
                if kind == ClassKind::Interface {
                    return self.fail("Interfaces may only include hooked properties");
                }
                if modifiers.is_abstract {
                    return self.fail("Only hooked properties may be declared abstract");
                }
            }
            let type_ = match &group.type_ {
                Some(written) => {
                    let (compiled, _) = self.type_decl(written, false)?;
                    if compiled.has(types::VOID | types::NEVER | types::CALLABLE) {
                        return self.fail(format!("Property {shown} cannot have type {}", compiled.to_text()));
                    }
                    Some(compiled)
                }
                None => None,
            };
            if self.class.as_ref().is_some_and(|c| c.properties.contains(&name)) {
                return self.fail(format!("Cannot redeclare {shown}"));
            }
            if let Some(default) = &property.default {
                self.constant_expression(default, false)?;
                self.property_default(default, type_.as_ref(), &shown)?;
            }
            let readonly = modifiers.is_readonly || readonly_class;
            if readonly {
                if type_.is_none() {
                    return self.fail(format!("Readonly property {shown} must have type"));
                }
                if modifiers.is_static {
                    return self.fail(format!("Static property {shown} cannot be readonly"));
                }
            }
            self.declare_property(&name, modifiers, type_.is_some(), readonly)?;
            if let Some(hooks) = &property.hooks {
                let has_default = property.default.is_some();
                self.hooks(&name, group.type_.as_ref(), modifiers, hooks, readonly, has_default)?;
            }
            self.attributes(&group.attributes, Target::Property)?;
        }
        Ok(())
    }

    fn property_default(&self, default: &Expr, type_: Option<&CType>, shown: &str) -> Check {
        let (Some(type_), Some(value)) = (type_, literal_type(default)) else {
            return Ok(());
        };
        if value.fits(type_) {
            return Ok(());
        }
        let intersection = type_.classes.len() == 1 && type_.classes[0].len() > 1;
        if value.bit == types::NULL && !intersection {
            let mut nullable = type_.clone();
            nullable.mask |= types::NULL;
            return self.fail(format!(
                "Default value for property of type {} may not be null. Use the nullable type {} to allow null default value",
                type_.to_text(),
                nullable.to_text()
            ));
        }
        self.fail(format!("Cannot use {} as default value for property {shown} of type {}", value.name, type_.to_text()))
    }

    /// Records a property and checks its set visibility
    /// (`zend_declare_typed_property`).
    pub fn declare_property(&mut self, name: &[u8], modifiers: Modifiers, typed: bool, readonly: bool) -> Check {
        let Some(class) = &mut self.class else {
            return Ok(());
        };
        class.properties.push(name.to_vec());
        let shown = format!("{}::${}", text(&class.name), text(name));
        let Some(set) = modifiers.set_visibility else {
            return Ok(());
        };
        let get = modifiers.visibility.unwrap_or(Visibility::Public);
        if !typed {
            return self.fail(format!("Property with asymmetric visibility {shown} must have type"));
        }
        let rank = |v| match v {
            Visibility::Public => 0,
            Visibility::Protected => 1,
            Visibility::Private => 2,
        };
        let _ = readonly;
        if rank(set) < rank(get) {
            return self.fail(format!("Visibility of property {shown} must not be weaker than set visibility"));
        }
        Ok(())
    }

    pub fn class_constants(&mut self, group: &ConstantGroup) -> Check {
        self.at(group.span);
        for constant in &group.constants {
            self.at(constant.name.span);
            let name = constant.name.name.clone();
            let shown = format!("{}::{}", self.class_name(), text(&name));
            let mut type_ = None;
            if let Some(written) = &group.type_ {
                let (compiled, _) = self.type_decl(written, false)?;
                if compiled.mask != types::MIXED && compiled.has(types::CALLABLE | types::VOID | types::NEVER) {
                    return self.fail(format!("Class constant {shown} cannot have type {}", compiled.to_text()));
                }
                type_ = Some(compiled);
            }
            if group.modifiers.visibility == Some(Visibility::Private) && group.modifiers.is_final {
                return self.fail(format!(
                    "Private constant {shown} cannot be final as it is not visible to other classes"
                ));
            }
            self.constant_expression(&constant.value, false)?;
            if let (Some(type_), Some(value)) = (&type_, literal_type(&constant.value))
                && !value.fits(type_)
            {
                return self.fail(format!(
                    "Cannot use {} as value for class constant {shown} of type {}",
                    value.name,
                    type_.to_text()
                ));
            }
            let public = matches!(group.modifiers.visibility, None | Some(Visibility::Public));
            if !public && self.class.as_ref().is_some_and(|c| c.is_interface()) {
                return self.fail(format!("Access type for interface constant {shown} must be public"));
            }
            self.declare_constant(&name)?;
            self.attributes(&group.attributes, Target::ClassConstant)?;
        }
        Ok(())
    }

    fn declare_constant(&mut self, name: &[u8]) -> Check {
        let Some(class) = &self.class else {
            return Ok(());
        };
        let kind = match class.kind {
            ClassKind::Class => "class",
            ClassKind::Interface => "interface",
            ClassKind::Trait => "trait",
            ClassKind::Enum => "enum",
        };
        let shown = format!("{}::{}", text(&class.name), text(name));
        let exists = class.constants.iter().any(|c| c == name);
        if name.eq_ignore_ascii_case(b"class") {
            return self.fail("A class constant must not be called 'class'; it is reserved for class name fetching");
        }
        if name.eq_ignore_ascii_case(b"namespace") {
            self.warn(Level::Deprecated, format!("Declaring {kind} constant called 'namespace' is deprecated"));
        }
        if exists {
            return self.fail(format!("Cannot redefine class constant {shown}"));
        }
        if let Some(class) = &mut self.class {
            class.constants.push(name.to_vec());
        }
        Ok(())
    }

    pub fn enum_case(&mut self, case: &EnumCase, backed: bool) -> Check {
        self.at(case.span);
        let class_name = self.class_name();
        if self.class.as_ref().is_none_or(|c| c.kind != ClassKind::Enum) {
            return self.fail("Case can only be used in enums");
        }
        let name = text(&case.name.name);
        match &case.value {
            None if backed => {
                return self.fail(format!("Case {name} of backed enum {class_name} must have a value"));
            }
            Some(_) if !backed => {
                return self.fail(format!("Case {name} of non-backed enum {class_name} must not have a value"));
            }
            Some(value) => self.constant_expression(value, false)?,
            None => {}
        }
        self.declare_constant(&case.name.name)?;
        self.attributes(&case.attributes, Target::ClassConstant)
    }
}
