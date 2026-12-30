//! Functions, closures, parameters and attributes.

use mago_span::HasSpan;
use mago_syntax::cst;

use super::Lowerer;
use super::modifiers::Target;
use crate::ast::{
    Attribute, ClosureUse, Expr, FunctionDecl, Identifier, Modifiers, Parameter, Span, Stmt,
    StmtKind,
};

/// A declaration with only its name and place filled in.
pub(super) fn empty_function(name: Identifier, span: Span) -> FunctionDecl {
    FunctionDecl {
        full_name: name.name.clone(),
        name,
        modifiers: Modifiers::default(),
        returns_ref: false,
        parameters: Vec::new(),
        parameter_list: false,
        uses: Vec::new(),
        return_type: None,
        body: None,
        arrow_body: false,
        attributes: Vec::new(),
        doc_comment: None,
        is_generator: false,
        span,
    }
}

impl Lowerer<'_> {
    pub(super) fn attributes<'a, 'arena: 'a>(
        &mut self,
        lists: impl Iterator<Item = &'a cst::AttributeList<'arena>>,
    ) -> Vec<Attribute> {
        let mut out = Vec::new();
        for (group, list) in lists.enumerate() {
            // The arguments have doc comments of their own: PHP's parser sets
            // the pending one aside for the list (`backup_doc_comment`).
            let pending = self.doc_comments.set_aside(list.span().start.offset);
            for attribute in list.attributes.iter() {
                out.push(Attribute {
                    name: self.class_name(&attribute.name),
                    arguments: attribute
                        .argument_list
                        .as_ref()
                        .map(|a| self.partial_arguments(a)),
                    group,
                    span: self.span(attribute),
                });
            }
            self.doc_comments.restore(pending, list.span().end.offset);
        }
        out
    }

    /// Lowers a function body and says whether it yields.
    pub(super) fn body<T>(&mut self, lower: impl FnOnce(&mut Self) -> T) -> (T, bool) {
        let outer = std::mem::take(&mut self.has_yield);
        let body = lower(self);
        let yields = std::mem::replace(&mut self.has_yield, outer);
        (body, yields)
    }

    pub(super) fn function(&mut self, function: &cst::Function<'_>) -> FunctionDecl {
        let name = self.identifier(&function.name);
        let span = self.span_between(&function.function, &function.body);
        let mut decl = empty_function(name, span);
        decl.full_name = self.scope.qualify(&decl.name.name);
        decl.attributes = self.attributes(function.attribute_lists.iter());
        decl.doc_comment = self.take_doc_comment(&function.parameter_list);
        decl.returns_ref = function.ampersand.is_some();
        decl.parameters = self.parameters(&function.parameter_list);
        decl.return_type = function
            .return_type_hint
            .as_ref()
            .map(|r| self.type_(&r.hint));
        let (body, yields) = self.body(|this| this.statements(function.body.statements.iter()));
        decl.body = Some(body);
        decl.is_generator = yields;
        decl
    }

    pub(super) fn closure(&mut self, closure: &cst::Closure<'_>) -> FunctionDecl {
        // `__PROPERTY__` is empty inside a closure.
        let outer = self.property_name.take();
        let span = self.span_between(&closure.function, &closure.body);
        let name = Identifier {
            name: Vec::new(),
            span,
        };
        let mut decl = empty_function(name, span);
        decl.attributes = self.attributes(closure.attribute_lists.iter());
        decl.doc_comment = self.take_doc_comment(&closure.parameter_list);
        decl.modifiers.is_static = closure.r#static.is_some();
        decl.returns_ref = closure.ampersand.is_some();
        decl.parameters = self.parameters(&closure.parameter_list);
        if let Some(clause) = &closure.use_clause {
            decl.uses = clause
                .variables
                .iter()
                .map(|used| ClosureUse {
                    name: self.variable_name(&used.variable),
                    by_ref: used.ampersand.is_some(),
                })
                .collect();
        }
        decl.return_type = closure
            .return_type_hint
            .as_ref()
            .map(|r| self.type_(&r.hint));
        let (body, yields) = self.body(|this| this.statements(closure.body.statements.iter()));
        decl.body = Some(body);
        decl.is_generator = yields;
        self.property_name = outer;
        decl
    }

    pub(super) fn arrow_function(&mut self, arrow: &cst::ArrowFunction<'_>) -> FunctionDecl {
        let outer = self.property_name.take();
        let span = self.span_between(&arrow.r#fn, arrow.expression);
        let name = Identifier {
            name: Vec::new(),
            span,
        };
        let mut decl = empty_function(name, span);
        decl.attributes = self.attributes(arrow.attribute_lists.iter());
        decl.doc_comment = self.take_doc_comment(&arrow.parameter_list);
        decl.modifiers.is_static = arrow.r#static.is_some();
        decl.returns_ref = arrow.ampersand.is_some();
        decl.parameters = self.parameters(&arrow.parameter_list);
        decl.return_type = arrow.return_type_hint.as_ref().map(|r| self.type_(&r.hint));
        let (value, yields) = self.body(|this| this.expression(arrow.expression));
        decl.body = Some(vec![returning(value)]);
        decl.arrow_body = true;
        decl.is_generator = yields;
        self.property_name = outer;
        decl
    }

    pub(super) fn parameters(
        &mut self,
        list: &cst::FunctionLikeParameterList<'_>,
    ) -> Vec<Parameter> {
        list.parameters.iter().map(|p| self.parameter(p)).collect()
    }

    fn parameter(&mut self, parameter: &cst::FunctionLikeParameter<'_>) -> Parameter {
        let attributes = self.attributes(parameter.attribute_lists.iter());
        let modifiers = self.member_modifiers(parameter.modifiers.iter(), Target::Parameter);
        let type_ = parameter.hint.as_ref().map(|h| self.type_(h));
        let name = self.variable_name(&parameter.variable);
        let default = parameter
            .default_value
            .as_ref()
            .map(|d| self.expression(d.value));
        let end = match &parameter.default_value {
            Some(default) => default.value.span().end.offset,
            None => parameter.variable.span.end.offset,
        };
        // PHP's parser has read the next token by now, so a comment behind
        // the parameter is its too.
        let doc_comment = self.doc_comments.take(self.source.next_code(end));
        let hooks = parameter.hooks.as_ref().map(|h| self.hooks(h));
        Parameter {
            name,
            type_,
            by_ref: parameter.ampersand.is_some(),
            variadic: parameter.ellipsis.is_some(),
            default,
            modifiers,
            hooks,
            attributes,
            doc_comment,
            span: self.span(parameter),
        }
    }
}

/// The body of an arrow function: `return value;`.
fn returning(value: Expr) -> Stmt {
    let span = value.span;
    let kind = StmtKind::Return(Some(Box::new(value)));
    Stmt { kind, span }
}
