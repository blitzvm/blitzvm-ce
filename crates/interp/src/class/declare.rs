//! Declaring functions and classes, and linking a class with what it
//! extends, implements and uses.

use crate::ext::reflection::export::export;
use super::{Class, ClassConstantInfo, ConstantState, Method, MethodBody, PropertyInfo};
use crate::builtin::{Builtin, Param};
use crate::call::Function;
use crate::compile::attributes::has_attribute;
use crate::control::Result;
use crate::interp::Interp;
use blitz_runtime::object::mangle;
use blitz_runtime::{Str, Value};
use blitz_syntax::ast::*;
use indexmap::IndexMap;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// The namespace part of a full name.
pub fn namespace_of(full_name: &[u8]) -> Str {
    let end = full_name.iter().rposition(|&b| b == b'\\').unwrap_or(0);
    Rc::new(full_name[..end].to_vec())
}

impl Interp {
    /// `hoisted` for a function declared before its file runs.
    pub fn declare_function(&self, decl: &Rc<FunctionDecl>, file: &Str, strict: bool, hoisted: bool) -> Result<()> {
        let lower = decl.full_name.to_ascii_lowercase();
        let existing = self.functions.borrow().get(&lower).cloned();
        if let Some(existing) = &existing
            && self.was_preloaded((&existing.file, existing.decl.span.line), file, decl.span.line)
        {
            return Ok(());
        }
        if existing.is_some() || self.builtins.contains_key(&lower) {
            let place = existing.map_or_else(String::new, |f| {
                format!(" (previously declared in {}:{})", String::from_utf8_lossy(&f.file), f.decl.span.line)
            });
            self.line.set(decl.span.line);
            let message = format!("Cannot redeclare function {}(){place}", String::from_utf8_lossy(&decl.full_name));
            return Err(if hoisted { self.compile_fatal(message) } else { self.fatal(message) });
        }
        let function = Function {
            name: Rc::new(decl.full_name.clone()),
            decl: decl.clone(),
            file: file.clone(),
            strict,
            namespace: namespace_of(&decl.full_name),
            trait_name: None,
            class: None,
            statics: Rc::default(),
        };
        self.functions.borrow_mut().insert(lower, Rc::new(function));
        Ok(())
    }

    pub fn anonymous_class(&self, decl: &ClassDecl, file: &Str, strict: bool) -> Result<Rc<Class>> {
        // Each compilation of a file or of evaluated text declares its own
        // class, and has its own copy of the file's name, which is kept.
        let key = (Rc::as_ptr(file) as usize, decl.span.start);
        if let Some(&(_, id)) = self.anonymous_classes.borrow().get(&key) {
            return Ok(self.class(id));
        }
        // `ParentClass@anonymous`, followed by a zero byte and where it is.
        let base = decl
            .extends
            .as_ref()
            .or_else(|| decl.implements.first())
            .map_or_else(|| b"class".to_vec(), |n| n.resolved.clone());
        let mut name = base;
        name.extend_from_slice(b"@anonymous\0");
        name.extend_from_slice(file);
        name.extend_from_slice(format!(":{}${:x}", decl.span.line, self.anonymous_classes.borrow().len()).as_bytes());
        let class = self.build_class(decl, Rc::new(name), file, strict)?;
        self.anonymous_classes.borrow_mut().insert(key, (file.clone(), class.id));
        self.emit_delayed_diagnostics()?;
        Ok(class)
    }

    pub fn declare_class(&self, decl: &ClassDecl, file: &Str, strict: bool) -> Result<Rc<Class>> {
        let name = Rc::new(decl.full_name.clone());
        self.line.set(decl.span.line);
        if let Some(existing) = self.find_class(&name) {
            if !existing.internal && self.was_preloaded((&existing.file, existing.start_line), file, decl.span.line) {
                return Ok(existing);
            }
            let place = if existing.internal {
                String::new()
            } else {
                format!(
                    " (previously declared in {}:{})",
                    String::from_utf8_lossy(&existing.file),
                    existing.start_line
                )
            };
            return Err(self.compile_fatal(format!(
                "Cannot redeclare {} {}{place}",
                existing.kind_word(),
                existing.name_str()
            )));
        }
        let lower = name.to_ascii_lowercase();
        let parent = decl.extends.as_ref().map(|parent| parent.resolved.clone());
        self.declaring.borrow_mut().push((lower.clone(), parent));
        let class = self.build_class(decl, name, file, strict);
        self.declaring.borrow_mut().retain(|(declaring, _)| *declaring != lower);
        let class = class.map_err(|unwind| self.abandon_class(&String::from_utf8_lossy(&decl.full_name), unwind))?;
        // A file being entered tells them when all its declarations are made.
        if !self.hoisting.get() {
            self.emit_delayed_diagnostics()?;
        }
        Ok(class)
    }

