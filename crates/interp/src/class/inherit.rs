//! The rules a child class must follow when it overrides a method or a
//! property, and implementing what is abstract.
//!
//! Follows `Zend/zend_inheritance.c` of php-src 8.6, The PHP Group and
//! Contributors; BSD-3-Clause, see THIRD_PARTY_NOTICES.md.

use super::{Class, ClassConstantInfo, Method, MethodBody, PropertyInfo};
use crate::builtin;
use crate::call::{visibility_word, Function};
use crate::control::{Result, Unwind};
use crate::errors::{E_COMPILE_ERROR, E_DEPRECATED};
use crate::interp::Interp;
use blitz_syntax::ast::*;
use std::cell::Cell;
use std::rc::Rc;

/// An override that could not be judged while its class was being linked.
pub struct Obligation {
    class: usize,
    parent: Method,
    child: Method,
    /// Left to the declaration it waits for.
    parked: Cell<bool>,
}

fn rank(visibility: Visibility) -> u8 {
    match visibility {
        Visibility::Public => 2,
        Visibility::Protected => 1,
        Visibility::Private => 0,
    }
}

impl Interp {
    pub(super) fn check_override(&self, class: &Class, parent: &Method, child: &Method) -> Result<()> {
        // A private method is not overridden, unless it was declared final.
        if parent.visibility == Visibility::Private && !parent.is_abstract() {
            if parent.is_final && child.name.eq_ignore_ascii_case(b"__construct") {
                return Err(self.override_error(parent, child, "Cannot override final method"));
            }
            return Ok(());
        }
        if parent.is_final {
            return Err(self.override_error(parent, child, "Cannot override final method"));
        }
        // Constructors need not match, except ones an interface or an
        // abstract declaration prescribes.
        if child.name.eq_ignore_ascii_case(b"__construct") && !parent.is_abstract() {
            // What an abstract ancestor or an interface prescribed still holds.
            let constructor = |id: usize| self.class(id).methods.get(b"__construct".as_slice()).cloned();
            let mut above = self.class(parent.class_id).parent.clone();
            let mut prescribed = None;
            while let Some(ancestor) = above {
                prescribed = prescribed.or_else(|| constructor(ancestor.id).filter(|m| m.is_abstract()));
                above = ancestor.parent.clone();
            }
            let interfaces = self.class(parent.class_id).interfaces.clone();
            let prescribed = prescribed.or_else(|| interfaces.into_iter().find_map(constructor));
            return match prescribed {
                Some(prototype) => self.check_override(class, &prototype, child),
                None => Ok(()),
            };
        }
        let owner = self.class(parent.class_id);
        let name = String::from_utf8_lossy(&child.name);
        let written_in = self.class_name_of(class, child.class_id);
        if parent.is_static != child.is_static {
            let (from, to) = if parent.is_static { ("static", "non static") } else { ("non static", "static") };
            return Err(self.method_fatal(child, format!(
                "Cannot make {from} method {}::{name}() {to} in class {written_in}",
                owner.name_str()
            )));
        }
        if child.is_abstract() && !parent.is_abstract() {
            return Err(self.method_fatal(child, format!(
                "Cannot make non abstract method {}::{name}() abstract in class {written_in}",
                owner.name_str()
            )));
        }
        if rank(child.visibility) < rank(parent.visibility) {
            let weaker = if parent.visibility == Visibility::Public { "" } else { " or weaker" };
            return Err(self.method_fatal(child, format!(
                "Access level to {written_in}::{name}() must be {} (as in class {}){weaker}",
                visibility_word(parent.visibility),
                owner.name_str()
            )));
        }
        // What a built-in class declares over another is not judged.
        let (Some(parent_function), Some(child_function)) = (parent.declaration(), child.declaration()) else {
            return Ok(());
        };
        if class.internal {
            return Ok(());
        }
        // `__toString` gets its `: string` from PHP when none is written.
        let implicit_return = child.name.eq_ignore_ascii_case(b"__tostring") && child_function.decl.return_type.is_none();
        let holds = |this: &Self| this.compatible(parent_function, child_function);
        if !implicit_return && !holds(self) {
            // A judgement that needs a class not declared yet waits until the
            // class being linked can be named, then loads it (the delayed
            // variance obligations of zend_inheritance.c).
            if self.declaring.borrow().last().is_some_and(|(name, _)| *name == class.name.to_ascii_lowercase())
                && (self.names_unknown_type(parent_function) || self.names_unknown_type(child_function))
            {
                let obligation =
                    Obligation { class: class.id, parent: parent.clone(), child: child.clone(), parked: Cell::new(false) };
                self.variance.borrow_mut().push(Rc::new(obligation));
                return Ok(());
            }
            // A class that fails to load leaves the signatures incompatible.
            match self.load_types(class, child_function).and_then(|()| self.load_types(class, parent_function)) {
                Err(Unwind::Throw(_)) | Ok(()) => {}
                Err(unwind) => return Err(unwind),
            }
            if holds(self) {
                return Ok(());
            }
            let ours = self.signature(&self.class(child.class_id), child, child_function);
            let theirs = self.signature(&owner, parent, parent_function);
            // A class that is not there leaves the question open.
            let message = match self.unanswered(parent_function, child_function) {
                Some(missing) => format!(
                    "Could not check compatibility between {ours} and {theirs}, because class {missing} is not available"
                ),
                None => format!("Declaration of {ours} must be compatible with {theirs}"),
            };
            // A tentative return type is only warned about when nothing but
            // the return type is wrong (INHERITANCE_WARNING).
            if self.has_tentative_return(&owner, &parent.name)
                && self.parameters_compatible(parent_function, child_function)
                && (child_function.decl.return_type.is_none()
                    || self.unanswered(parent_function, child_function).is_none())
            {
                let attributes = &child_function.decl.attributes;
                if !attributes.iter().any(|a| a.name.resolved.eq_ignore_ascii_case(b"ReturnTypeWillChange")) {
                    self.line.set(child_function.decl.span.line);
                    let message = format!(
                        "Return type of {ours} should either be compatible with {theirs}, or the #[\\ReturnTypeWillChange] attribute should be used to temporarily suppress the notice"
                    );
                    self.delay_diagnostic(E_DEPRECATED, message.as_bytes());
                }
                return Ok(());
            }
            // PHP names the line of the method that does not fit.
            let line = child_function.decl.span.line;
            self.report_fatal_at(E_COMPILE_ERROR, message.as_bytes(), child_function.file.clone(), line);
            return Err(Unwind::Exit);
        }
        Ok(())
    }

