//! Classes, interfaces, traits, enums and their members.

use std::rc::Rc;
use mago_span::HasSpan;
use mago_syntax::cst;

use super::Lowerer;
use super::decl::empty_function;
use super::modifiers::Target;
use crate::ast::{
    ClassDecl, ClassKind, ConstElement, ConstantGroup, EnumCase, FunctionDecl, Member, Modifiers,
    Name, NameKind, Property, PropertyGroup, Span, Stmt, StmtKind, TraitAdaptation, TraitUse, Type,
    TypeKind, Visibility,
};

fn empty_class(kind: ClassKind, span: Span) -> ClassDecl {
    ClassDecl {
        kind,
        name: None,
        full_name: Vec::new(),
        modifiers: Modifiers::default(),
        extends: None,
        implements: Vec::new(),
        backing_type: None,
        members: Vec::new(),
        attributes: Vec::new(),
        doc_comment: None,
        span,
    }
}

impl Lowerer<'_> {
    fn name_class(&mut self, decl: &mut ClassDecl, name: &cst::LocalIdentifier<'_>) {
        let name = self.identifier(name);
        decl.full_name = self.scope.qualify(&name.name);
        decl.name = Some(name);
    }

    fn names<'a, 'arena: 'a>(
        &mut self,
        names: impl Iterator<Item = &'a cst::Identifier<'arena>>,
    ) -> Vec<Name> {
        names.map(|n| self.class_name(n)).collect()
    }

    fn members<'a, 'arena: 'a>(
        &mut self,
        members: impl Iterator<Item = &'a cst::ClassLikeMember<'arena>>,
    ) -> Vec<Member> {
        // A class written inside a hook has properties of its own.
        let outer = self.property_name.take();
        let members = members.map(|m| self.member(m)).collect();
        self.property_name = outer;
        members
    }

    /// The doc comment in front of the `{` of a class body.
    fn class_doc_comment(&mut self, left_brace: mago_span::Span) -> Option<Vec<u8>> {
        self.doc_comments.take(left_brace.start.offset)
    }

    pub(super) fn class(&mut self, class: &cst::Class<'_>) -> ClassDecl {
        let span = self
            .source
            .span(class.class.span.start.offset, class.right_brace.end.offset);
        let mut decl = empty_class(ClassKind::Class, span);
        decl.attributes = self.attributes(class.attribute_lists.iter());
        decl.doc_comment = self.class_doc_comment(class.left_brace);
        decl.modifiers = self.class_modifiers(class.modifiers.iter(), false);
        self.name_class(&mut decl, &class.name);
        if let Some(extends) = &class.extends {
            let parents = self.names(extends.types.iter());
            // mago takes a list here; PHP allows one parent.
            decl.extends = parents.into_iter().next();
        }
        if let Some(implements) = &class.implements {
            decl.implements = self.names(implements.types.iter());
        }
        decl.members = self.members(class.members.iter());
        decl
    }

    pub(super) fn anonymous_class_decl(&mut self, class: &cst::AnonymousClass<'_>) -> ClassDecl {
        let span = self
            .source
            .span(class.class.span.start.offset, class.right_brace.end.offset);
        let mut decl = empty_class(ClassKind::Class, span);
        decl.attributes = self.attributes(class.attribute_lists.iter());
        decl.doc_comment = self.class_doc_comment(class.left_brace);
        decl.modifiers = self.class_modifiers(class.modifiers.iter(), true);
        if let Some(extends) = &class.extends {
            decl.extends = self.names(extends.types.iter()).into_iter().next();
        }
        if let Some(implements) = &class.implements {
            decl.implements = self.names(implements.types.iter());
        }
        decl.members = self.members(class.members.iter());
        decl
    }

    pub(super) fn interface(&mut self, interface: &cst::Interface<'_>) -> ClassDecl {
        let span = self.source.span(
            interface.interface.span.start.offset,
            interface.right_brace.end.offset,
        );
        let mut decl = empty_class(ClassKind::Interface, span);
        decl.attributes = self.attributes(interface.attribute_lists.iter());
        decl.doc_comment = self.class_doc_comment(interface.left_brace);
        self.name_class(&mut decl, &interface.name);
        if let Some(extends) = &interface.extends {
            decl.implements = self.names(extends.types.iter());
        }
        decl.members = self.members(interface.members.iter());
        decl
    }

    pub(super) fn trait_(&mut self, trait_: &cst::Trait<'_>) -> ClassDecl {
        let span = self.source.span(
            trait_.r#trait.span.start.offset,
            trait_.right_brace.end.offset,
        );
        let mut decl = empty_class(ClassKind::Trait, span);
        decl.attributes = self.attributes(trait_.attribute_lists.iter());
        decl.doc_comment = self.class_doc_comment(trait_.left_brace);
        self.name_class(&mut decl, &trait_.name);
        // `__TRAIT__` is fixed where it is written, also in the values that
        // are evaluated later for the classes using the trait.
        let outer = self.trait_name.replace(decl.full_name.clone());
        decl.members = self.members(trait_.members.iter());
        self.trait_name = outer;
        decl
    }

    pub(super) fn enum_(&mut self, enum_: &cst::Enum<'_>) -> ClassDecl {
        let span = self
            .source
            .span(enum_.r#enum.span.start.offset, enum_.right_brace.end.offset);
        let mut decl = empty_class(ClassKind::Enum, span);
        decl.attributes = self.attributes(enum_.attribute_lists.iter());
        decl.doc_comment = self.class_doc_comment(enum_.left_brace);
        self.name_class(&mut decl, &enum_.name);
        decl.backing_type = enum_
            .backing_type_hint
            .as_ref()
            .map(|b| self.type_(&b.hint));
        if let Some(implements) = &enum_.implements {
            decl.implements = self.names(implements.types.iter());
        }
        decl.members = self.members(enum_.members.iter());
        decl
    }

    fn member(&mut self, member: &cst::ClassLikeMember<'_>) -> Member {
        use cst::ClassLikeMember as M;
        match member {
            M::Method(method) => Member::Method(Rc::new(self.method(method))),
            M::Property(property) => Member::Properties(self.property_group(property)),
            M::Constant(constant) => Member::Constants(self.constant_group(constant)),
            M::TraitUse(trait_use) => Member::TraitUse(self.trait_use(trait_use)),
            M::EnumCase(case) => Member::EnumCase(self.enum_case(case)),
        }
    }

    fn method(&mut self, method: &cst::Method<'_>) -> FunctionDecl {
        let name = self.identifier(&method.name);
        let span = self.span_between(&method.function, &method.body);
        let mut decl = empty_function(name, span);
        decl.attributes = self.attributes(method.attribute_lists.iter());
        decl.doc_comment = self.take_doc_comment(&method.parameter_list);
        decl.modifiers = self.member_modifiers(method.modifiers.iter(), Target::Method);
        decl.returns_ref = method.ampersand.is_some();
        decl.parameters = self.parameters(&method.parameter_list);
        decl.return_type = method
            .return_type_hint
            .as_ref()
            .map(|r| self.type_(&r.hint));
        // PHP declares `: string` on a `__toString()` that names no type.
        if decl.return_type.is_none() && decl.name.name.eq_ignore_ascii_case(b"__tostring") {
            let string = Name {
                written: b"string".to_vec(),
                kind: NameKind::Unqualified,
                resolved: b"string".to_vec(),
                fallback: None,
                span,
            };
            decl.return_type = Some(Type { kind: TypeKind::Named(string), span });
        }
        if let cst::MethodBody::Concrete(block) = &method.body {
            let (body, yields) = self.body(|this| this.statements(block.statements.iter()));
            decl.body = Some(body);
            decl.is_generator = yields;
        }
        decl
    }

    fn property_group(&mut self, property: &cst::Property<'_>) -> PropertyGroup {
        let span = self.span(property);
        let (attribute_lists, modifiers, var, hint) = match property {
            cst::Property::Plain(p) => (&p.attribute_lists, &p.modifiers, &p.var, &p.hint),
            cst::Property::Hooked(p) => (&p.attribute_lists, &p.modifiers, &p.var, &p.hint),
        };
        // The attributes are those of each property of the group; with more
        // than one, the constant is left to where it is evaluated.
        self.property_name = match property {
            cst::Property::Plain(p) if p.items.len() > 1 => None,
            cst::Property::Plain(p) => p.items.iter().next().map(|item| self.item_name(item)),
            cst::Property::Hooked(p) => Some(self.item_name(&p.item)),
        };
        let attributes = self.attributes(attribute_lists.iter());
        let mut modifiers = self.member_modifiers(modifiers.iter(), Target::Property);
        if var.is_some() {
            modifiers.visibility = Some(Visibility::Public);
        }
        let type_ = hint.as_ref().map(|h| self.type_(h));
        let properties = match property {
            cst::Property::Plain(p) => p.items.iter().map(|item| self.property(item)).collect(),
            cst::Property::Hooked(p) => {
                let mut property = self.property(&p.item);
                property.hooks = Some(self.hooks(&p.hook_list));
                vec![property]
            }
        };
        self.property_name = None;
        PropertyGroup {
            modifiers,
            type_,
            properties,
            attributes,
            span,
        }
    }

    fn item_name(&self, item: &cst::PropertyItem<'_>) -> Vec<u8> {
        let variable = match item {
            cst::PropertyItem::Abstract(item) => &item.variable,
            cst::PropertyItem::Concrete(item) => &item.variable,
        };
        self.variable_name(variable).name
    }

    fn property(&mut self, item: &cst::PropertyItem<'_>) -> Property {
        let (variable, default) = match item {
            cst::PropertyItem::Abstract(item) => (&item.variable, None),
            cst::PropertyItem::Concrete(item) => (&item.variable, Some(item.value)),
        };
        let name = self.variable_name(variable);
        self.property_name = Some(name.name.clone());
        Property {
            name,
            default: default.map(|d| self.expression(d)),
            hooks: None,
            doc_comment: self.doc_comments.take(item.span().end.offset),
        }
    }

    pub(super) fn hooks(&mut self, list: &cst::PropertyHookList<'_>) -> Vec<FunctionDecl> {
        list.hooks.iter().map(|hook| self.hook(hook)).collect()
    }

    fn hook(&mut self, hook: &cst::PropertyHook<'_>) -> FunctionDecl {
        let name = self.identifier(&hook.name);
        let span = self.span_between(&hook.name, &hook.body);
        let mut decl = empty_function(name, span);
        decl.attributes = self.attributes(hook.attribute_lists.iter());
        decl.doc_comment = self.doc_comments.take(hook.name.span.end.offset);
        decl.modifiers = self.member_modifiers(hook.modifiers.iter(), Target::Hook);
        decl.returns_ref = hook.ampersand.is_some();
        if let Some(parameters) = &hook.parameter_list {
            decl.parameters = self.parameters(parameters);
            decl.parameter_list = true;
        }
        let cst::PropertyHookBody::Concrete(body) = &hook.body else {
            return decl;
        };
        let (body, yields) = self.body(|this| match body {
            cst::PropertyHookConcreteBody::Block(block) => this.statements(block.statements.iter()),
            cst::PropertyHookConcreteBody::Expression(body) => {
                let value = this.expression(body.expression);
                let span = value.span;
                let kind = StmtKind::Expression(Box::new(value));
                vec![Stmt { kind, span }]
            }
        });
        decl.arrow_body = matches!(
            hook.body,
            cst::PropertyHookBody::Concrete(cst::PropertyHookConcreteBody::Expression(_))
        );
        decl.body = Some(body);
        decl.is_generator = yields;
        decl
    }

    fn constant_group(&mut self, constant: &cst::ClassLikeConstant<'_>) -> ConstantGroup {
        let attributes = self.attributes(constant.attribute_lists.iter());
        let modifiers = self.member_modifiers(constant.modifiers.iter(), Target::Constant);
        let type_ = constant.hint.as_ref().map(|h| self.type_(h));
        let constants = constant
            .items
            .iter()
            .map(|item| {
                let name = self.identifier(&item.name);
                ConstElement {
                    full_name: name.name.clone(),
                    name,
                    value: self.expression(item.value),
                    doc_comment: self.doc_comments.take(item.value.span().end.offset),
                }
            })
            .collect();
        ConstantGroup {
            modifiers,
            type_,
            constants,
            attributes,
            span: self.span(constant),
        }
    }

    fn enum_case(&mut self, case: &cst::EnumCase<'_>) -> EnumCase {
        let (name, value) = match &case.item {
            cst::EnumCaseItem::Unit(item) => (&item.name, None),
            cst::EnumCaseItem::Backed(item) => (&item.name, Some(item.value)),
        };
        let attributes = self.attributes(case.attribute_lists.iter());
        let doc_comment = self.doc_comments.take(name.span.start.offset);
        EnumCase {
            attributes,
            name: self.identifier(name),
            value: value.map(|v| self.expression(v)),
            doc_comment,
            span: self.span(case),
        }
    }

    fn trait_use(&mut self, trait_use: &cst::TraitUse<'_>) -> TraitUse {
        let traits = self.names(trait_use.trait_names.iter());
        let adaptations = match &trait_use.specification {
            cst::TraitUseSpecification::Abstract(_) => Vec::new(),
            cst::TraitUseSpecification::Concrete(list) => list
                .adaptations
                .iter()
                .map(|a| self.adaptation(a))
                .collect(),
        };
        TraitUse {
            traits,
            adaptations,
            span: self.span(trait_use),
        }
    }

    fn adaptation(&mut self, adaptation: &cst::TraitUseAdaptation<'_>) -> TraitAdaptation {
        match adaptation {
            cst::TraitUseAdaptation::Precedence(it) => TraitAdaptation::Precedence {
                trait_name: self.class_name(&it.method_reference.trait_name),
                method: self.identifier(&it.method_reference.method_name),
                instead_of: self.names(it.trait_names.iter()),
            },
            cst::TraitUseAdaptation::Alias(it) => {
                let (trait_name, method) = match &it.method_reference {
                    cst::TraitUseMethodReference::Identifier(method) => (None, method),
                    cst::TraitUseMethodReference::Absolute(reference) => {
                        (Some(&reference.trait_name), &reference.method_name)
                    }
                };
                TraitAdaptation::Alias {
                    trait_name: trait_name.map(|n| self.class_name(n)),
                    method: self.identifier(method),
                    modifiers: self.member_modifiers(it.modifier.iter(), Target::Method),
                    alias: it.alias.as_ref().map(|a| self.identifier(a)),
                }
            }
        }
    }
}