    /// Whether everything a class needs is already there, so that it can be
    /// declared before the script runs.
    pub fn can_hoist(&self, decl: &ClassDecl) -> bool {
        let has_traits = decl.members.iter().any(|m| matches!(m, Member::TraitUse(_)));
        if has_traits || decl.kind == ClassKind::Enum {
            return false;
        }
        let parent_known = decl.extends.as_ref().is_none_or(|p| self.find_class(&p.resolved).is_some());
        // An interface that extends others has them in `implements`.
        // Nor when checking an override would need a class still to come.
        let later = |type_: &Type| {
            class_names(type_)
                .into_iter()
                .any(|name| !name.eq_ignore_ascii_case(&decl.full_name) && self.is_unknown_class(name))
        };
        let signature_later = |function: &FunctionDecl| {
            let parameters = function.parameters.iter().filter_map(|p| p.type_.as_ref());
            parameters.chain(&function.return_type).any(later)
        };
        // A `set` hook is judged against its property's type.
        let hooks_known = !decl.members.iter().any(|m| match m {
            Member::Properties(group) => group.properties.iter().flat_map(|p| p.hooks.iter().flatten()).any(|hook| {
                !hook.parameters.is_empty() && (group.type_.as_ref().is_some_and(later) || signature_later(hook))
            }),
            _ => false,
        });
        let parent = decl.extends.as_ref().and_then(|p| self.find_class(&p.resolved));
        let types_known = decl.extends.is_none()
            || !decl.members.iter().any(|m| match m {
                // What it overrides names classes too.
                Member::Method(function) => {
                    let overridden = parent.as_ref().and_then(|p| p.methods.get(&function.name.name.to_ascii_lowercase()));
                    signature_later(function)
                        || overridden.and_then(|m| m.function()).is_some_and(|f| signature_later(&f.decl))
                }
                Member::Properties(group) => group.type_.as_ref().is_some_and(later),
                Member::Constants(group) => group.type_.as_ref().is_some_and(later),
                _ => false,
            });
        // `__toString` makes a class implement Stringable.
        let stringable = decl.members.iter().any(|m| {
            matches!(m, Member::Method(m) if m.name.name.eq_ignore_ascii_case(b"__tostring"))
        });
        types_known
            && hooks_known
            && parent_known
            && !stringable
            && decl.implements.is_empty()
            && self.find_class(&decl.full_name).is_none()
    }