    /// Judges what was left open while `class` was linked, now that it is
    /// declared, and what other classes left to it. What waits for a class
    /// whose declaration is still under way is left to that one.
    ///
    /// What is open on an ancestor is judged first, also while it is being
    /// judged already (a dependency obligation). An obligation stays listed
    /// until it has held.
    pub(super) fn resolve_variance(&self, class: usize) -> Result<()> {
        let this = self.class(class);
        let ancestors = this.parent.as_ref().map(|p| p.id).into_iter().chain(this.interfaces.iter().copied());
        for ancestor in ancestors {
            if self.variance.borrow().iter().any(|o| o.class == ancestor && !o.parked.get()) {
                self.resolve_variance(ancestor)?;
            }
        }
        loop {
            let open = self.variance.borrow();
            let found = open.iter().find(|o| (o.class == class || o.parked.get()) && !self.waits(o));
            let Some(obligation) = found.cloned() else {
                // What is left of this class waits.
                open.iter().filter(|o| o.class == class).for_each(|o| o.parked.set(true));
                return Ok(());
            };
            drop(open);
            self.check_override(&self.class(obligation.class), &obligation.parent, &obligation.child)?;
            self.variance.borrow_mut().retain(|o| !Rc::ptr_eq(o, &obligation));
        }
    }

    fn waits(&self, obligation: &Obligation) -> bool {
        let functions = [obligation.parent.declaration(), obligation.child.declaration()];
        let declaring = self.declaring.borrow();
        functions.into_iter().flatten().any(|function| {
            let decl = &function.decl;
            let mut types = decl.parameters.iter().filter_map(|p| p.type_.as_ref()).chain(&decl.return_type);
            types.any(|type_| {
                declaring.iter().any(|(name, parent)| {
                    // One whose parent is not there yet cannot be told apart
                    // from one that has nothing to do with the type.
                    parent.as_ref().is_none_or(|parent| self.find_class(parent).is_some())
                        && self.is_unknown_class(name)
                        && super::declare::class_names(type_).iter().any(|used| used.eq_ignore_ascii_case(name))
                })
            })
        })
    }

    fn names_unknown_type(&self, function: &Function) -> bool {
        let decl = &function.decl;
        let mut types = decl.parameters.iter().filter_map(|p| p.type_.as_ref()).chain(&decl.return_type);
        types.any(|type_| self.names_unknown_class(type_))
    }

    /// A compile error at the line of the method that does not fit.
    fn method_fatal(&self, child: &Method, message: String) -> Unwind {
        let Some(function) = child.function() else { return self.compile_fatal(message) };
        self.report_fatal_at(E_COMPILE_ERROR, message.as_bytes(), function.file.clone(), function.decl.span.line);
        Unwind::Exit
    }

    /// What becomes of a throwable that ends the declaration of `name`. A
    /// class that other signatures wait for cannot be given up again.
    pub(super) fn abandon_class(&self, name: &str, unwind: Unwind) -> Unwind {
        let Unwind::Throw(exception) = &unwind else { return unwind };
        let waited_for = self.variance.borrow().iter().any(|obligation| {
            let functions = [obligation.parent.declaration(), obligation.child.declaration()];
            functions.into_iter().flatten().any(|function| {
                let decl = &function.decl;
                let mut types = decl.parameters.iter().filter_map(|p| p.type_.as_ref()).chain(&decl.return_type);
                types.any(|type_| {
                    super::declare::class_names(type_).iter().any(|used| used.eq_ignore_ascii_case(name.as_bytes()))
                })
            })
        });
        if !waited_for {
            return unwind;
        }
        match self.throwable_to_string(exception) {
            Ok(text) => self.fatal(format!(
                "During inheritance of {name} with variance dependencies: Uncaught {}",
                String::from_utf8_lossy(&text)
            )),
            Err(unwind) => unwind,
        }
    }

