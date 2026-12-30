//! The signatures PHP requires of magic methods
//! (`zend_check_magic_method_implementation` in zend_API.c).
//!
//! Follows Zend/zend_API.c of PHP 8.6 (BSD-3-Clause; The PHP Group
//! and Contributors). See THIRD_PARTY_NOTICES.md.

use super::Level;
use super::context::{Check, Checker, text};
use super::params::Signature;
use super::types::{self, CType};
use blitz_syntax::ast::{FunctionDecl, Visibility};

#[derive(Default)]
struct Rule {
    /// The number of parameters, if fixed.
    arguments: Option<usize>,
    /// `Some(true)`: must be static; `Some(false)`: must not.
    is_static: Option<bool>,
    public: bool,
    argument_types: &'static [u32],
    return_type: Option<u32>,
    no_return_type: bool,
}

fn rule(name: &[u8]) -> Option<Rule> {
    use types::{ARRAY, BOOL, NULL, OBJECT, STRING, VOID};
    let instance = |arguments, argument_types, return_type| Rule {
        arguments: Some(arguments),
        is_static: Some(false),
        public: true,
        argument_types,
        return_type,
        no_return_type: false,
    };
    Some(match name.to_ascii_lowercase().as_slice() {
        b"__construct" => Rule { is_static: Some(false), no_return_type: true, ..Rule::default() },
        b"__destruct" => Rule { public: false, no_return_type: true, ..instance(0, &[], None) },
        b"__clone" => Rule { public: false, ..instance(0, &[], Some(VOID)) },
        b"__get" => instance(1, &[STRING], None),
        b"__set" => instance(2, &[STRING], Some(VOID)),
        b"__unset" => instance(1, &[STRING], Some(VOID)),
        b"__isset" => instance(1, &[STRING], Some(BOOL)),
        b"__call" => instance(2, &[STRING, ARRAY], None),
        b"__callstatic" => Rule { is_static: Some(true), ..instance(2, &[STRING, ARRAY], None) },
        b"__tostring" => instance(0, &[], Some(STRING)),
        b"__debuginfo" => instance(0, &[], Some(ARRAY | NULL)),
        b"__serialize" => instance(0, &[], Some(ARRAY)),
        b"__unserialize" => instance(1, &[ARRAY], Some(VOID)),
        b"__set_state" => Rule { is_static: Some(true), ..instance(1, &[ARRAY], Some(OBJECT)) },
        b"__invoke" => Rule { is_static: Some(false), public: true, ..Rule::default() },
        b"__sleep" => instance(0, &[], Some(ARRAY)),
        b"__wakeup" => instance(0, &[], Some(VOID)),
        _ => return None,
    })
}

impl Checker {
    pub fn magic_method(&mut self, decl: &FunctionDecl, signature: &Signature) -> Check {
        let Some(rule) = rule(&decl.name.name) else {
            return Ok(());
        };
        self.at(decl.span);
        let method = format!("{}::{}", self.class_name(), text(&decl.name.name));
        let parameters = &signature.parameters;
        if let Some(wanted) = rule.arguments {
            if parameters.iter().filter(|p| !p.variadic).count() != wanted {
                return self.fail(match wanted {
                    0 => format!("Method {method}() cannot take arguments"),
                    1 => format!("Method {method}() must take exactly 1 argument"),
                    n => format!("Method {method}() must take exactly {n} arguments"),
                });
            }
            if parameters.iter().take(wanted).any(|p| p.by_ref) {
                return self.fail(format!("Method {method}() cannot take arguments by reference"));
            }
        }
        match rule.is_static {
            Some(true) if !decl.modifiers.is_static => {
                return self.fail(format!("Method {method}() must be static"));
            }
            Some(false) if decl.modifiers.is_static => {
                return self.fail(format!("Method {method}() cannot be static"));
            }
            _ => {}
        }
        if rule.public && !matches!(decl.modifiers.visibility, None | Some(Visibility::Public)) {
            self.warn(Level::Warning, format!("The magic method {method}() must have public visibility"));
        }
        for (i, (wanted, parameter)) in rule.argument_types.iter().zip(parameters).enumerate() {
            if let Some(type_) = &parameter.type_
                && !type_.has(*wanted)
            {
                return self.fail(format!(
                    "{method}(): Parameter #{} (${}) must be of type {} when declared",
                    i + 1,
                    text(&parameter.name),
                    CType::of(*wanted).to_text()
                ));
            }
        }
        let Some(declared) = &signature.return_type else {
            return Ok(());
        };
        if rule.no_return_type {
            return self.fail(format!("Method {method}() cannot declare a return type"));
        }
        let Some(wanted) = rule.return_type else {
            return Ok(());
        };
        if !declared.has(types::NEVER) {
            let mut extra = declared.mask & !wanted;
            if wanted == types::OBJECT {
                extra &= !types::STATIC;
            }
            if extra != 0 || (declared.is_class() && wanted != types::OBJECT) {
                let wanted = CType::of(wanted).to_text();
                return self.fail(format!("{method}(): Return type must be {wanted} when declared"));
            }
        }
        if decl.name.name.eq_ignore_ascii_case(b"__debuginfo") && declared.has(types::NULL) {
            let class = self.class_name();
            self.deprecated(format!(
                "Returning null from {class}::__debugInfo() is deprecated, make the return type non-nullable and return an empty array instead"
            ));
        }
        Ok(())
    }
}