    fn build_class(&self, decl: &ClassDecl, name: Str, file: &Str, strict: bool) -> Result<Rc<Class>> {
        let shown = String::from_utf8_lossy(&name).into_owned();
        let parent = match &decl.extends {
            Some(parent) => Some(self.require_class(&parent.resolved)?),
            None => None,
        };
        let mut interfaces = Vec::new();
        for interface in &decl.implements {
            let found = match self.autoload_class(&interface.resolved)? {
                Some(found) => found,
                None => {
                    return Err(self.error(format!(
                        "Interface \"{}\" not found",
                        String::from_utf8_lossy(&interface.resolved)
                    )));
                }
            };
            if !found.is_interface() {
                return Err(self.fatal(format!("{shown} cannot implement {} - it is not an interface", found.name_str())));
            }
            interfaces.push(found);
        }
        self.line.set(decl.span.line);
        if let Some(parent) = &parent {
            let word = match decl.kind {
                ClassKind::Interface => "Interface",
                _ => "Class",
            };
            if parent.is_final && !parent.is_enum() {
                return Err(self.compile_fatal(format!("{word} {shown} cannot extend final class {}", parent.name_str())));
            }
            if parent.kind != ClassKind::Class {
                return Err(self.compile_fatal(format!(
                    "{word} {shown} cannot extend {} {}",
                    parent.kind_word(),
                    parent.name_str()
                )));
            }
            if parent.is_readonly != decl.modifiers.is_readonly {
                let (child, other) =
                    if decl.modifiers.is_readonly { ("Readonly", "non-readonly") } else { ("Non-readonly", "readonly") };
                return Err(self.compile_fatal(format!(
                    "{child} class {shown} cannot extend {other} class {}",
                    parent.name_str()
                )));
            }
        }

        let id = self.reserve_class_id(name.clone(), file);
        let mut class = Class {
            id,
            name: name.clone(),
            kind: decl.kind,
            is_abstract: decl.modifiers.is_abstract,
            is_final: decl.modifiers.is_final || decl.kind == ClassKind::Enum,
            is_readonly: decl.modifiers.is_readonly,
            parent: parent.clone(),
            interfaces: Vec::new(),
            traits: Vec::new(),
            trait_aliases: Vec::new(),
            constants: IndexMap::new(),
            constants_evaluated: Default::default(),
            properties: IndexMap::new(),
            layout: Vec::new(),
            statics: RefCell::new(HashMap::new()),
            methods: IndexMap::new(),
            attributes: decl.attributes.clone(),
            file: file.clone(),
            start_line: decl.span.line,
            end_line: decl.span.end_line,
            doc_comment: decl.doc_comment.clone(),
            internal: file.as_slice() == crate::interp::PRELUDE_FILE,
            allow_dynamic: decl
                .attributes
                .iter()
                .any(|a| a.name.resolved.eq_ignore_ascii_case(b"AllowDynamicProperties"))
                || parent.as_ref().is_some_and(|p| p.allow_dynamic),
            enum_backing: decl.backing_type.as_ref().map(|t| {
                match &t.kind {
                    TypeKind::Named(n) if n.resolved.eq_ignore_ascii_case(b"string") => "string",
                    _ => "int",
                }
            }),
        };
        // While the class is being linked, the signature checks already
        // need to know what it descends from.
        let to_string = |m: &Member| matches!(m, Member::Method(f) if f.name.name.eq_ignore_ascii_case(b"__toString"));
        let stringable = match decl.members.iter().any(to_string) {
            true => self.find_class(b"Stringable").map(|stringable| stringable.id),
            false => None,
        };
        if let Some(placeholder) = Rc::get_mut(&mut self.classes.borrow_mut()[id]) {
            placeholder.parent = parent.clone();
            placeholder.is_final = class.is_final;
            placeholder.interfaces = interfaces.iter().flat_map(|i| i.interfaces.iter().copied().chain([i.id])).collect();
            placeholder.interfaces.extend(stringable);
        }
        if let Some(parent) = &parent {
            inherit_members(&mut class, parent);
            // A class that names no interfaces of its own has the parent's in
            // the opposite order (do_inherit_interfaces).
            if decl.implements.is_empty() {
                class.interfaces.reverse();
            }
        }
        self.declare_own_members(&mut class, decl, file, strict)?;
        // Before the traits' methods, as PHP lists them.
        if decl.kind == ClassKind::Enum {
            let generated: &[&str] = match class.enum_backing {
                Some(_) => &["cases", "from", "tryFrom"],
                None => &["cases"],
            };
            for method in generated {
                if class.methods.contains_key(method.to_ascii_lowercase().as_bytes()) {
                    return Err(self.compile_fatal(format!("Cannot redeclare {}::{method}()", class.name_str())));
                }
            }
            self.add_enum_methods(&mut class);
        }
        let uses: Vec<&TraitUse> = decl
            .members
            .iter()
            .filter_map(|member| match member {
                Member::TraitUse(trait_use) => Some(trait_use),
                _ => None,
            })
            .collect();
        self.use_traits(&mut class, &uses)?;
        if decl.kind == ClassKind::Enum {
            interfaces.push(self.require_class(b"UnitEnum")?);
            if class.enum_backing.is_some() {
                interfaces.push(self.require_class(b"BackedEnum")?);
            }
        }
        // A class with `__toString` is Stringable without saying so.
        if class.kind != ClassKind::Trait
            && class.methods.contains_key(b"__tostring".as_slice())
            && let Some(stringable) = self.find_class(b"Stringable")
            && stringable.id != id
            && !interfaces.iter().any(|i| i.id == stringable.id)
        {
            interfaces.push(stringable);
        }
        // An interface may be named once; the parent's may be named again.
        let inherited = parent.as_ref().map_or(&[][..], |p| &p.interfaces[..]);
        for (i, interface) in interfaces.iter().enumerate() {
            if !class.internal
                && interfaces[..i].iter().any(|seen| seen.id == interface.id)
                && !inherited.contains(&interface.id)
            {
                return Err(self.compile_fatal(format!(
                    "{} {shown} cannot implement previously implemented interface {}",
                    class.kind_title(),
                    interface.name_str()
                )));
            }
        }
        let order = match class.internal {
            true => internal_interface_order(&class.interfaces, &interfaces, stringable),
            false => interface_order(&class.interfaces, &interfaces),
        };
        for interface in interfaces {
            // Only the date classes have the state its methods need.
            if interface.name.as_slice() == b"DateTimeInterface"
                && !class.internal
                && decl.kind != ClassKind::Interface
                && !class.parent.as_ref().is_some_and(|p| p.interfaces.contains(&interface.id))
            {
                return Err(self.compile_fatal("DateTimeInterface can't be implemented by user classes"));
            }
            self.implement(&mut class, &interface)?;
        }
        class.interfaces = order;
        if !class.internal {
            self.verify_interfaces(&class)?;
            if class.is_enum() {
                self.verify_enum(&class)?;
            }
        }
        self.check_abstract_methods(&class)?;
        self.check_hook_variance(&class)?;
        self.line.set(decl.span.line);
        self.check_override_attributes(&class)?;
        let class = self.register_class(class);
        // Declared now, so no longer one that is only being declared.
        self.declaring.borrow_mut().retain(|(name, _)| *name != class.name.to_ascii_lowercase());
        self.resolve_variance(class.id)?;
        Ok(class)
    }