    /// The name of the class `id`, which may be the one being linked and so
    /// not registered yet.
    fn class_name_of(&self, linking: &Class, id: usize) -> String {
        if id == linking.id { linking.name_str() } else { self.class(id).name_str() }
    }

    fn override_error(&self, parent: &Method, child: &Method, what: &str) -> crate::control::Unwind {
        self.compile_fatal(format!(
            "{what} {}::{}()",
            self.class(parent.class_id).name_str(),
            String::from_utf8_lossy(&child.name)
        ))
    }

    /// Whether PHP's stubs mark the return type of `class`'s method as
    /// tentative.
    pub(crate) fn has_tentative_return(&self, class: &Class, method: &[u8]) -> bool {
        let above = class.parent.as_ref().map(|p| p.id).into_iter().chain(class.interfaces.iter().copied());
        class.internal
            && (builtin::is_tentative(&class.name, method)
                || above.into_iter().any(|id| self.has_tentative_return(&self.class(id), method)))
    }

    /// Whether a child signature accepts every call the parent's accepts, and
    /// returns nothing the parent's does not.
    fn compatible(&self, parent: &Function, child: &Function) -> bool {
        self.parameters_compatible(parent, child)
            && parent.decl.return_type.as_ref().is_none_or(|wanted| {
                child
                    .decl
                    .return_type
                    .as_ref()
                    .is_some_and(|given| self.is_subtype(given, child.class, wanted, parent.class))
            })
    }

    /// The part of the judgement that is about parameters and references.
    fn parameters_compatible(&self, parent: &Function, child: &Function) -> bool {
        let (p, c) = (&parent.decl, &child.decl);
        let required = |f: &FunctionDecl| {
            f.parameters.iter().rposition(|p| p.default.is_none() && !p.variadic).map_or(0, |i| i + 1)
        };
        if required(c) > required(p) || (p.returns_ref && !c.returns_ref) {
            return false;
        }
        let child_variadic = c.parameters.iter().find(|p| p.variadic);
        if p.parameters.iter().any(|p| p.variadic) && child_variadic.is_none() {
            return false;
        }
        for (index, wanted) in p.parameters.iter().enumerate() {
            let Some(given) = c.parameters.get(index).or(child_variadic) else {
                return false;
            };
            if given.by_ref != wanted.by_ref {
                return false;
            }
            if let Some(given_type) = &effective_type(given) {
                match &effective_type(wanted) {
                    Some(wanted_type) => {
                        if !self.is_subtype(wanted_type, parent.class, given_type, child.class) {
                            return false;
                        }
                    }
                    None => {
                        if !is_mixed(given_type) {
                            return false;
                        }
                    }
                }
            }
        }
        true
    }

    /// Whether every value of `sub` is a value of `sup`, as far as the
    /// declared classes tell.
    fn is_subtype(&self, sub: &Type, sub_class: Option<usize>, sup: &Type, sup_class: Option<usize>) -> bool {
        if is_mixed(sup) {
            return !matches!(&sub.kind, TypeKind::Named(n) if n.resolved.eq_ignore_ascii_case(b"void"));
        }
        let parts = |t: &Type| -> Vec<Type> {
            let named = |word: &[u8]| {
                let name = Name {
                    written: word.to_vec(),
                    kind: NameKind::Unqualified,
                    resolved: word.to_vec(),
                    fallback: None,
                    span: t.span,
                };
                Type { kind: TypeKind::Named(name), span: t.span }
            };
            match &t.kind {
                TypeKind::Named(n) if n.resolved.eq_ignore_ascii_case(b"iterable") => {
                    vec![Type { kind: TypeKind::Array, span: t.span }, named(b"Traversable")]
                }
                TypeKind::Union(members) => members.clone(),
                TypeKind::Nullable(inner) => vec![(**inner).clone(), named(b"null")],
                _ => vec![t.clone()],
            }
        };
        // `iterable` stands for two types also as one member of a union.
        let members = |t: &Type| -> Vec<Type> { parts(t).iter().flat_map(&parts).collect() };
        let supers = members(sup);
        members(sub).iter().all(|sub| {
            if let TypeKind::Named(n) = &sub.kind
                && n.resolved.eq_ignore_ascii_case(b"never")
            {
                return true;
            }
            supers.iter().any(|sup| self.single_subtype(sub, sub_class, sup, sup_class))
        })
    }

