//! Which check looks at which node.

use mago_span::HasSpan;
use mago_syntax::cst;
use mago_syntax::walker::MutWalker;

use super::{Grammar, names};

impl<'ast, 'arena> MutWalker<'ast, 'arena, ()> for Grammar<'_> {
    fn walk_in_program(&mut self, program: &'ast cst::Program<'arena>, _: &mut ()) {
        self.allow_at_top(program.statements.iter());
    }

    fn walk_in_namespace(&mut self, namespace: &'ast cst::Namespace<'arena>, _: &mut ()) {
        self.check_namespace(namespace);
    }

    fn walk_in_constant(&mut self, constant: &'ast cst::Constant<'arena>, _: &mut ()) {
        self.check_constant(constant);
    }

    fn walk_in_halt_compiler(&mut self, halt: &'ast cst::HaltCompiler<'arena>, _: &mut ()) {
        self.check_halt_compiler(halt.span().start.offset);
    }

    fn walk_in_function(&mut self, function: &'ast cst::Function<'arena>, _: &mut ()) {
        self.function_name(&function.name);
    }

    fn walk_in_class(&mut self, class: &'ast cst::Class<'arena>, _: &mut ()) {
        self.declared_name(&class.name);
    }

    fn walk_in_interface(&mut self, interface: &'ast cst::Interface<'arena>, _: &mut ()) {
        self.declared_name(&interface.name);
    }

    fn walk_in_trait(&mut self, trait_: &'ast cst::Trait<'arena>, _: &mut ()) {
        self.declared_name(&trait_.name);
    }

    fn walk_in_enum(&mut self, enum_: &'ast cst::Enum<'arena>, _: &mut ()) {
        self.declared_name(&enum_.name);
    }

    fn walk_in_goto(&mut self, goto: &'ast cst::Goto<'arena>, _: &mut ()) {
        self.declared_name(&goto.label);
    }

    fn walk_in_label(&mut self, label: &'ast cst::Label<'arena>, _: &mut ()) {
        self.check_label(label);
    }

    fn walk_in_use_item(&mut self, item: &'ast cst::UseItem<'arena>, _: &mut ()) {
        self.check_use_item(item);
    }

    fn walk_in_use_item_sequence(&mut self, list: &'ast cst::UseItemSequence<'arena>, _: &mut ()) {
        self.no_trailing_comma(&list.items, Some(names::USE_NAME));
        self.no_relative_names(list.items.iter());
    }

    fn walk_in_typed_use_item_list(
        &mut self,
        list: &'ast cst::TypedUseItemList<'arena>,
        _: &mut (),
    ) {
        self.group_items(list.items.iter(), "identifier or namespaced name");
    }

    fn walk_in_mixed_use_item_list(
        &mut self,
        list: &'ast cst::MixedUseItemList<'arena>,
        _: &mut (),
    ) {
        self.group_items(
            list.items.iter().map(|i| &i.item),
            "identifier or namespaced name or \"function\" or \"const\"",
        );
    }

    fn walk_in_static(&mut self, statics: &'ast cst::Static<'arena>, _: &mut ()) {
        self.no_trailing_comma(&statics.items, Some("variable"));
    }

    fn walk_in_global(&mut self, global: &'ast cst::Global<'arena>, _: &mut ()) {
        self.no_trailing_comma(&global.variables, Some("variable or \"$\""));
    }

    fn walk_in_echo(&mut self, echo: &'ast cst::Echo<'arena>, _: &mut ()) {
        self.no_trailing_comma(&echo.values, None);
    }

    fn walk_in_echo_tag(&mut self, echo: &'ast cst::EchoTag<'arena>, _: &mut ()) {
        self.no_trailing_comma(&echo.values, None);
    }

    fn walk_in_class_like_constant(
        &mut self,
        constant: &'ast cst::ClassLikeConstant<'arena>,
        _: &mut (),
    ) {
        self.no_trailing_comma(&constant.items, None);
    }

    fn walk_in_plain_property(&mut self, property: &'ast cst::PlainProperty<'arena>, _: &mut ()) {
        self.no_trailing_comma(&property.items, Some("variable"));
        self.check_var_modifiers(property);
        if let Some(hint) = &property.hint {
            self.no_static_type(hint);
        }
    }

    fn walk_in_extends(&mut self, extends: &'ast cst::Extends<'arena>, _: &mut ()) {
        self.no_trailing_comma(&extends.types, None);
        self.class_names(extends.types.iter());
    }

    fn walk_in_implements(&mut self, implements: &'ast cst::Implements<'arena>, _: &mut ()) {
        self.no_trailing_comma(&implements.types, None);
        self.class_names(implements.types.iter());
    }

    fn walk_in_trait_use(&mut self, trait_use: &'ast cst::TraitUse<'arena>, _: &mut ()) {
        self.no_trailing_comma(&trait_use.trait_names, None);
    }

    fn walk_in_trait_use_alias_adaptation(
        &mut self,
        alias: &'ast cst::TraitUseAliasAdaptation<'arena>,
        _: &mut (),
    ) {
        if alias.modifier.is_none() && alias.alias.is_none() {
            self.unexpected_after(alias.r#as.span().start.offset, None);
        }
    }

    fn walk_in_declare(&mut self, declare: &'ast cst::Declare<'arena>, _: &mut ()) {
        self.no_trailing_comma(&declare.items, Some("identifier"));
    }

    fn walk_in_closure_use_clause(
        &mut self,
        clause: &'ast cst::ClosureUseClause<'arena>,
        _: &mut (),
    ) {
        if clause.variables.is_empty() {
            let expected = "variable or \"&\" or token \"&\"";
            self.unexpected(clause.right_parenthesis.start.offset, Some(expected));
        }
    }

    fn walk_in_for(&mut self, for_: &'ast cst::For<'arena>, _: &mut ()) {
        self.check_for(for_);
    }

    fn walk_in_statement_expression(
        &mut self,
        statement: &'ast cst::ExpressionStatement<'arena>,
        _: &mut (),
    ) {
        self.allow_void_cast(statement.expression);
    }

    fn walk_in_unary_prefix(&mut self, prefix: &'ast cst::UnaryPrefix<'arena>, _: &mut ()) {
        self.check_prefix(prefix);
    }

    fn walk_in_unary_postfix(&mut self, postfix: &'ast cst::UnaryPostfix<'arena>, _: &mut ()) {
        self.check_postfix(postfix);
    }

    fn walk_in_assignment(&mut self, assignment: &'ast cst::Assignment<'arena>, _: &mut ()) {
        self.check_assignment(assignment);
    }

    fn walk_in_foreach(&mut self, foreach: &'ast cst::Foreach<'arena>, _: &mut ()) {
        self.check_foreach(foreach);
    }

    fn walk_in_array(&mut self, array: &'ast cst::Array<'arena>, _: &mut ()) {
        self.check_elements(array.elements.iter());
    }

    fn walk_in_legacy_array(&mut self, array: &'ast cst::LegacyArray<'arena>, _: &mut ()) {
        self.check_elements(array.elements.iter());
    }

    fn walk_in_list(&mut self, list: &'ast cst::List<'arena>, _: &mut ()) {
        self.check_list(list);
    }

    fn walk_in_isset_construct(&mut self, isset: &'ast cst::IssetConstruct<'arena>, _: &mut ()) {
        if isset.values.is_empty() {
            self.unexpected(isset.right_parenthesis.start.offset, None);
        }
    }

    fn walk_in_unset(&mut self, unset: &'ast cst::Unset<'arena>, _: &mut ()) {
        self.check_unset(unset);
    }

    fn walk_in_array_access(&mut self, access: &'ast cst::ArrayAccess<'arena>, _: &mut ()) {
        self.check_brace_offset(access);
    }

    fn walk_in_instantiation(&mut self, new: &'ast cst::Instantiation<'arena>, _: &mut ()) {
        self.check_instantiation(new);
    }

    fn walk_in_expression(&mut self, expression: &'ast cst::Expression<'arena>, _: &mut ()) {
        self.check_dereferenced_new(expression);
    }

    fn walk_in_hint(&mut self, hint: &'ast cst::Hint<'arena>, _: &mut ()) {
        self.check_hint(hint);
    }
}