    /// The built-in interfaces that not every class may implement.
    fn verify_interfaces(&self, class: &Class) -> Result<()> {
        if class.is_interface() || class.kind == ClassKind::Trait {
            return Ok(());
        }
        let has = |name: &[u8]| self.find_class(name).is_some_and(|i| class.interfaces.contains(&i.id));
        let (kind, name) = (class.kind_title(), class.name_str());
        self.line.set(class.start_line);
        if has(b"Throwable") {
            let mut root = class.parent.clone();
            while let Some(next) = root.as_ref().and_then(|r| r.parent.clone()) {
                root = Some(next);
            }
            if !root.is_some_and(|r| r.internal && (r.name_str() == "Exception" || r.name_str() == "Error")) {
                let instead = if class.is_enum() { "" } else { ", extend Exception or Error instead" };
                return Err(self.compile_fatal(format!("{kind} {name} cannot implement interface Throwable{instead}")));
            }
        }
        if has(b"Iterator") && has(b"IteratorAggregate") {
            return Err(self.compile_fatal(format!(
                "Class {name} cannot implement both Iterator and IteratorAggregate at the same time"
            )));
        }
        if has(b"Traversable") && !has(b"Iterator") && !has(b"IteratorAggregate") && !class.is_abstract {
            // PHP refuses this from the interface's own hook, which has no
            // place in the script.
            *self.file.borrow_mut() = std::rc::Rc::new(b"Unknown".to_vec());
            self.line.set(0);
            return Err(self.compile_fatal(format!(
                "{kind} {name} must implement interface Traversable as part of either Iterator or IteratorAggregate"
            )));
        }
        if has(b"SessionHandlerInterface") {
            // What PHP 9.0 will ask of a save handler.
            for (method, shown, interface) in [
                (&b"create_sid"[..], "create_sid", &b"SessionIdInterface"[..]),
                (b"validateid", "validateId", b"SessionUpdateTimestampHandlerInterface"),
            ] {
                if class.method(method).is_none() && !has(interface) {
                    self.warning(format!(
                        "{kind} {name} implementing SessionHandlerInterface is missing the {shown}() method which will be required in PHP 9.0"
                    ))?;
                }
            }
        }
        if has(b"Serializable")
            && !class.is_abstract
            && (class.method(b"__serialize").is_none() || class.method(b"__unserialize").is_none())
        {
            self.deprecated(format!(
                "{name} implements the Serializable interface, which is deprecated. Implement __serialize() and __unserialize() instead (or in addition, if support for old PHP versions is necessary)"
            ))?;
        }
        for interface in ["UnitEnum", "BackedEnum"] {
            if !has(interface.as_bytes()) {
                continue;
            }
            if !class.is_enum() {
                return Err(self.compile_fatal(format!("Non-enum class {name} cannot implement interface {interface}")));
            }
            if interface == "BackedEnum" && class.enum_backing.is_none() {
                return Err(self.compile_fatal(format!("Non-backed enum {name} cannot implement interface {interface}")));
            }
        }
        Ok(())
    }

    /// What an enum may not have, whether written or taken from a trait.
    fn verify_enum(&self, class: &Class) -> Result<()> {
        let name = class.name_str();
        self.line.set(class.start_line);
        let value = class.enum_backing.is_some();
        if class.properties.keys().any(|p| p.as_slice() != b"name" && !(value && p.as_slice() == b"value")) {
            return Err(self.compile_fatal(format!("Enum {name} cannot include properties")));
        }
        const FORBIDDEN: [&str; 13] = [
            "__construct", "__destruct", "__clone", "__get", "__set", "__unset", "__isset", "__toString",
            "__serialize", "__unserialize", "__sleep", "__wakeup", "__set_state",
        ];
        for method in FORBIDDEN {
            if class.methods.contains_key(method.to_ascii_lowercase().as_bytes()) {
                return Err(self.compile_fatal(format!("Enum {name} cannot include magic method {method}")));
            }
        }
        if self.find_class(b"Serializable").is_some_and(|i| class.interfaces.contains(&i.id)) {
            return Err(self.compile_fatal(format!("Enum {name} cannot implement the Serializable interface")));
        }
        Ok(())
    }

    /// Takes the next class number, with an empty class in the table until
    /// the real one is linked.
    pub fn reserve_class_id(&self, name: Str, file: &Str) -> usize {
        let mut classes = self.classes.borrow_mut();
        let id = classes.len();
        classes.push(Rc::new(Class {
            id,
            name,
            kind: ClassKind::Class,
            is_abstract: false,
            is_final: false,
            is_readonly: false,
            parent: None,
            interfaces: Vec::new(),
            traits: Vec::new(),
            trait_aliases: Vec::new(),
            constants: IndexMap::new(),
            constants_evaluated: Default::default(),
            properties: IndexMap::new(),
            layout: Vec::new(),
            statics: RefCell::new(HashMap::new()),
            methods: IndexMap::new(),
            attributes: Vec::new(),
            file: file.clone(),
            start_line: 0,
            end_line: 0,
            doc_comment: None,
            internal: false,
            allow_dynamic: false,
            enum_backing: None,
        }));
        id
    }