    fn single_subtype(&self, sub: &Type, sub_class: Option<usize>, sup: &Type, sup_class: Option<usize>) -> bool {
        match (&sub.kind, &sup.kind) {
            (TypeKind::Intersection(parts), TypeKind::Intersection(wanted)) => wanted
                .iter()
                .all(|w| parts.iter().any(|p| self.single_subtype(p, sub_class, w, sup_class))),
            (TypeKind::Intersection(parts), _) => {
                parts.iter().any(|p| self.single_subtype(p, sub_class, sup, sup_class))
            }
            (_, TypeKind::Intersection(wanted)) => {
                wanted.iter().all(|w| self.single_subtype(sub, sub_class, w, sup_class))
            }
            (TypeKind::Named(n), TypeKind::Callable) => n.resolved.eq_ignore_ascii_case(b"closure"),
            (TypeKind::Array, TypeKind::Array)
            | (TypeKind::Callable, TypeKind::Callable)
            | (TypeKind::Static, TypeKind::Static) => true,
            (TypeKind::Array, TypeKind::Named(n)) => n.resolved.eq_ignore_ascii_case(b"iterable"),
            (TypeKind::Static, TypeKind::Named(n)) => {
                n.resolved.eq_ignore_ascii_case(b"object")
                    || n.resolved.eq_ignore_ascii_case(b"self")
                    || sub_class.is_some_and(|c| self.declaring_is_a(c, &n.resolved))
            }
            // In a final class `static` can only be the class itself.
            (TypeKind::Named(n), TypeKind::Static) => sub_class.is_some_and(|c| {
                let class = self.class(c);
                class.is_final
                    && (n.resolved.eq_ignore_ascii_case(b"self") || n.resolved.eq_ignore_ascii_case(&class.name))
            }),
            (TypeKind::Named(a), TypeKind::Named(b)) => {
                let resolve = |name: &Name, class: Option<usize>| -> Vec<u8> {
                    let lower = name.resolved.to_ascii_lowercase();
                    match (lower.as_slice(), class) {
                        (b"self", Some(c)) => self.class(c).lower_name(),
                        (b"parent", Some(c)) => {
                            self.class(c).parent.as_ref().map_or(lower, |p| p.lower_name())
                        }
                        _ => lower,
                    }
                };
                let a = resolve(a, sub_class);
                let b = resolve(b, sup_class);
                if a == b {
                    return true;
                }
                // Two names of one class: `class_alias`.
                if let (Some(a), Some(b)) = (self.find_class(&a), self.find_class(&b))
                    && a.id == b.id
                {
                    return true;
                }
                match b.as_slice() {
                    b"bool" => matches!(a.as_slice(), b"true" | b"false"),
                    // A name must be a class to be an object.
                    b"object" => {
                        !is_builtin_type(&a) && (!self.is_unknown_class(&a) || self.is_being_declared(&a))
                    }
                    b"iterable" => a == b"traversable" || self.extends_name(&a, b"traversable"),
                    // The class being declared is not found by name yet.
                    _ => {
                        let mut classes = [sub_class, sup_class].into_iter().flatten();
                        match classes.find(|&c| self.class(c).lower_name() == a) {
                            Some(c) => self.declaring_is_a(c, &b),
                            None => self.extends_name(&a, &b),
                        }
                    }
                }
            }
            _ => false,
        }
    }

    /// Autoloads the classes a signature names, for the class being linked.
    fn load_types(&self, linking: &Class, function: &Function) -> Result<()> {
        let decl = &function.decl;
        let types = decl.parameters.iter().filter_map(|p| p.type_.as_ref()).chain(&decl.return_type);
        for type_ in types {
            self.load_type(linking, type_)?;
        }
        Ok(())
    }

