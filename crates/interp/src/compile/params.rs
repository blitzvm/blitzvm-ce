//! Parameter lists, promoted constructor parameters included.
//!
//! Follows Zend/zend_compile.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::attributes::Target;
use super::context::{Check, Checker, text};
use super::functions::is_auto_global;
use super::literal::literal_type;
use super::types::{self, CType};
use blitz_syntax::ast::*;
use blitz_syntax::ParseError;

/// What the rules for magic methods look at.
pub struct Signature {
    pub parameters: Vec<SignatureParameter>,
    /// The written return type.
    pub return_type: Option<CType>,
}

pub struct SignatureParameter {
    pub name: Vec<u8>,
    pub type_: Option<CType>,
    pub by_ref: bool,
    pub variadic: bool,
}

impl Checker {
    pub fn parameters(&mut self, decl: &FunctionDecl) -> Result<Vec<SignatureParameter>, ParseError> {
        let last_required = decl.parameters.iter().rposition(|p| p.default.is_none() && !p.variadic);
        let mut result: Vec<SignatureParameter> = Vec::new();
        for (i, parameter) in decl.parameters.iter().enumerate() {
            let type_ = self.parameter(decl, parameter, last_required.filter(|&last| i < last))?;
            result.push(SignatureParameter {
                name: parameter.name.name.clone(),
                type_,
                by_ref: parameter.by_ref,
                variadic: parameter.variadic,
            });
        }
        Ok(result)
    }

    /// `required_after` is the position of a later parameter without a default.
    fn parameter(
        &mut self,
        decl: &FunctionDecl,
        parameter: &Parameter,
        required_after: Option<usize>,
    ) -> Result<Option<CType>, ParseError> {
        let name = &parameter.name.name;
        let shown = text(name);
        let promoted = is_promoted(parameter);
        self.at(parameter.span);
        if is_auto_global(name) {
            return Err(self.error(format!("Cannot re-assign auto-global variable {shown}")));
        }
        if self.function.parameters.contains(name) {
            return Err(self.error(format!("Redefinition of parameter ${shown}")));
        }
        if name == b"this" {
            return Err(self.error("Cannot use $this as parameter"));
        }
        if name == b"http_response_header" {
            self.function.assigned_response_header = true;
        }
        let after_variadic = decl.parameters.iter().take(self.function.parameters.len()).any(|p| p.variadic);
        if after_variadic {
            return Err(self.error("Only the last parameter can be variadic"));
        }
        self.function.parameters.push(name.clone());
        if let Some(default) = &parameter.default {
            if parameter.variadic {
                return Err(self.error("Variadic parameter cannot have a default value"));
            }
            self.constant_expression(default, true)?;
        }
        let property = if promoted { Target::Property } else { Target::Parameter };
        if promoted {
            // Attributes for either the parameter or the property are fine.
            let allowed: Vec<Attribute> = parameter.attributes.clone();
            if self.attributes(&allowed, Target::Parameter).is_err() {
                self.attributes(&allowed, property)?;
            }
        } else {
            self.attributes(&parameter.attributes, Target::Parameter)?;
        }
        self.at(parameter.span);
        let default = parameter.default.as_ref().and_then(literal_type);
        let mut type_ = None;
        let mut forced_null = false;
        if let Some(written) = &parameter.type_ {
            let force = !promoted && default.as_ref().is_some_and(|d| d.bit == types::NULL);
            let (compiled, forced) = self.type_decl(written, force)?;
            forced_null = forced;
            if forced {
                let function = self.function_display();
                self.deprecated(format!(
                    "{function}(): Implicitly marking parameter ${shown} as nullable is deprecated, the explicit nullable type must be used instead"
                ));
            }
            if compiled.has(types::VOID) {
                return Err(self.error("void cannot be used as a parameter type"));
            }
            if compiled.has(types::NEVER) {
                return Err(self.error("never cannot be used as a parameter type"));
            }
            if let Some(default) = &default
                && !force
                && !default.fits(&compiled)
            {
                return Err(self.error(format!(
                    "Cannot use {} as default value for parameter ${shown} of type {}",
                    default.name,
                    compiled.to_text()
                )));
            }
            type_ = Some(compiled);
        }
        if let Some(later) = required_after
            && parameter.default.is_some()
            && !forced_null
        {
            let function = self.function_display();
            let later = text(&decl.parameters[later].name.name);
            self.deprecated(format!(
                "{function}(): Optional parameter ${shown} declared before required parameter ${later} is implicitly treated as a required parameter"
            ));
        }
        if promoted {
            self.promoted_property(decl, parameter, type_.as_ref())?;
        }
        Ok(type_)
    }

    fn promoted_property(&mut self, decl: &FunctionDecl, parameter: &Parameter, type_: Option<&CType>) -> Check {
        let is_constructor = !self.function.is_closure
            && self.function.name.as_ref().is_some_and(|n| n.eq_ignore_ascii_case(b"__construct"));
        let Some(class) = self.class.as_ref().filter(|_| is_constructor) else {
            return self.fail("Cannot declare promoted property outside a constructor");
        };
        if decl.modifiers.is_abstract || class.is_interface() {
            return self.fail("Cannot declare promoted property in an abstract constructor");
        }
        if parameter.variadic {
            return self.fail("Cannot declare variadic promoted property");
        }
        let name = parameter.name.name.clone();
        let (class_name, shown) = (text(&class.name), text(&name));
        let readonly = parameter.modifiers.is_readonly || class.is_readonly;
        if class.properties.contains(&name) {
            return self.fail(format!("Cannot redeclare {class_name}::${shown}"));
        }
        if let Some(type_) = type_
            && type_.has(types::CALLABLE)
        {
            return self.fail(format!("Property {class_name}::${shown} cannot have type {}", type_.to_text()));
        }
        if type_.is_none() && parameter.hooks.is_none() && readonly {
            return self.fail(format!("Readonly property {class_name}::${shown} must have type"));
        }
        self.declare_property(&name, parameter.modifiers, type_.is_some(), readonly)?;
        match &parameter.hooks {
            Some(hooks) => self.hooks(&name, parameter.type_.as_ref(), parameter.modifiers, hooks, readonly, false),
            None => Ok(()),
        }
    }
}

/// Any modifier or hook turns a constructor parameter into a property.
fn is_promoted(parameter: &Parameter) -> bool {
    parameter.modifiers.visibility.is_some()
        || parameter.modifiers.set_visibility.is_some()
        || parameter.modifiers.is_readonly
        || parameter.modifiers.is_final
        || parameter.hooks.is_some()
}