    fn declare_own_members(&self, class: &mut Class, decl: &ClassDecl, file: &Str, strict: bool) -> Result<()> {
        let namespace = namespace_of(&decl.full_name);
        for member in &decl.members {
            match member {
                Member::Constants(group) => {
                    for constant in &group.constants {
                        self.line.set(constant.name.span.line);
                        let info = ClassConstantInfo {
                            name: Rc::new(constant.name.name.clone()),
                            state: RefCell::new(ConstantState::Pending(Rc::new(constant.value.clone()))),
                            referenced: std::cell::Cell::new(false),
                            visibility: group.modifiers.visibility.unwrap_or(Visibility::Public),
                            is_final: group.modifiers.is_final,
                            is_case: false,
                            class_id: class.id,
                            type_: group.type_.clone(),
                            attributes: group.attributes.clone(),
                            doc_comment: constant.doc_comment.clone(),
                        };
                        self.add_constant(class, info, true)?;
                    }
                }
                Member::EnumCase(case) => self.add_enum_case(class, case)?,
                Member::Properties(group) => {
                    for property in &group.properties {
                        self.line.set(property.name.span.line);
                        let info = self.property_info(class, group, property, file, strict, &namespace)?;
                        self.add_property(class, info)?;
                    }
                }
                Member::Method(method) => {
                    self.line.set(method.span.line);
                    self.add_method(class, method, file, strict, &namespace)?;
                }
                Member::TraitUse(_) => {}
            }
        }
        // Constructor parameters with modifiers declare properties.
        let constructor = decl.members.iter().find_map(|m| match m {
            Member::Method(f) if f.name.name.eq_ignore_ascii_case(b"__construct") => Some(f),
            _ => None,
        });
        if let Some(constructor) = constructor {
            for parameter in &constructor.parameters {
                if is_promoted(parameter) {
                    self.line.set(parameter.span.line);
                    let info = self.promoted_property(class, parameter, file, strict, &namespace);
                    self.add_property(class, info)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn add_constant(&self, class: &mut Class, info: ClassConstantInfo, own: bool) -> Result<()> {
        let key = info.name.to_vec();
        if let Some(existing) = class.constants.get(&key) {
            if existing.class_id == class.id && own {
                return Err(self.compile_fatal(format!(
                    "Cannot redefine class constant {}::{}",
                    class.name_str(),
                    String::from_utf8_lossy(&key)
                )));
            }
            if existing.class_id != class.id && info.class_id == class.id {
                self.line.set(class.start_line);
                self.check_constant_override(class, existing, &info)?;
            }
        }
        class.constants.insert(key, Rc::new(info));
        Ok(())
    }

    fn property_info(
        &self,
        class: &Class,
        group: &PropertyGroup,
        property: &Property,
        file: &Str,
        strict: bool,
        namespace: &Str,
    ) -> Result<PropertyInfo> {
        let mut info = blank_property(class, &property.name.name, group.modifiers);
        info.type_ = group.type_.clone();
        info.default = property.default.clone().map(Rc::new);
        info.attributes = group.attributes.clone();
        info.doc_comment = property.doc_comment.clone();
        if let Some(hooks) = &property.hooks {
            self.add_hooks(class, &mut info, hooks, file, strict, namespace);
        }
        Ok(info)
    }

    fn promoted_property(
        &self,
        class: &Class,
        parameter: &Parameter,
        file: &Str,
        strict: bool,
        namespace: &Str,
    ) -> PropertyInfo {
        let mut info = blank_property(class, &parameter.name.name, parameter.modifiers);
        info.type_ = parameter.type_.clone();
        info.attributes = parameter.attributes.clone();
        info.doc_comment = parameter.doc_comment.clone();
        // An untyped promoted property starts as null like any other.
        if let Some(hooks) = &parameter.hooks {
            self.add_hooks(class, &mut info, hooks, file, strict, namespace);
        }
        info
    }

    fn add_hooks(
        &self,
        class: &Class,
        info: &mut PropertyInfo,
        hooks: &[FunctionDecl],
        file: &Str,
        strict: bool,
        namespace: &Str,
    ) {
        let mut backed = false;
        for hook in hooks {
            let mut decl = hook.clone();
            let is_set = decl.name.name.eq_ignore_ascii_case(b"set");
            // A `get` hook must return what the property's type allows.
            if !is_set {
                decl.return_type = info.type_.clone();
            }
            if is_set && decl.parameters.is_empty() {
                decl.parameters.push(Parameter {
                    name: Identifier { name: b"value".to_vec(), span: decl.span },
                    type_: info.type_.clone(),
                    by_ref: false,
                    variadic: false,
                    default: None,
                    modifiers: Modifiers::default(),
                    hooks: None,
                    attributes: Vec::new(),
                    doc_comment: None,
                    span: decl.span,
                });
            }
            // `get => expr;` returns the expression and `set => expr;` stores it:
            // make it a `return`.
            if decl.arrow_body {
                backed |= is_set;
                if let Some(body) = &mut decl.body
                    && let Some(Stmt { kind: StmtKind::Expression(expr), .. }) = body.first()
                {
                    let expr = expr.clone();
                    body[0].kind = StmtKind::Return(Some(expr));
                }
            }
            if let Some(body) = &decl.body {
                backed |= crate::compile::uses_property(body, &info.name);
            }
            let mut name = b"$".to_vec();
            name.extend_from_slice(&info.name);
            name.extend_from_slice(b"::");
            name.extend_from_slice(&decl.name.name.to_ascii_lowercase());
            let function = Rc::new(Function {
                name: Rc::new(name),
                decl: Rc::new(decl),
                file: file.clone(),
                strict,
                namespace: namespace.clone(),
                trait_name: None,
                class: Some(class.id),
                statics: Rc::default(),
            });
            if is_set {
                info.set_hook = Some(function);
            } else {
                info.get_hook = Some(function);
            }
        }
        info.is_virtual = !backed && info.default.is_none() && info.has_hooks();
    }

    /// Whether a redeclared property is virtual is only known with the
    /// parent's: its storage is kept (zend_inheritance.c).
    fn check_inherited_backing(&self, class: &Class, parent: &PropertyInfo, child: &PropertyInfo) -> Result<()> {
        let uses_value = [&child.get_hook, &child.set_hook].into_iter().flatten().any(|hook| {
            let decl = &hook.decl;
            (decl.arrow_body && decl.name.name.eq_ignore_ascii_case(b"set"))
                || decl.body.as_ref().is_some_and(|body| crate::compile::uses_property(body, &child.name))
        });
        if !child.has_hooks() || uses_value || class.internal {
            return Ok(());
        }
        let shown = format!("{}::{}", class.name_str(), String::from_utf8_lossy(&child.name));
        if parent.is_virtual && child.default.is_some() {
            let shown = shown.replace("::", "::$");
            return Err(self.compile_fatal(format!("Cannot specify default value for virtual hooked property {shown}")));
        }
        let get_by_ref = child.get_hook.as_ref().is_some_and(|hook| hook.decl.returns_ref);
        if get_by_ref && !parent.is_virtual && (child.set_hook.is_some() || parent.set_hook.is_some()) {
            return Err(self.compile_fatal(format!(
                "Get hook of backed property {shown} with set hook may not return by reference"
            )));
        }
        Ok(())
    }

    fn add_property(&self, class: &mut Class, mut info: PropertyInfo) -> Result<()> {
        let key = info.name.to_vec();
        // Read from the reader, not stored (xmlreader's property handlers).
        if class.internal && class.name.as_slice() == b"XMLReader" {
            info.is_virtual = true;
        }
        // The built-in classes, written in PHP here, are not bound by this.
        if info.is_virtual
            && !class.internal
            && info.set_visibility != info.visibility
            && (info.get_hook.is_none() || info.set_hook.is_none())
        {
            let kind = if info.get_hook.is_none() { "set-only" } else { "get-only" };
            // PHP finds this when it links a class with a parent.
            if class.parent.is_some() {
                self.line.set(class.start_line);
            }
            return Err(self.compile_fatal(format!(
                "{kind} virtual property {}::${} must not specify asymmetric visibility",
                class.name_str(),
                String::from_utf8_lossy(&key)
            )));
        }
        if let Some(existing) = class.properties.get(&key).cloned() {
            if existing.class_id == class.id {
                return Err(self.compile_fatal(format!(
                    "Cannot redeclare {}::${}",
                    class.name_str(),
                    String::from_utf8_lossy(&key)
                )));
            }
            if existing.visibility != Visibility::Private {
                // What does not fit the parent is reported at the class.
                self.line.set(class.start_line);
                self.check_inherited_backing(class, &existing, &info)?;
                info = self.inherit_property(class, &existing, &info)?;
                // The redeclared property keeps its place.
                if let Some(at) = class.layout.iter().position(|p| p.key == existing.key) {
                    if info.is_static {
                        class.layout.remove(at);
                    } else {
                        class.layout[at] = Rc::new(info.clone());
                    }
                    class.statics.borrow_mut().remove(&key);
                    class.properties.insert(key, Rc::new(info));
                    return Ok(());
                }
            }
        }
        class.statics.borrow_mut().remove(&key);
        if info.is_static {
            let default = match &info.default {
                // Evaluated when first used.
                Some(_) => None,
                None => Some(if info.type_.is_some() { Value::Uninit } else { Value::Null }),
            };
            if let Some(value) = default {
                class.statics.borrow_mut().insert(key.clone(), value.cell());
            }
        }
        info.is_readonly |= class.is_readonly && !info.is_static;
        let info = Rc::new(info);
        if !info.is_static {
            class.layout.push(info.clone());
        }
        class.properties.insert(key, info);
        Ok(())
    }

    fn add_method(
        &self,
        class: &mut Class,
        decl: &Rc<FunctionDecl>,
        file: &Str,
        strict: bool,
        namespace: &Str,
    ) -> Result<()> {
        let lower = decl.name.name.to_ascii_lowercase();
        let shown = String::from_utf8_lossy(&decl.name.name).into_owned();
        if class.methods.get(&lower).is_some_and(|m| m.class_id == class.id) {
            return Err(self.compile_fatal(format!("Cannot redeclare {}::{shown}()", class.name_str())));
        }
        let function = Rc::new(Function {
            name: Rc::new(decl.name.name.clone()),
            decl: decl.clone(),
            file: file.clone(),
            strict,
            namespace: namespace.clone(),
            trait_name: None,
            class: Some(class.id),
            statics: Rc::default(),
        });
        let is_abstract = decl.modifiers.is_abstract || class.is_interface() || decl.body.is_none();
        // Built-in classes written in PHP take some methods from Rust.
        let native = if class.internal {
            self.native_methods.get(format!("{}::{shown}", class.name_str()).as_str()).cloned()
        } else {
            None
        };
        let native = native.map(|builtin| match builtin.from_declaration {
            true => Rc::new(self.signed_as(&builtin, decl)),
            false => {
                let mut signed = Builtin::clone(&with_defaults(&builtin, decl));
                if signed.return_type.is_empty()
                    && let Some(declared) = &decl.return_type
                {
                    signed.return_type = self.type_display(declared, None);
                }
                Rc::new(signed)
            }
        });
        let (body, declared) = match native {
            Some(builtin) => (MethodBody::Native(builtin), Some(function)),
            None if is_abstract => (MethodBody::Abstract(function), None),
            None => (MethodBody::Code(function), None),
        };
        let method = Method {
            name: Rc::new(decl.name.name.clone()),
            body,
            visibility: decl.modifiers.visibility.unwrap_or(Visibility::Public),
            is_static: decl.modifiers.is_static,
            is_final: decl.modifiers.is_final,
            class_id: class.id,
            declared,
        };
        if let Some(existing) = class.methods.get(&lower).cloned() {
            self.check_override(class, &existing, &method)?;
        }
        class.methods.insert(lower, Rc::new(method));
        Ok(())
    }

    /// `builtin` with the parameters and return type of `decl`.
    fn signed_as(&self, builtin: &Builtin, decl: &FunctionDecl) -> Builtin {
        let mut params: Vec<Param> = decl
            .parameters
            .iter()
            .map(|p| Param {
                name: String::from_utf8_lossy(&p.name.name).into_owned(),
                type_text: p.type_.as_ref().map_or_else(String::new, |t| self.type_display(t, None)),
                type_: p.type_.clone(),
                by_ref: p.by_ref,
                variadic: p.variadic,
                default: p.default.as_ref().map_or_else(String::new, |d| export(d)),
                resource: None,
            })
            .collect();
        params.iter_mut().for_each(crate::builtin::take_as_given);
        let required = decl.parameters.iter().take_while(|p| p.default.is_none() && !p.variadic).count();
        Builtin {
            deprecated: builtin.deprecated.clone(),
            name: builtin.name.clone(),
            code: builtin.code,
            params,
            required,
            return_type: decl.return_type.as_ref().map_or_else(String::new, |t| self.type_display(t, None)),
            from_declaration: false,
            secret: secret_of(decl),
        }
    }

    /// Constants and abstract methods of an interface join the class. Its
    /// own tables hold what it inherits, so the interfaces it extends add
    /// only their names.
    fn implement(&self, class: &mut Class, interface: &Rc<Class>) -> Result<()> {
        if class.interfaces.contains(&interface.id) {
            return Ok(());
        }
        for (name, constant) in &interface.constants {
            match class.constants.get(name) {
                None => {
                    let copy = copy_constant(constant);
                    class.constants.insert(name.clone(), Rc::new(copy));
                }
                Some(existing) if existing.class_id != constant.class_id => {
                    let (held, offered) = (self.class(existing.class_id), self.class(constant.class_id));
                    // Of two constants one of which overrides the other, the
                    // overriding one counts.
                    if existing.class_id != class.id && offered.is_a(held.id) {
                        class.constants.insert(name.clone(), Rc::new(copy_constant(constant)));
                        continue;
                    }
                    if existing.class_id != class.id && held.is_a(offered.id) {
                        continue;
                    }
                    if existing.class_id != class.id {
                        return Err(self.compile_fatal(format!(
                            "{} {} inherits both {}::{name} and {}::{name}, which is ambiguous",
                            class.kind_title(),
                            class.name_str(),
                            self.class(existing.class_id).name_str(),
                            self.class(constant.class_id).name_str(),
                            name = String::from_utf8_lossy(name)
                        )));
                    }
                    self.line.set(class.start_line);
                    self.check_constant_override(class, constant, &existing.clone())?;
                }
                Some(_) => {}
            }
        }
        for &parent in &interface.interfaces {
            if !class.interfaces.contains(&parent) {
                class.interfaces.push(parent);
            }
        }
        class.interfaces.push(interface.id);
        for (name, method) in &interface.methods {
            match class.methods.get(name).cloned() {
                Some(own) => self.check_override(class, method, &own)?,
                None => {
                    class.methods.insert(name.clone(), method.clone());
                }
            }
        }
        for (name, property) in &interface.properties {
            match class.properties.get(name).cloned() {
                None => {
                    class.properties.insert(name.clone(), property.clone());
                }
                Some(own) if !Rc::ptr_eq(&own, property) => {
                    self.line.set(class.start_line);
                    let merged = Rc::new(self.inherit_property(class, property, &own)?);
                    if let Some(at) = class.layout.iter().position(|p| p.key == own.key) {
                        class.layout[at] = merged.clone();
                    }
                    class.properties.insert(name.clone(), merged);
                }
                Some(_) => {}
            }
        }
        Ok(())
    }
}

fn is_promoted(parameter: &Parameter) -> bool {
    parameter.modifiers.visibility.is_some()
        || parameter.modifiers.set_visibility.is_some()
        || parameter.modifiers.is_readonly
        || parameter.modifiers.is_final
        || parameter.hooks.is_some()
}

fn blank_property(class: &Class, name: &[u8], modifiers: Modifiers) -> PropertyInfo {
    let visibility = modifiers.visibility.unwrap_or(Visibility::Public);
    // A readonly property may only be written from inside the class unless
    // said otherwise.
    let set_visibility = modifiers.set_visibility.unwrap_or(
        if (modifiers.is_readonly || class.is_readonly) && visibility == Visibility::Public {
            Visibility::Protected
        } else {
            visibility
        },
    );
    let key = match visibility {
        Visibility::Public => mangle(name, None),
        Visibility::Protected => mangle(name, Some(b"*")),
        Visibility::Private => mangle(name, Some(&class.name)),
    };
    PropertyInfo {
        name: Rc::new(name.to_vec()),
        key: Rc::new(key),
        class_id: class.id,
        visibility,
        set_visibility,
        is_static: modifiers.is_static,
        is_readonly: modifiers.is_readonly,
        // `private(set)` on a property others can read makes it final.
        is_final: modifiers.is_final || (set_visibility == Visibility::Private && visibility != Visibility::Private),
        is_abstract: modifiers.is_abstract,
        type_: None,
        default: None,
        get_hook: None,
        set_hook: None,
        is_virtual: false,
        attributes: Vec::new(),
        doc_comment: None,
    }
}

pub(super) fn copy_constant(constant: &ClassConstantInfo) -> ClassConstantInfo {
    let state = match &*constant.state.borrow() {
        ConstantState::Pending(e) => ConstantState::Pending(e.clone()),
        ConstantState::Evaluating => ConstantState::Evaluating,
        ConstantState::Done(v) => ConstantState::Done(v.clone()),
    };
    ClassConstantInfo {
        name: constant.name.clone(),
        state: RefCell::new(state),
        referenced: std::cell::Cell::new(false),
        visibility: constant.visibility,
        is_final: constant.is_final,
        is_case: constant.is_case,
        class_id: constant.class_id,
        type_: constant.type_.clone(),
        attributes: constant.attributes.clone(),
        doc_comment: constant.doc_comment.clone(),
    }
}

/// A child starts with everything its parent has.
fn inherit_members(class: &mut Class, parent: &Class) {
    class.interfaces = parent.interfaces.clone();
    class.enum_backing = parent.enum_backing;
    // Inherited constants are shared, so each is evaluated once.
    class.constants = parent
        .constants
        .iter()
        .filter(|(_, c)| c.visibility != Visibility::Private)
        .map(|(n, c)| (n.clone(), c.clone()))
        .collect();
    class.properties = parent.properties.clone();
    class.layout = parent.layout.clone();
    // A static property is shared with the parent until redeclared.
    *class.statics.borrow_mut() = parent.statics.borrow().clone();
    class.methods = parent.methods.clone();
}

/// The order PHP lists a class's interfaces in: the parent's, the ones named,
/// then what those extend, each one's list back to front
/// (`zend_do_implement_interfaces` and `zend_do_inherit_interfaces`).
fn interface_order(inherited: &[usize], named: &[Rc<Class>]) -> Vec<usize> {
    let mut order = inherited.to_vec();
    let mut new = Vec::new();
    for interface in named {
        if !order.contains(&interface.id) {
            order.push(interface.id);
            new.push(interface);
        }
    }
    for interface in new {
        for &id in interface.interfaces.iter().rev() {
            if !order.contains(&id) {
                order.push(id);
            }
        }
    }
    order
}

/// The order for a built-in class: each interface named, followed by those it
/// extends (`zend_do_implement_interface`). A class with a `__toString` of
/// its own is `Stringable` before all else.
fn internal_interface_order(inherited: &[usize], named: &[Rc<Class>], stringable: Option<usize>) -> Vec<usize> {
    let mut order: Vec<usize> = stringable.into_iter().collect();
    order.extend(inherited.iter().filter(|&&id| Some(id) != stringable));
    for interface in named {
        for &id in [interface.id].iter().chain(interface.interfaces.iter().rev()) {
            if !order.contains(&id) {
                order.push(id);
            }
        }
    }
    order
}

/// A method from Rust takes the defaults of the declaration it stands in for,
/// for arguments that named ones skip and for reflection.
fn with_defaults(builtin: &Rc<Builtin>, decl: &FunctionDecl) -> Rc<Builtin> {
    let mut signed = Builtin::clone(builtin);
    signed.secret = secret_of(decl);
    for (param, declared) in signed.params.iter_mut().zip(&decl.parameters) {
        if let Some(default) = &declared.default
            && param.default.is_empty()
            && param.name.as_bytes() == &declared.name.name[..]
        {
            param.default = export(default);
        }
    }
    Rc::new(signed)
}

/// The parameters of `decl` marked `#[\SensitiveParameter]`, as
/// `Builtin::secret`.
fn secret_of(decl: &FunctionDecl) -> u32 {
    let marked = decl.parameters.iter().take(32).enumerate();
    let marked = marked.filter(|(_, p)| has_attribute(&p.attributes, "SensitiveParameter"));
    marked.fold(0, |all, (at, _)| all | 1 << at)
}

/// The names written in a type.
pub(super) fn class_names(type_: &Type) -> Vec<&[u8]> {
    match &type_.kind {
        TypeKind::Union(members) | TypeKind::Intersection(members) => members.iter().flat_map(class_names).collect(),
        TypeKind::Nullable(inner) => class_names(inner),
        TypeKind::Named(name) => vec![&name.resolved],
        _ => Vec::new(),
    }
}