    fn load_type(&self, linking: &Class, type_: &Type) -> Result<()> {
        match &type_.kind {
            TypeKind::Union(members) | TypeKind::Intersection(members) => {
                for member in members {
                    self.load_type(linking, member)?;
                }
            }
            TypeKind::Nullable(inner) => self.load_type(linking, inner)?,
            TypeKind::Named(name)
                if self.is_unknown_class(&name.resolved) && !self.is_being_declared(&name.resolved) =>
            {
                // What the autoloader throws cannot be caught here
                // (load_delayed_classes).
                if let Err(unwind) = self.autoload_class(&name.resolved) {
                    let Unwind::Throw(exception) = unwind else { return Err(unwind) };
                    let text = self.throwable_to_string(&exception)?;
                    return Err(self.fatal(format!(
                        "During inheritance of {}, while autoloading {}: Uncaught {}",
                        linking.name_str(),
                        String::from_utf8_lossy(&name.resolved),
                        String::from_utf8_lossy(&text)
                    )));
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn is_being_declared(&self, name: &[u8]) -> bool {
        self.declaring.borrow().iter().any(|(declaring, _)| name.eq_ignore_ascii_case(declaring))
    }

    fn names_unknown_class(&self, type_: &Type) -> bool {
        match &type_.kind {
            TypeKind::Union(members) | TypeKind::Intersection(members) => {
                members.iter().any(|m| self.names_unknown_class(m))
            }
            TypeKind::Nullable(inner) => self.names_unknown_class(inner),
            TypeKind::Named(name) => self.is_unknown_class(&name.resolved),
            _ => false,
        }
    }

    /// The class that would have to be there to say whether a type fits: one
    /// that is not declared, on the side that has to be a kind of a class.
    fn unanswered(&self, parent: &Function, child: &Function) -> Option<String> {
        let (p, c) = (&parent.decl, &child.decl);
        if let (Some(wanted), Some(given)) = (&p.return_type, &c.return_type)
            && !self.is_subtype(given, child.class, wanted, parent.class)
            && (self.asks_for_class(wanted) || is_object_type(wanted))
        {
            return self.missing_name(given).or_else(|| self.missing_name(wanted));
        }
        p.parameters.iter().zip(&c.parameters).find_map(|(wanted, given)| {
            let (wanted, given) = (wanted.type_.as_ref()?, given.type_.as_ref()?);
            let fits = self.is_subtype(wanted, parent.class, given, child.class);
            // Only a class in the parent's type can leave the answer open: a
            // built-in type that the child drops is an error by itself.
            (!fits && self.asks_for_class(wanted) && self.asks_for_class(given))
                .then(|| self.missing_name(wanted).or_else(|| self.missing_name(given)))
                .flatten()
        })
    }

    fn asks_for_class(&self, type_: &Type) -> bool {
        match &type_.kind {
            TypeKind::Union(members) | TypeKind::Intersection(members) => {
                members.iter().any(|m| self.asks_for_class(m))
            }
            TypeKind::Nullable(inner) => self.asks_for_class(inner),
            TypeKind::Named(name) => !is_builtin_type(&name.resolved.to_ascii_lowercase()),
            _ => false,
        }
    }

    fn missing_name(&self, type_: &Type) -> Option<String> {
        match &type_.kind {
            TypeKind::Union(members) | TypeKind::Intersection(members) => {
                members.iter().find_map(|m| self.missing_name(m))
            }
            TypeKind::Nullable(inner) => self.missing_name(inner),
            TypeKind::Named(name)
                if self.is_unknown_class(&name.resolved)
                    && !self.is_being_declared(&name.resolved) =>
            {
                Some(String::from_utf8_lossy(&name.resolved).into_owned())
            }
            _ => None,
        }
    }

    pub(super) fn is_unknown_class(&self, name: &[u8]) -> bool {
        !is_builtin_type(&name.to_ascii_lowercase())
            && ![&b"object"[..], b"iterable", b"callable", b"never", b"static"]
                .iter()
                .any(|word| name.eq_ignore_ascii_case(word))
            && !name.eq_ignore_ascii_case(b"self")
            && !name.eq_ignore_ascii_case(b"parent")
            && self.find_class(name).is_none()
    }

    /// Whether the class being declared, which is not found by name yet, is a
    /// `name`.
    fn declaring_is_a(&self, class_id: usize, name: &[u8]) -> bool {
        let class = self.class(class_id);
        class.name.eq_ignore_ascii_case(name) || self.instance_of_name(class_id, name)
    }

    fn extends_name(&self, sub: &[u8], sup: &[u8]) -> bool {
        self.find_class(sub).is_some_and(|c| self.instance_of_name(c.id, sup))
    }

    /// `Class::name(int $a, $b = 'x'): void`, as messages write it.
    pub fn signature(&self, class: &Class, method: &Method, function: &Function) -> String {
        let decl = &function.decl;
        let mut out = String::new();
        if decl.returns_ref {
            out.push('&');
        }
        // An anonymous class is named up to the NUL byte.
        out.push_str(class.name_str().split('\0').next().unwrap_or_default());
        out.push_str("::");
        out.push_str(&String::from_utf8_lossy(&method.name));
        out.push('(');
        let required = decl.parameters.iter().rposition(|p| p.default.is_none() && !p.variadic).map_or(0, |i| i + 1);
        for (index, parameter) in decl.parameters.iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            if let Some(type_) = &effective_type(parameter) {
                out.push_str(&self.type_display(type_, function.class));
                out.push(' ');
            }
            if parameter.by_ref {
                out.push('&');
            }
            if parameter.variadic {
                out.push_str("...");
            }
            out.push('$');
            out.push_str(&String::from_utf8_lossy(&parameter.name.name));
            // A default before a required parameter is never used.
            if let Some(default) = &parameter.default
                && index >= required
            {
                out.push_str(" = ");
                match &default.kind {
                    // A built-in signature has its default as the stub writes it.
                    ExprKind::String(text) if class.internal => {
                        out.push_str(&format!("\"{}\"", String::from_utf8_lossy(text)));
                    }
                    _ => out.push_str(&self.default_display(default, function.class)),
                }
            }
        }
        out.push(')');
        if let Some(type_) = &decl.return_type {
            out.push_str(": ");
            out.push_str(&self.type_display(type_, function.class));
        } else if function.name.starts_with(b"$") && function.name.ends_with(b"::set") {
            out.push_str(": void");
        }
        out
    }

    /// A parameter default in a signature.
    fn default_display(&self, expr: &Expr, class: Option<usize>) -> String {
        match &expr.kind {
            // `X::class` is a string once compiled, `self` and `parent` included.
            ExprKind::ClassName(ClassRef::Name(name)) => {
                let class = class.map(|id| self.class(id));
                let shown = match &class {
                    Some(c) if name.resolved.eq_ignore_ascii_case(b"self") => c.name.to_vec(),
                    Some(c) if name.resolved.eq_ignore_ascii_case(b"parent") => {
                        c.parent.as_ref().map_or_else(|| name.resolved.clone(), |p| p.name.to_vec())
                    }
                    _ => name.resolved.clone(),
                };
                let cut = if shown.len() > 10 { "..." } else { "" };
                format!("'{}{cut}'", String::from_utf8_lossy(&shown[..shown.len().min(10)]))
            }
            ExprKind::Null => "null".into(),
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Int(i) => i.to_string(),
            ExprKind::Float(f) => blitz_runtime::float::format(*f, 14, true),
            ExprKind::String(s) => {
                let cut = if s.len() > 10 { "..." } else { "" };
                format!("'{}{cut}'", String::from_utf8_lossy(&s[..s.len().min(10)]))
            }
            ExprKind::Array { items, .. } if items.is_empty() => "[]".into(),
            ExprKind::Array { .. } => "[...]".into(),
            ExprKind::Constant(name) => String::from_utf8_lossy(&name.resolved).into_owned(),
            ExprKind::ClassConstant { class: ClassRef::Name(class), name: MemberName::Identifier(name) } => {
                format!("{}::{}", String::from_utf8_lossy(&class.resolved), String::from_utf8_lossy(&name.name))
            }
            _ => "<expression>".into(),
        }
    }

    /// The rules for a constant declared again below `parent`'s.
    pub(super) fn check_constant_override(
        &self,
        class: &Class,
        parent: &ClassConstantInfo,
        child: &ClassConstantInfo,
    ) -> Result<()> {
        if parent.visibility == Visibility::Private {
            return Ok(());
        }
        let owner = self.class(parent.class_id);
        let name = String::from_utf8_lossy(&child.name);
        if parent.is_final {
            return Err(self.compile_fatal(format!(
                "{}::{name} cannot override final constant {}::{name}",
                class.name_str(),
                owner.name_str()
            )));
        }
        if rank(child.visibility) < rank(parent.visibility) {
            let weaker = if parent.visibility == Visibility::Public { "" } else { " or weaker" };
            return Err(self.compile_fatal(format!(
                "Access level to {}::{name} must be {} (as in {} {}){weaker}",
                class.name_str(),
                visibility_word(parent.visibility),
                owner.kind_word(),
                owner.name_str()
            )));
        }
        let Some(wanted) = &parent.type_ else { return Ok(()) };
        let holds = |this: &Self| {
            child.type_.as_ref().is_some_and(|given| this.is_subtype(given, Some(class.id), wanted, Some(owner.id)))
        };
        // Classes the types name are loaded when that is what is missing.
        if !holds(self) {
            for type_ in child.type_.iter().chain([wanted]) {
                self.load_type(class, type_)?;
            }
        }
        if !holds(self) {
            return Err(self.compile_fatal(format!(
                "Type of {}::{name} must be compatible with {}::{name} of type {}",
                class.name_str(),
                owner.name_str(),
                self.type_display(wanted, Some(owner.id))
            )));
        }
        Ok(())
    }

    pub(super) fn check_property_override(
        &self,
        class: &Class,
        parent: &PropertyInfo,
        child: &PropertyInfo,
    ) -> Result<()> {
        let owner = self.class(parent.class_id);
        let name = String::from_utf8_lossy(&child.name);
        if parent.is_final {
            return Err(self.compile_fatal(format!("Cannot override final property {}::${name}", owner.name_str())));
        }
        if parent.is_static != child.is_static {
            let word = |s: bool| if s { "static" } else { "non static" };
            return Err(self.compile_fatal(format!(
                "Cannot redeclare {} {}::${name} as {} {}::${name}",
                word(parent.is_static),
                owner.name_str(),
                word(child.is_static),
                class.name_str()
            )));
        }
        let abstract_ = owner.is_interface() || parent.is_abstract;
        if parent.is_readonly != child.is_readonly && !class.is_readonly && !abstract_ {
            let word = |r: bool| if r { "readonly" } else { "non-readonly" };
            return Err(self.compile_fatal(format!(
                "Cannot redeclare {} property {}::${name} as {} {}::${name}",
                word(parent.is_readonly),
                owner.name_str(),
                word(child.is_readonly),
                class.name_str()
            )));
        }
        if rank(child.visibility) < rank(parent.visibility) {
            let weaker = if parent.visibility == Visibility::Public { "" } else { " or weaker" };
            return Err(self.compile_fatal(format!(
                "Access level to {}::${name} must be {} (as in class {}){weaker}",
                class.name_str(),
                visibility_word(parent.visibility),
                owner.name_str()
            )));
        }
        let get_only = parent.is_virtual && parent.has_hooks() && parent.set_hook.is_none();
        if !get_only && rank(child.set_visibility) < rank(parent.set_visibility) {
            let written = parent.set_visibility != parent.visibility;
            let wanted = match written {
                true => format!("{}(set)", visibility_word(parent.set_visibility)),
                false => "omitted".to_string(),
            };
            let weaker = if written { " or weaker" } else { "" };
            return Err(self.compile_fatal(format!(
                "Set access level of {}::${name} must be {wanted} (as in class {}){weaker}",
                class.name_str(),
                owner.name_str()
            )));
        }
        Ok(())
    }

    /// What `child` becomes when it redeclares the inherited `parent`: the
    /// hooks it does not write are the parent's, and both must agree.
    pub(super) fn inherit_property(
        &self,
        class: &Class,
        parent: &PropertyInfo,
        child: &PropertyInfo,
    ) -> Result<PropertyInfo> {
        self.check_property_override(class, parent, child)?;
        let mut child = child.clone();
        if !child.is_static {
            child.is_virtual &= parent.is_virtual;
        }
        for kind in [HookKind::Get, HookKind::Set] {
            let Some(inherited) = kind.of(parent).clone() else {
                continue;
            };
            let Some(own) = kind.of(&child).clone() else {
                // Plain storage does what an abstract hook asks for.
                let plain = !child.is_virtual && (matches!(kind, HookKind::Get) || !child.is_readonly);
                if !(inherited.decl.body.is_none() && plain) {
                    *kind.of_mut(&mut child) = Some(inherited);
                }
                continue;
            };
            if inherited.decl.modifiers.is_final {
                return Err(self.compile_fatal(format!(
                    "Cannot override final property hook {}::{}()",
                    self.class(parent.class_id).name_str(),
                    String::from_utf8_lossy(&own.name)
                )));
            }
            let hook = |function: &Rc<Function>, class_id| Method {
                name: function.name.clone(),
                body: MethodBody::Code(function.clone()),
                visibility: Visibility::Public,
                is_static: false,
                is_final: false,
                class_id,
                declared: None,
            };
            self.line.set(own.decl.span.line);
            self.check_override(class, &hook(&inherited, parent.class_id), &hook(&own, class.id))?;
        }
        self.check_property_type(class, parent, &child)?;
        Ok(child)
    }

    /// A property type may change only as far as the parent's can be read
    /// (narrower) or written (wider).
    fn check_property_type(&self, class: &Class, parent: &PropertyInfo, child: &PropertyInfo) -> Result<()> {
        let owner = self.class(parent.class_id);
        let name = String::from_utf8_lossy(&child.name);
        let Some(wanted) = &parent.type_ else {
            if child.type_.is_some() {
                return Err(self.compile_fatal(format!(
                    "Type of {}::${name} must be omitted to match the parent definition in class {}",
                    class.name_str(),
                    owner.name_str()
                )));
            }
            return Ok(());
        };
        let virtual_ = parent.is_virtual && parent.has_hooks();
        let reads_only = virtual_ && parent.set_hook.is_none();
        let writes_only = virtual_ && parent.get_hook.is_none();
        let holds = child.type_.as_ref().is_some_and(|given| {
            let narrower = || self.is_subtype(given, Some(class.id), wanted, Some(owner.id));
            let wider = || self.is_subtype(wanted, Some(owner.id), given, Some(class.id));
            (writes_only || narrower()) && (reads_only || wider())
        });
        if !holds {
            let how = match (reads_only, writes_only) {
                (true, _) => "subtype of ",
                (_, true) => "supertype of ",
                _ => "",
            };
            return Err(self.compile_fatal(format!(
                "Type of {}::${name} must be {how}{} (as in class {})",
                class.name_str(),
                self.type_display(wanted, Some(owner.id)),
                owner.name_str()
            )));
        }
        // A `set` hook that is only declared names what it takes.
        if let Some(set) = &parent.set_hook
            && set.decl.body.is_none()
            && child.set_hook.as_ref().is_none_or(|own| Rc::ptr_eq(own, set))
            && let Some(taken) = set.decl.parameters.first().and_then(|p| p.type_.as_ref())
            && let Some(given) = &child.type_
            && !self.is_subtype(taken, Some(owner.id), given, Some(class.id))
        {
            return Err(self.compile_fatal(format!(
                "Set type of {}::${name} must be supertype of {} (as in {} {})",
                class.name_str(),
                self.type_display(taken, Some(owner.id)),
                owner.kind_word(),
                owner.name_str()
            )));
        }
        Ok(())
    }

    /// A `set` hook takes every value of the property's type
    /// (zend_verify_property_hook_variance).
    pub(super) fn check_hook_variance(&self, class: &Class) -> Result<()> {
        for property in class.properties.values().filter(|p| p.class_id == class.id) {
            let Some(set) = &property.set_hook else { continue };
            let Some(taken) = set.decl.parameters.first() else { continue };
            let (Some(wanted), Some(given)) = (&property.type_, &taken.type_) else { continue };
            let holds = |this: &Self| this.is_subtype(wanted, Some(class.id), given, Some(class.id));
            if holds(self) {
                continue;
            }
            self.load_type(class, wanted)?;
            self.load_type(class, given)?;
            if !holds(self) {
                self.line.set(set.decl.span.line);
                return Err(self.compile_fatal(format!(
                    "Type of parameter ${} of hook {}::${}::set must be compatible with property type",
                    String::from_utf8_lossy(&taken.name.name),
                    class.name_str(),
                    String::from_utf8_lossy(&property.name)
                )));
            }
        }
        Ok(())
    }

    /// A class that can be instantiated must have every method implemented.
    pub(super) fn check_abstract_methods(&self, class: &Class) -> Result<()> {
        if class.is_interface() || class.kind == ClassKind::Trait {
            return Ok(());
        }
        let mut missing: Vec<String> = class
            .methods
            .values()
            .filter(|m| matches!(m.body, MethodBody::Abstract(_)))
            // An abstract class must implement only the private ones, which
            // come from traits.
            .filter(|m| !class.is_abstract || m.visibility == Visibility::Private)
            .map(|m| {
                format!("{}::{}", String::from_utf8_lossy(&self.class(m.class_id).name), String::from_utf8_lossy(&m.name))
            })
            .collect();
        for property in class.properties.values().filter(|_| !class.is_abstract) {
            for hook in [&property.get_hook, &property.set_hook].into_iter().flatten() {
                if hook.decl.body.is_none() {
                    let written_in = hook.class.filter(|&id| self.class(id).kind != ClassKind::Trait);
                    let owner = String::from_utf8_lossy(&self.class(written_in.unwrap_or(property.class_id)).name).into_owned();
                    missing.push(format!("{owner}::{}", String::from_utf8_lossy(&hook.name)));
                }
            }
        }
        if missing.is_empty() {
            return Ok(());
        }
        let count = missing.len();
        let s = if count == 1 { "" } else { "s" };
        // The whole name of an anonymous class is told (`%pS`).
        let name = String::from_utf8_lossy(&class.name);
        let start = match class.kind {
            ClassKind::Enum => format!("Enum {name}"),
            _ => format!("Class {name}"),
        };
        let shown = missing.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
        let more = if count > 3 { ", ..." } else { "" };
        let remaining = if class.is_abstract || class.kind == ClassKind::Enum || class.name.contains(&0) {
            format!("must implement {count} abstract method{s}")
        } else {
            format!("contains {count} abstract method{s} and must therefore be declared abstract or implement the remaining method{s}")
        };
        Err(self.fatal(format!("{start} {remaining} ({shown}{more})")))
    }
}

#[derive(Clone, Copy)]
enum HookKind {
    Get,
    Set,
}

impl HookKind {
    fn of(self, info: &PropertyInfo) -> &Option<Rc<Function>> {
        match self {
            HookKind::Get => &info.get_hook,
            HookKind::Set => &info.set_hook,
        }
    }

    fn of_mut(self, info: &mut PropertyInfo) -> &mut Option<Rc<Function>> {
        match self {
            HookKind::Get => &mut info.get_hook,
            HookKind::Set => &mut info.set_hook,
        }
    }
}

fn is_mixed(type_: &Type) -> bool {
    matches!(&type_.kind, TypeKind::Named(n) if n.resolved.eq_ignore_ascii_case(b"mixed"))
}

fn is_builtin_type(lower: &[u8]) -> bool {
    matches!(
        lower,
        b"int" | b"float" | b"string" | b"bool" | b"null" | b"void" | b"false" | b"true" | b"array" | b"mixed"
    )
}

/// Whether `object`, `iterable` or `callable` is written, which a class type
/// may satisfy.
fn is_object_type(type_: &Type) -> bool {
    match &type_.kind {
        TypeKind::Union(members) => members.iter().any(is_object_type),
        TypeKind::Nullable(inner) => is_object_type(inner),
        TypeKind::Named(name) => {
            [&b"object"[..], b"iterable", b"callable"].iter().any(|word| name.resolved.eq_ignore_ascii_case(word))
        }
        _ => false,
    }
}

/// A parameter's type as PHP compiles it: a `null` default adds `null`.
fn effective_type(parameter: &Parameter) -> Option<Type> {
    fn accepts_null(type_: &Type) -> bool {
        match &type_.kind {
            TypeKind::Nullable(_) => true,
            TypeKind::Union(members) => members.iter().any(accepts_null),
            TypeKind::Named(name) => {
                name.resolved.eq_ignore_ascii_case(b"null") || name.resolved.eq_ignore_ascii_case(b"mixed")
            }
            _ => false,
        }
    }
    let type_ = parameter.type_.as_ref()?;
    let null_default = parameter.default.as_ref().is_some_and(|d| matches!(d.kind, ExprKind::Null));
    if null_default && !accepts_null(type_) {
        Some(Type { kind: TypeKind::Nullable(Box::new(type_.clone())), span: type_.span })
    } else {
        Some(type_.clone())
    }
}
